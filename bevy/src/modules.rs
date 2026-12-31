//! Event-driven scripts for hosts that already own their Bevy schedules.
use bevy_ecs::prelude::Resource;
use rust_cs::{Arguments, CSharp, Error, Plugin, ReturnValue};
use std::{collections::BTreeMap, path::Path};

/// Independently loaded, trusted C# programs keyed by host-defined IDs.
///
/// Insert with `app.init_resource::<ScriptModules>()`. Loading runs the program
/// entry point. Call its exports from your own handlers. This resource adds no
/// systems, scans no directories on its own and never exposes the Bevy world.
/// Use [`crate::DynamicPlugin`] for a program that declares ECS systems.
#[derive(Resource, Default)]
pub struct ScriptModules {
    modules: BTreeMap<String, Plugin>,
}

impl ScriptModules {
    /// Load a trusted file or directory under an unused ID.
    pub fn load(&mut self, id: &str, path: impl AsRef<Path>) -> Result<&mut Plugin, Error> {
        self.load_with(id, &CSharp::new(), path)
    }

    /// Load with a snapshot of this module's host functions and types.
    /// Duplicate IDs are rejected before any script code executes.
    pub fn load_with(
        &mut self,
        id: &str,
        host: &CSharp,
        path: impl AsRef<Path>,
    ) -> Result<&mut Plugin, Error> {
        if id.trim().is_empty() {
            return Err(Error::new("script module ID cannot be empty"));
        }
        let std::collections::btree_map::Entry::Vacant(slot) = self.modules.entry(id.to_owned())
        else {
            return Err(Error::new(format!(
                "script module '{id}' is already loaded"
            )));
        };
        let path = path.as_ref();
        let plugin = host.load(path).map_err(|e| {
            Error::new(format!(
                "loading script module '{id}' from {}: {e}",
                path.display()
            ))
        })?;
        Ok(slot.insert(plugin))
    }

    /// Call a typed Host.Export delegate synchronously.
    pub fn call<R: ReturnValue>(
        &mut self,
        id: &str,
        export: &str,
        args: impl Arguments,
    ) -> Result<R, Error> {
        self.modules
            .get_mut(id)
            .ok_or_else(|| Error::new(format!("unknown script module '{id}'")))?
            .call(export, args)
            .map_err(|e| Error::new(format!("script module '{id}', export '{export}': {e}")))
    }

    /// Access logs and other state without invoking the module.
    pub fn get(&self, id: &str) -> Option<&Plugin> {
        self.modules.get(id)
    }

    /// Access the core API for explicit reloads, timing or updates.
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Plugin> {
        self.modules.get_mut(id)
    }

    /// Poll all modules in ID order, returning only changes and errors.
    /// A failed revision keeps the previous instance running. Other modules
    /// are still polled. Call this only when the host wants synchronous reload.
    pub fn poll_reloads(&mut self) -> Vec<(String, Result<(), Error>)> {
        self.modules
            .iter_mut()
            .filter_map(|(id, plugin)| {
                let change = match plugin.poll_reload() {
                    Ok(false) => return None,
                    Ok(true) => Ok(()),
                    Err(e) => Err(e),
                };
                Some((id.clone(), change))
            })
            .collect()
    }

    /// Drop a module and release its managed instance. Host-owned effects remain.
    pub fn unload(&mut self, id: &str) -> bool {
        self.modules.remove(id).is_some()
    }
}
