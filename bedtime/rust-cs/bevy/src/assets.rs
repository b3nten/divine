//! Named access to Bevy handles from script records.
use crate::DynamicBuilder;
use bevy_asset::{
    Asset, AssetServer, DependencyLoadState, Handle, LoadState, RecursiveDependencyLoadState,
    UntypedHandle,
};
use bevy_ecs::prelude::Resource;
use rust_cs::{AssetId, Error};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

struct Registry<A: Asset> {
    names: HashMap<String, AssetId>,
    handles: HashMap<AssetId, Handle<A>>,
    // Only names first loaded by scripts can be released by scripts.
    loaded: HashMap<AssetId, String>,
    keys: HashMap<bevy_asset::AssetId<A>, Vec<AssetId>>,
}

impl<A: Asset> Registry<A> {
    fn unbind(&mut self, id: AssetId) -> Option<Handle<A>> {
        let old = self.handles.remove(&id)?;
        self.loaded.remove(&id);
        let keys = self.keys.get_mut(&old.id()).unwrap();
        keys.retain(|key| *key != id);
        if keys.is_empty() {
            self.keys.remove(&old.id());
        }
        Some(old)
    }
}

/// A shared registry of Bevy handles. Clones point at the same registry.
/// Install a clone as a resource to access the bindings from native systems.
#[derive(Resource)]
pub struct ScriptAssets<A: Asset>(Arc<RwLock<Registry<A>>>);

impl<A: Asset> Clone for ScriptAssets<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A: Asset> ScriptAssets<A> {
    /// Bind a name to a Bevy handle. Rebinding preserves the script key.
    pub fn insert(&self, name: impl Into<String>, handle: Handle<A>) -> Result<AssetId, Error> {
        self.bind(name.into(), handle, false)
    }

    fn bind(&self, name: String, handle: Handle<A>, script: bool) -> Result<AssetId, Error> {
        let mut store = self.0.write().unwrap();
        let id = match store.names.get(&name) {
            Some(id) if script => return Ok(*id),
            Some(id) => *id,
            None => {
                let id = AssetId::allocate()?;
                store.names.insert(name.clone(), id);
                id
            }
        };
        store.unbind(id);
        if script {
            store.loaded.insert(id, name);
        }
        store.keys.entry(handle.id()).or_default().push(id);
        store.handles.insert(id, handle);
        Ok(id)
    }

    #[cfg(feature = "graphics3d")]
    pub(crate) fn generated(
        &self,
        server: &AssetServer,
        name: String,
        build: impl FnOnce() -> A,
    ) -> AssetId {
        self.lookup(&name).unwrap_or_else(|| {
            self.bind(name, server.add(build()), true)
                .unwrap_or_default()
        })
    }

    /// Find the key registered under this name.
    pub fn lookup(&self, name: &str) -> Option<AssetId> {
        self.0.read().unwrap().names.get(name).copied()
    }

    /// Find a registered key for a native handle. Aliases use the earliest binding.
    pub fn key_for(&self, handle: &Handle<A>) -> Option<AssetId> {
        self.0
            .read()
            .unwrap()
            .keys
            .get(&handle.id())?
            .first()
            .copied()
    }

    /// Resolve a script key. Empty, removed and foreign keys return None.
    pub fn resolve(&self, id: AssetId) -> Option<Handle<A>> {
        self.0.read().unwrap().handles.get(&id).cloned()
    }

    /// Unbind a name, permanently invalidating the old script key.
    pub fn remove(&self, name: &str) -> Option<Handle<A>> {
        let mut store = self.0.write().unwrap();
        let id = store.names.remove(name)?;
        store.unbind(id)
    }
}

// A script key is globally unique across typed registries. Keep the server
// paired with its registry even when a builder has multiple loaders.
trait RegistryAccess: Send + Sync {
    fn handle(&self, id: AssetId) -> Option<UntypedHandle>;
    fn release(&self, id: AssetId) -> bool;
}

impl<A: Asset> RegistryAccess for ScriptAssets<A> {
    fn handle(&self, id: AssetId) -> Option<UntypedHandle> {
        self.resolve(id).map(Handle::untyped)
    }

    fn release(&self, id: AssetId) -> bool {
        let mut store = self.0.write().unwrap();
        let Some(name) = store.loaded.remove(&id) else {
            return false;
        };
        store.names.remove(&name);
        store.unbind(id);
        true
    }
}

struct Loader {
    server: AssetServer,
    assets: Box<dyn RegistryAccess>,
}

#[derive(Default, Clone)]
pub(crate) struct Loaders(Arc<RwLock<Vec<Loader>>>);

// Values match AssetStatus in Assets.cs.
enum Status {
    Invalid = 0,
    Loading = 1,
    Ready = 2,
    Failed = 3,
    External = 4,
}

impl Loaders {
    fn with_handle<R>(
        &self,
        id: AssetId,
        f: impl FnOnce(&AssetServer, UntypedHandle) -> R,
    ) -> Option<R> {
        let loaders = self.0.read().unwrap();
        for loader in loaders.iter() {
            if let Some(handle) = loader.assets.handle(id) {
                return Some(f(&loader.server, handle));
            }
        }
        None
    }

    fn status(&self, id: AssetId) -> (Status, Option<Arc<bevy_asset::AssetLoadError>>) {
        self.with_handle(id, |server, handle| {
            match server.get_load_states(handle.id()) {
                None => (Status::External, None),
                Some(
                    (LoadState::Failed(e), _, _)
                    | (_, DependencyLoadState::Failed(e), _)
                    | (_, _, RecursiveDependencyLoadState::Failed(e)),
                ) => (Status::Failed, Some(e)),
                Some((
                    LoadState::Loaded,
                    DependencyLoadState::Loaded,
                    RecursiveDependencyLoadState::Loaded,
                )) => (Status::Ready, None),
                Some(_) => (Status::Loading, None),
            }
        })
        .unwrap_or((Status::Invalid, None))
    }
}

impl DynamicBuilder {
    fn register_loader_controls(
        &mut self,
        server: AssetServer,
        assets: impl RegistryAccess + 'static,
    ) -> Result<(), Error> {
        let mut loaders = self.loaders.0.write().unwrap();
        if loaders.is_empty() {
            let lookup = self.loaders.clone();
            self.host
                .register_function("asset_status", move |id: AssetId| {
                    lookup.status(id).0 as i32
                })?;
            let lookup = self.loaders.clone();
            self.host
                .register_function("asset_error", move |id: AssetId| {
                    lookup
                        .status(id)
                        .1
                        .map(|e| e.to_string())
                        .unwrap_or_default()
                })?;
            let lookup = self.loaders.clone();
            self.host
                .register_function("reload_asset", move |id: AssetId| {
                    lookup
                        .with_handle(id, |server, handle| {
                            let Some(path) = handle.path() else {
                                return false;
                            };
                            server.reload(path.clone());
                            true
                        })
                        .unwrap_or(false)
                })?;
            let lookup = self.loaders.clone();
            self.host
                .register_function("release_asset", move |id: AssetId| {
                    lookup
                        .0
                        .read()
                        .unwrap()
                        .iter()
                        .any(|loader| loader.assets.release(id))
                })?;
            self.host.add_binding_source(include_str!("Assets.cs"));
        }
        loaders.push(Loader {
            server,
            assets: Box::new(assets),
        });
        Ok(())
    }

    /// Add named lookup, asynchronous load and readiness functions for an asset type.
    /// For example, "sound" generates Host.Sound, Host.LoadSound and Host.SoundReady.
    pub fn register_asset_loader<A: Asset>(
        &mut self,
        server: &bevy_asset::AssetServer,
        name: &str,
    ) -> Result<ScriptAssets<A>, Error> {
        self.register_labeled_loader(server, name, None)
    }

    pub(crate) fn register_labeled_loader<A: Asset>(
        &mut self,
        server: &AssetServer,
        name: &str,
        default_label: Option<&'static str>,
    ) -> Result<ScriptAssets<A>, Error> {
        let assets = self.register_controlled_assets::<A>(server, name)?;
        let loader = server.clone();
        let cache = assets.clone();
        self.host
            .register_function(&format!("load_{name}"), move |name: String| {
                if let Some(id) = cache.lookup(&name) {
                    return id;
                }
                if name.is_empty() {
                    return AssetId::default();
                }
                let Ok(path) = bevy_asset::AssetPath::try_parse(&name) else {
                    return AssetId::default();
                };
                let path = path.into_owned();
                let path = match default_label {
                    Some(label) if path.label().is_none() => path.with_label(label),
                    _ => path,
                };
                let handle = loader.load::<A>(path);
                cache.bind(name, handle, true).unwrap_or_default()
            })?;
        let server = server.clone();
        let cache = assets.clone();
        self.host
            .register_function(&format!("{name}_ready"), move |id: AssetId| {
                cache
                    .resolve(id)
                    .is_some_and(|handle| server.is_loaded_with_dependencies(handle.id()))
            })?;
        Ok(assets)
    }

    pub(crate) fn register_controlled_assets<A: Asset>(
        &mut self,
        server: &AssetServer,
        name: &str,
    ) -> Result<ScriptAssets<A>, Error> {
        let assets = self.register_assets::<A>(name)?;
        self.register_loader_controls(server.clone(), assets.clone())?;
        Ok(assets)
    }

    /// Generate a Host lookup function taking a string and returning an
    /// AssetHandle. The function returns an empty key for unknown names.
    pub fn register_assets<A: Asset>(&mut self, function: &str) -> Result<ScriptAssets<A>, Error> {
        let assets = ScriptAssets(Arc::new(RwLock::new(Registry {
            names: HashMap::new(),
            handles: HashMap::new(),
            loaded: HashMap::new(),
            keys: HashMap::new(),
        })));
        let lookup = assets.clone();
        self.host.register_function(function, move |name: String| {
            lookup.lookup(&name).unwrap_or_default()
        })?;
        Ok(assets)
    }
}
