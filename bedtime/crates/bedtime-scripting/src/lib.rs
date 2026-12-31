//! Trusted C# modules. The application decides which programs may run.
use bevy::prelude::*;

pub use rust_cs as runtime;
pub use rust_cs_bevy as ecs;
pub use rust_cs_bevy::ScriptModules;

/// Provide a module registry without starting CoreCLR or executing any scripts.
pub struct ScriptingPlugin;

impl Plugin for ScriptingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScriptModules>();
    }
}
