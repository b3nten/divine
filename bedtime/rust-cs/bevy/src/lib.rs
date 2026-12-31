//! Run trusted C# span systems on Bevy's dense ECS query results.
//!
//! Each nonempty, matching table gets a single synchronous batch call. The
//! normal Bevy query owns all access and change detection; the adapter never
//! stores a world pointer or mirrors an entity or component.
extern crate self as rust_cs_bevy;

#[cfg(feature = "assets")]
mod assets;
#[cfg(feature = "assets")]
pub use assets::ScriptAssets;
#[cfg(feature = "audio")]
mod audio;
mod dynamic;
mod events;
mod game;
pub use game::CSharpGame;
#[cfg(feature = "graphics")]
mod graphics;
#[cfg(feature = "graphics3d")]
mod graphics3d;
#[cfg(feature = "graphics3d")]
pub use graphics3d::Graphics3dAssets;
mod input;
mod manifest;
mod messages;
mod modules;
pub use modules::ScriptModules;
mod native;
#[cfg(feature = "ui")]
mod ui;
use bevy_app::{App, First, Plugin, Update};
use bevy_ecs::{
    component::{Mutable, StorageType},
    prelude::*,
};
pub use dynamic::{DynamicPlugin, ScriptComponents, ScriptResources, resolve_entity};
pub use events::{ScriptEvent, ScriptEvents};
pub use messages::{ScriptMessage, ScriptMessages};
pub use native::DynamicBuilder;
use rust_cs::{CSharp, CSharpPod, Error};
/// Map public fields or methods of a dependency's component to a local POD view.
///
/// ```
/// use rust_cs_bevy::{bridge_component, DynamicPlugin};
/// use bevy_transform::components::Transform;
/// bridge_component! {
///     Transform as Position {
///         x: f32 = translation.x,
///         y: f32 = translation.y,
///     }, create: |p| Transform::from_xyz(p.x, p.y, 0.)
/// }
/// let mut builder = DynamicPlugin::builder(rust_cs::CSharp::new());
/// Position::register(&mut builder).unwrap();
/// ```
///
/// Rust type-checks every field path against the source component.
///
/// ```compile_fail
/// use rust_cs_bevy::bridge_component;
/// bridge_component! {
///     bevy_transform::components::Transform as Position {
///         x: f32 = translation.missing,
///     }
/// }
/// ```
pub use rust_cs_derive::bridge_component;

/// Generate a view of a Bevy resource. Omit all setters for read-only access.
///
/// ```
/// use rust_cs_bevy::{bridge_resource, DynamicPlugin};
/// use bevy_time::{Time, Virtual};
/// bridge_resource! {
///     Time<Virtual> as Clock {
///         elapsed: f32 { get: |t| t.elapsed_secs() }
///     }
/// }
/// let mut builder = DynamicPlugin::builder(rust_cs::CSharp::new());
/// Clock::register(&mut builder).unwrap();
/// ```
pub use rust_cs_derive::bridge_resource;
use std::{any::TypeId, marker::PhantomData, path::Path, sync::Mutex, time::Duration};

/// Per-plugin backing storage for shared field values. Clones refer to the same store.
#[derive(Resource, Clone)]
pub struct ScriptValues(pub(crate) rust_cs::SharedValues);

impl std::ops::Deref for ScriptValues {
    type Target = rust_cs::SharedValues;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Non-fixed script step in seconds. Defaults to 60 Hz. FixedUpdate uses Bevy fixed time.
#[derive(Resource, Debug, Clone, Copy)]
pub struct ScriptDelta(pub f32);

impl Default for ScriptDelta {
    fn default() -> Self {
        Self(1. / 60.)
    }
}

/// Copy Bevy's virtual time step into scripts. With `DefaultPlugins`, order
/// this system in `PreUpdate` with `.before(CSharpUpdate)` to respect Bevy pause and time scaling.
pub fn sync_script_delta(clock: Res<bevy_time::Time>, mut delta: ResMut<ScriptDelta>) {
    delta.0 = clock.delta_secs();
}

/// Order other Bevy systems before or after C# batch processing.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CSharpUpdate;

/// Aggregated diagnostics, cleared at the start of each frame. Counts include
/// batches that threw: their writes may already be visible to downstream systems.
#[derive(Resource, Debug, Default)]
pub struct ScriptReport {
    pub rows: usize,
    pub batches: usize,
    pub logs: Vec<String>,
    pub errors: Vec<String>,
    pub reloaded: bool,
}

#[derive(Resource)]
struct Installed;

fn install_resources(app: &mut App) {
    if !app.world().contains_resource::<Installed>() {
        app.insert_resource(Installed)
            .init_resource::<ScriptDelta>()
            .init_resource::<ScriptReport>()
            .add_systems(First, begin_frame);
    }
}

fn begin_frame(mut report: ResMut<ScriptReport>) {
    report.rows = 0;
    report.batches = 0;
    report.logs.clear();
    report.errors.clear();
    report.reloaded = false;
}

struct Runner {
    script: rust_cs::Plugin,
    export: String,
    watch: bool,
    first_frame: bool,
}

/// A validated, loaded script system for a writable `W` and read-only `R`.
/// Loading runs startup immediately; adding the plugin transfers the live
/// instance into an `Update` system. Use another instance for another export.
pub struct CSharpPlugin<W, R> {
    // Bevy only passes &self to Plugin::build. Take the script exactly once,
    // rather than recompiling or re-running its startup in build().
    runner: Mutex<Option<Runner>>,
    columns: PhantomData<fn() -> (W, R)>,
}

impl<W, R> CSharpPlugin<W, R>
where
    W: Component<Mutability = Mutable> + CSharpPod,
    R: Component + CSharpPod,
{
    /// Register both columns, load a file or directory and validate the batch
    /// export before adding any systems to Bevy. Sparse columns are unsupported.
    ///
    /// # Safety
    /// The script (including all future reloads) must obey the safety contract
    /// of [`rust_cs::Plugin::call_batch`]. It may not retain pointers or spans,
    /// write to `R`, or access the borrowed data through another alias, even
    /// via callbacks. All script work on these columns must finish synchronously.
    pub unsafe fn load(
        mut host: CSharp,
        path: impl AsRef<Path>,
        export: impl Into<String>,
    ) -> Result<Self, Error> {
        if TypeId::of::<W>() == TypeId::of::<R>() {
            return Err(Error::new(
                "writable and read-only components must be different types",
            ));
        }
        if W::STORAGE_TYPE != StorageType::Table || R::STORAGE_TYPE != StorageType::Table {
            return Err(Error::new(
                "C# batches require table storage; sparse components are unsupported",
            ));
        }
        host.register_pod::<W>()?;
        host.register_pod::<R>()?;
        let export = export.into();
        let mut script = host.load(path)?;
        script.require_batch::<W, R>(&export)?;
        Ok(Self {
            runner: Mutex::new(Some(Runner {
                script,
                export,
                watch: false,
                first_frame: true,
            })),
            columns: PhantomData,
        })
    }

    /// Poll once before query iteration, even on frames with no matching rows.
    /// A failed reload leaves the old script live and reports the error once.
    pub fn watch(mut self, interval: Duration, debounce: Duration) -> Self {
        let runner = self.runner.get_mut().unwrap().as_mut().unwrap();
        runner.watch = true;
        runner.script.set_reload_timing(interval, debounce);
        self
    }
}

impl<W, R> Plugin for CSharpPlugin<W, R>
where
    W: Component<Mutability = Mutable> + CSharpPod,
    R: Component + CSharpPod,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let mut runner = self
            .runner
            .lock()
            .unwrap()
            .take()
            .expect("script already installed");
        install_resources(app);
        let system = move |mut query: Query<(&mut W, &R)>,
                           delta: Res<ScriptDelta>,
                           mut report: ResMut<ScriptReport>| {
            runner.run(&mut query, delta.0, &mut report);
        };
        app.add_systems(Update, system.in_set(CSharpUpdate));
    }
}

impl Runner {
    fn run<W, R>(&mut self, query: &mut Query<(&mut W, &R)>, dt: f32, report: &mut ScriptReport)
    where
        W: Component<Mutability = Mutable> + CSharpPod,
        R: Component + CSharpPod,
    {
        if self.first_frame {
            report.logs.extend_from_slice(self.script.logs());
            self.first_frame = false;
        }
        if self.watch {
            match self.script.poll_reload() {
                Ok(true) => {
                    report.reloaded = true;
                    report.logs.extend_from_slice(self.script.logs());
                }
                Err(error) => report
                    .errors
                    .push(format!("{} reload: {error}", self.export)),
                Ok(false) => {}
            }
        }
        // Host.OnUpdate is a per-frame callback, not a per-table callback.
        // Run it once even while the query is empty, before borrowing any rows.
        if let Err(error) = self.script.update(dt) {
            report
                .errors
                .push(format!("{} update: {error}", self.export));
            return;
        }
        report.logs.extend_from_slice(self.script.logs());

        // A sparse *default filter* can still make otherwise dense columns
        // non-contiguous. Never bypass Bevy's filtering to get at those rows.
        let batches = match query.contiguous_iter_mut() {
            Ok(batches) => batches,
            Err(error) => {
                report.errors.push(format!("{}: {error}", self.export));
                return;
            }
        };
        for (mut writable, readable) in batches {
            report.rows += writable.len();
            report.batches += 1;
            // DerefMut on ContiguousMut marks the entire matched range changed
            // (including summary ticks). This also covers partial writes on throw.
            // SAFETY: Bevy proves the two query borrows are disjoint and live
            // for this iteration. The unsafe constructor covers script behavior.
            let result = unsafe {
                self.script
                    .call_batch(&self.export, &mut writable, readable, dt)
            };
            if let Err(error) = result {
                report.errors.push(format!("{}: {error}", self.export));
                break;
            }
            report.logs.extend_from_slice(self.script.logs());
        }
    }
}
