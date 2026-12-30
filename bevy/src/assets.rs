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
        store.handles.insert(id, handle);
        Ok(id)
    }

    /// Resolve a script key. Empty, removed and foreign keys return None.
    pub fn resolve(&self, id: AssetId) -> Option<Handle<A>> {
        self.0.read().unwrap().handles.get(&id).cloned()
    }

    /// Unbind a name, permanently invalidating the old script key.
    pub fn remove(&self, name: &str) -> Option<Handle<A>> {
        let mut store = self.0.write().unwrap();
        let id = store.names.remove(name)?;
        store.handles.remove(&id)
    }
}

impl DynamicBuilder {
    /// Generate a Host lookup function taking a string and returning an
    /// AssetHandle. The function returns an empty key for unknown names.
    pub fn register_assets<A: Asset>(&mut self, function: &str) -> Result<ScriptAssets<A>, Error> {
        let assets = ScriptAssets(Arc::new(RwLock::new(Registry {
            names: HashMap::new(),
            handles: HashMap::new(),
        })));
        let lookup = assets.clone();
        self.host.register_function(function, move |name: String| {
            lookup
                .0
                .read()
                .unwrap()
                .names
                .get(&name)
                .copied()
                .unwrap_or_default()
        })?;
        Ok(assets)
    }
}
