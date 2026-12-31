//! Configure one ECS program on an existing Bevy app.
use crate::{CSharpUpdate, DynamicBuilder, DynamicPlugin, ScriptReport, sync_script_delta};
use bevy_app::{App, Last, PluginsState, PreUpdate};
use bevy_ecs::prelude::*;
use rust_cs::{CSharp, Error};
use std::path::PathBuf;

#[cfg(feature = "graphics")]
#[derive(Default)]
enum Graphics {
    #[default]
    None,
    Two,
    #[cfg(feature = "graphics3d")]
    Three,
}

#[derive(Default)]
struct Bindings {
    hierarchy: bool,
    #[cfg(feature = "graphics")]
    graphics: Graphics,
    #[cfg(feature = "ui")]
    ui: bool,
    #[cfg(feature = "audio")]
    audio: bool,
}

/// A trusted C# game with opt-in native bindings. Add Bevy plugins first.
/// Configuration and editor generation never run the script. Installation
/// is fallible so a host can decide how to present compilation diagnostics.
#[must_use]
pub struct CSharpGame {
    path: PathBuf,
    builder: DynamicBuilder,
    bindings: Bindings,
    watch: bool,
    manual_delta: bool,
    quiet: bool,
    collect: bool,
}

impl CSharpGame {
    /// Use a .cs file or a directory of scripts declaring ECS systems.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::with_host(path, CSharp::new())
    }

    /// Use a host with additional registered Rust functions, objects or types.
    pub fn with_host(path: impl Into<PathBuf>, host: CSharp) -> Self {
        Self {
            path: path.into(),
            builder: DynamicPlugin::builder(host),
            bindings: Bindings::default(),
            watch: false,
            manual_delta: false,
            quiet: false,
            collect: false,
        }
    }

    /// Register additional native components and resources. The selected
    /// built-in bindings are added afterwards, on generation or installation.
    pub fn builder_mut(&mut self) -> &mut DynamicBuilder {
        &mut self.builder
    }

    /// Include Parent and Children query views.
    pub fn hierarchy(mut self) -> Self {
        self.bindings.hierarchy = true;
        self
    }

    /// Include the 2D camera, transform, image, sprite and animation bindings.
    #[cfg(feature = "graphics")]
    pub fn graphics2d(mut self) -> Self {
        if matches!(self.bindings.graphics, Graphics::None) {
            self.bindings.graphics = Graphics::Two;
        }
        self
    }

    /// Include all 2D and 3D bindings with full local transforms.
    #[cfg(feature = "graphics3d")]
    pub fn graphics3d(mut self) -> Self {
        self.bindings.graphics = Graphics::Three;
        self
    }

    /// Include Bevy UI and the camera and image bindings it uses.
    #[cfg(feature = "ui")]
    pub fn ui(mut self) -> Self {
        self.bindings.ui = true;
        self.graphics2d()
    }

    /// Include sound loading and playback.
    #[cfg(feature = "audio")]
    pub fn audio(mut self) -> Self {
        self.bindings.audio = true;
        self
    }

    /// Poll for compatible script changes using the runtime's default timing.
    pub fn watch(mut self) -> Self {
        self.watch = true;
        self
    }

    /// Leave ScriptDelta under host control even when Bevy Time is present.
    pub fn manual_delta(mut self) -> Self {
        self.manual_delta = true;
        self
    }

    /// Keep reports available as a resource without printing them to the console.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    /// Enable the same tracing and pinning rules as [DynamicPlugin::collect_shared_values].
    pub fn collect_shared_values(mut self) -> Self {
        self.collect = true;
        self
    }

    fn bind(&mut self, _app: &App) -> Result<(), Error> {
        if self.bindings.hierarchy {
            self.builder.register_hierarchy()?;
        }
        #[cfg(any(feature = "graphics", feature = "audio"))]
        let server = || {
            _app.world()
                .get_resource::<bevy_asset::AssetServer>()
                .ok_or_else(|| Error::new("C# asset bindings require Bevy's AssetPlugin. Install it or DefaultPlugins first."))
        };
        #[cfg(feature = "graphics")]
        match self.bindings.graphics {
            Graphics::None => {}
            Graphics::Two => {
                self.builder.register_graphics(server()?)?;
            }
            #[cfg(feature = "graphics3d")]
            Graphics::Three => {
                self.builder.register_graphics3d(server()?)?;
            }
        }
        #[cfg(feature = "ui")]
        if self.bindings.ui {
            self.builder.register_ui()?;
        }
        #[cfg(feature = "audio")]
        if self.bindings.audio {
            self.builder.register_audio(server()?)?;
        }
        Ok(())
    }

    /// Generate an IDE project using the same native bindings as installation.
    pub fn generate_project(mut self, app: &App) -> Result<(), Error> {
        self.bind(app)?;
        self.builder.generate_project(&self.path)
    }

    /// Compile and install the program once, before finishing plugin setup.
    /// Uses Bevy's virtual time when available. Reports remain in [ScriptReport].
    ///
    /// # Safety
    /// The entire script and any future reloads must satisfy the synchronous
    /// span and callback contracts of [DynamicPlugin::load].
    pub unsafe fn install(mut self, app: &mut App) -> Result<(), Error> {
        if app.is_plugin_added::<DynamicPlugin>() {
            return Err(Error::new("this app already has a C# ECS program"));
        }
        if matches!(
            app.plugins_state(),
            PluginsState::Finished | PluginsState::Cleaned
        ) {
            return Err(Error::new(
                "install the C# game before finishing Bevy plugin setup",
            ));
        }
        self.bind(app)?;
        let path = self.path;
        // SAFETY: callers accept the same contract, including future revisions.
        let mut plugin = unsafe { self.builder.load(&path) }
            .map_err(|error| Error::new(format!("loading C# game {}: {error}", path.display())))?;
        if self.watch {
            plugin = plugin.watch_default();
        }
        if self.collect {
            plugin = plugin.collect_shared_values();
        }
        app.add_plugins(plugin);
        if !self.manual_delta {
            app.add_systems(
                PreUpdate,
                sync_script_delta
                    .run_if(resource_exists::<bevy_time::Time>)
                    .before(CSharpUpdate),
            );
        }
        if !self.quiet {
            app.add_systems(Last, move |report: Res<ScriptReport>| {
                for message in &report.logs {
                    println!("{message}");
                }
                for error in &report.errors {
                    eprintln!("{}: {error}", path.display());
                }
            });
        }
        Ok(())
    }
}
