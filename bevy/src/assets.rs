//! Named access to Bevy handles from script records.
use crate::DynamicBuilder;
use bevy_asset::{Asset, Handle};
use bevy_ecs::prelude::Resource;
use rust_cs::{AssetId, Error};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

struct Registry<A: Asset> {
    names: HashMap<String, AssetId>,
    handles: HashMap<AssetId, Handle<A>>,
    keys: HashMap<bevy_asset::AssetId<A>, Vec<AssetId>>,
}

impl<A: Asset> Registry<A> {
    fn unbind(&mut self, id: AssetId) -> Option<Handle<A>> {
        let old = self.handles.remove(&id)?;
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
        let name = name.into();
        let mut store = self.0.write().unwrap();
        let id = match store.names.get(&name) {
            Some(id) => *id,
            None => {
                let id = AssetId::allocate()?;
                store.names.insert(name, id);
                id
            }
        };
        store.unbind(id);
        store.keys.entry(handle.id()).or_default().push(id);
        store.handles.insert(id, handle);
        Ok(id)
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

impl DynamicBuilder {
    /// Add named lookup, asynchronous load and readiness functions for an asset type.
    /// For example, "sound" generates Host.Sound, Host.LoadSound and Host.SoundReady.
    pub fn register_asset_loader<A: Asset>(
        &mut self,
        server: &bevy_asset::AssetServer,
        name: &str,
    ) -> Result<ScriptAssets<A>, Error> {
        let assets = self.register_assets::<A>(name)?;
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
                let handle = loader.load::<A>(path.into_owned());
                cache.insert(name, handle).unwrap_or_default()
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

    /// Generate a Host lookup function taking a string and returning an
    /// AssetHandle. The function returns an empty key for unknown names.
    pub fn register_assets<A: Asset>(&mut self, function: &str) -> Result<ScriptAssets<A>, Error> {
        let assets = ScriptAssets(Arc::new(RwLock::new(Registry {
            names: HashMap::new(),
            handles: HashMap::new(),
            keys: HashMap::new(),
        })));
        let lookup = assets.clone();
        self.host.register_function(function, move |name: String| {
            lookup.lookup(&name).unwrap_or_default()
        })?;
        Ok(assets)
    }
}
