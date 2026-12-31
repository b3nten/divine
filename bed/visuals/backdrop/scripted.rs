//! The editor chooses a trusted installation. A workspace never supplies a source path.
use super::{Backdrops, RESCAN, scene};
use bedtime::{
    scripting::{ScenePalette, ScriptScene},
    ui::{Theme, theme::Rgba, viewport_image},
    workbench::BedtimeWorldExt,
};
use bevy::prelude::*;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

pub const PREFIX: &str = "script:";
/// The scene seeded into a new backdrops folder.
pub const SEEDED: &str = "Flyover";

/// Only seed an entirely new directory. Never add executable code to a user's scene.
pub fn seed(folder: &Path) -> std::io::Result<()> {
    let flyover = folder.join(SEEDED);
    match fs::create_dir(&flyover) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e),
    }
    if let Err(e) = fs::write(flyover.join("Main.cs"), include_str!("Flyover.cs")) {
        let _ = fs::remove_dir(&flyover);
        return Err(e);
    }
    Ok(())
}

/// Resolve through the installation list even for restored or hand-edited settings.
pub fn installed(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut scripts: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let main = entry.path().join("Main.cs");
            if name.starts_with('.')
                || !entry.file_type().ok()?.is_dir()
                || !fs::symlink_metadata(&main).ok()?.is_file()
            {
                return None;
            }
            Some((name, main))
        })
        .collect();
    scripts.sort();
    scripts
}

/// The theme's colours as a C# scene sees them.
fn palette(theme: &Theme) -> ScenePalette {
    let rgb = |color: Rgba| [color[0], color[1], color[2]];
    ScenePalette {
        background: rgb(theme.palette.background),
        panel: rgb(theme.palette.panel_background),
        text: rgb(theme.palette.text),
        muted: rgb(theme.palette.muted),
        accent: rgb(theme.palette.accent),
    }
}

#[derive(Default)]
pub(super) struct Selection {
    name: String,
    last_read: Option<Instant>,
    revision: Option<Result<(PathBuf, Vec<u8>), String>>,
    pending: Option<Entity>,
    active: Option<Entity>,
    image: Handle<Image>,
    stopped: bool,
    palette: Option<ScenePalette>,
}

impl Selection {
    fn clear(&mut self, world: &mut World) {
        for root in [self.pending, self.active].into_iter().flatten() {
            world.despawn(root);
        }
        scene::retire(world, &self.image);
        *self = Self::default();
    }

    fn scan(&mut self, world: &mut World, palette: ScenePalette) -> Result<(), String> {
        if self.last_read.is_some_and(|at| at.elapsed() < RESCAN) {
            return Ok(());
        }
        self.last_read = Some(Instant::now());
        let path = world
            .resource::<Backdrops>()
            .folder
            .as_deref()
            .and_then(|folder| {
                installed(folder)
                    .into_iter()
                    .find(|(name, _)| *name == self.name)
            })
            .map(|(_, path)| path);
        let revision = path
            .ok_or_else(|| "No installed Main.cs".to_owned())
            .and_then(|path| {
                fs::read(&path)
                    .map(|bytes| (path, bytes))
                    .map_err(|e| e.to_string())
            });
        if self.revision.as_ref() == Some(&revision) {
            return Ok(());
        }
        if let Some(pending) = self.pending.take() {
            world.despawn(pending);
        }
        let (path, _) = self
            .revision
            .insert(revision)
            .as_ref()
            .map_err(Clone::clone)?;
        self.pending = Some(ScriptScene::load(world, path, palette)?);
        Ok(())
    }

    fn tick(&mut self, world: &mut World, delta: f32, palette: ScenePalette) -> Result<(), String> {
        if let Some(root) = self.pending {
            let layer = scene::free_layer(world);
            let ready = ScriptScene::start(world, root, self.image.clone(), layer, palette);
            if !matches!(ready, Ok(false)) {
                self.pending = None;
                // Try the first frame before retiring the last good revision.
                if let Err(error) =
                    ready.and_then(|_| ScriptScene::update(world, root, delta, palette))
                {
                    world.despawn(root);
                    return Err(error);
                }
                if let Some(old) = self.active.replace(root) {
                    world.despawn(old);
                }
                self.stopped = false;
                world.insert_resource(scene::SceneImage(self.image.clone()));
                return Ok(());
            }
        }
        if let Some(active) = self.active.filter(|_| !self.stopped)
            && let Err(error) = ScriptScene::update(world, active, delta, palette)
        {
            self.stopped = true;
            return Err(error);
        }
        Ok(())
    }
}

pub(super) fn update(world: &mut World, mut state: Local<Selection>) {
    let name = world
        .resource::<Backdrops>()
        .chosen()
        .strip_prefix(PREFIX)
        .unwrap_or_default();
    if name != state.name {
        let name = name.to_owned();
        state.clear(world);
        if !name.is_empty() {
            state.image = world
                .resource_mut::<Assets<Image>>()
                .add(viewport_image(UVec2::ONE));
            state.name = name;
        }
    }
    if state.name.is_empty() {
        return;
    }
    let Some((theme, moving)) = scene::surface_style(world) else {
        return;
    };
    let palette = palette(&theme);
    let delta = if moving {
        world.resource::<Time<Real>>().delta_secs().min(0.1)
    } else {
        0.
    };
    // A paused scene still restyles when the theme changes.
    let restyle = state.palette != Some(palette);
    let ticked = delta > 0. || restyle || state.pending.is_some();
    let result = state.scan(world, palette).and_then(|_| {
        if ticked {
            state.tick(world, delta, palette)
        } else {
            Ok(())
        }
    });
    let drew = ticked && result.is_ok();
    state.palette = Some(palette);
    if let Err(error) = result {
        world
            .bedtime_mut()
            .notify_failure(&format!("C# backdrop {}", state.name), Err::<(), _>(error));
    }
    if drew || state.pending.is_some() || (moving && state.active.is_some() && !state.stopped) {
        scene::request_frame(world);
    }
}
