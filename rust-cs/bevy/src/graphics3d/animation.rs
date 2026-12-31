//! One script controller per model root. Bevy owns all players, curves and blending.
use crate::{CSharpUpdate, DynamicBuilder, ScriptReport, ScriptValues};
use bevy::{
    animation::{RepeatAnimation, prelude::*},
    app::AnimationSystems,
    prelude::*,
    world_serialization::{InstanceId, WorldInstance, WorldInstanceSpawner},
};
use rust_cs::{CSharpPod, Error, PodBool, StringId};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
    time::Duration,
};

#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
struct Animator {
    pub clip: StringId,
    // One-based for indexed requests. An empty name and number zero mean stop.
    pub clip_number: i32,
    pub speed: f32,
    pub fade_seconds: f32,
    pub seek_seconds: f32,
    pub position_seconds: f32,
    pub duration_seconds: f32,
    pub clip_count: i32,
    pub current_index: i32,
    pub paused: PodBool,
    pub looping: PodBool,
    pub ready: PodBool,
    pub finished: PodBool,
    pub failed: PodBool,
    pub blending: PodBool,
    pub requested: PodBool,
    pub seeking: PodBool,
}

struct Library {
    graph: Handle<AnimationGraph>,
    nodes: Vec<AnimationNodeIndex>,
}

#[derive(PartialEq, Clone, Copy)]
struct Controls {
    speed: f32,
    paused: bool,
    looping: bool,
}

#[derive(Component)]
struct Playback {
    instance: InstanceId,
    file: Handle<Gltf>,
    players: Vec<Entity>,
    library: Option<Arc<Library>>,
    current: Option<usize>,
    applied: Option<Controls>,
}

// Bevy advances transition weights even on a paused player. Store the transition
// state here while paused so both the pose and its blend weights freeze.
#[derive(Component, Default)]
struct PausedFade(Option<AnimationTransitions>);

pub(super) fn register(builder: &mut DynamicBuilder) -> Result<(), Error> {
    builder.register_native::<Animator>()?;
    builder
        .host
        .add_binding_source(include_str!("Animation.cs"));
    builder.installers.push(Box::new(|app, _| {
        app.add_systems(
            PostUpdate,
            (
                (detach, attach, bind_graphs, control)
                    .chain()
                    .after(CSharpUpdate)
                    .before(AnimationSystems)
                    .run_if(resource_exists::<WorldInstanceSpawner>)
                    .run_if(resource_exists::<Assets<Gltf>>)
                    .run_if(resource_exists::<Assets<AnimationGraph>>),
                feedback.after(AnimationSystems),
            ),
        );
    }));
    Ok(())
}

type Detached = Or<(
    Without<Animator>,
    Without<WorldAssetRoot>,
    Without<WorldInstance>,
)>;

fn detach(
    mut commands: Commands,
    removed: Query<(Entity, &Playback), Detached>,
    mut players: Query<&mut AnimationPlayer>,
    mut animators: Query<&mut Animator>,
) {
    for (entity, playback) in &removed {
        for &id in &playback.players {
            if let Ok(mut player) = players.get_mut(id) {
                player.stop_all();
                commands
                    .entity(id)
                    .remove::<(AnimationGraphHandle, AnimationTransitions, PausedFade)>();
            }
        }
        if let Ok(mut a) = animators.get_mut(entity) {
            a.ready = false.into();
            a.current_index = -1;
        }
        commands.entity(entity).remove::<Playback>();
    }
}

fn attach(
    mut commands: Commands,
    mut roots: Query<(
        Entity,
        &mut Animator,
        &WorldAssetRoot,
        &WorldInstance,
        Option<&Playback>,
    )>,
    spawner: Res<WorldInstanceSpawner>,
    players: Query<(), With<AnimationPlayer>>,
    server: Res<AssetServer>,
    mut report: ResMut<ScriptReport>,
) {
    for (entity, mut animator, root, instance, existing) in &mut roots {
        if existing.is_some_and(|p| {
            p.instance == **instance && p.players.iter().all(|id| players.contains(*id))
        }) {
            continue;
        }
        animator.ready = false.into();
        animator.current_index = -1;
        if !spawner.instance_is_ready(**instance) {
            if existing.is_some() {
                commands.entity(entity).remove::<Playback>();
            }
            if !animator.failed.get()
                && let Some(bevy::asset::LoadState::Failed(error)) =
                    server.get_load_state(root.0.id())
            {
                animator.failed = true.into();
                report
                    .errors
                    .push(format!("Animation scene failed to load: {error}"));
            }
            continue;
        }
        let Some(path) = root.0.path() else {
            if !animator.failed.get() {
                report
                    .errors
                    .push("Animator requires a file-backed glTF scene".into());
                animator.failed = true.into();
            }
            continue;
        };
        // Instance membership excludes child prefabs and nested model roots.
        let targets = spawner
            .iter_instance_entities(**instance)
            .filter(|id| players.contains(*id))
            .collect();
        commands.entity(entity).insert(Playback {
            instance: **instance,
            file: server.load(path.without_label().into_owned()),
            players: targets,
            library: None,
            current: None,
            applied: None,
        });
    }
}

fn bind_graphs(
    mut commands: Commands,
    mut roots: Query<(&mut Animator, &mut Playback)>,
    gltfs: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut cache: Local<HashMap<AssetId<Gltf>, Weak<Library>>>,
    mut report: ResMut<ScriptReport>,
) {
    cache.retain(|_, library| library.strong_count() != 0);
    for (mut a, mut playback) in &mut roots {
        if let Some(library) = playback.library.as_ref() {
            // Inserting a fresh Animator on an existing root replaces its POD
            // fields while the native player and graph remain attached.
            if !a.ready.get() && !library.nodes.is_empty() && !playback.players.is_empty() {
                a.clip_count = library.nodes.len() as i32;
                a.ready = true.into();
                a.requested = true.into();
            }
            continue;
        }
        let Some(file) = gltfs.get(&playback.file) else {
            continue;
        };
        let library = cache
            .get(&playback.file.id())
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                let (graph, nodes) = AnimationGraph::from_clips(file.animations.iter().cloned());
                let library = Arc::new(Library {
                    graph: graphs.add(graph),
                    nodes,
                });
                cache.insert(playback.file.id(), Arc::downgrade(&library));
                library
            });
        a.clip_count = library.nodes.len() as i32;
        if library.nodes.is_empty() || playback.players.is_empty() {
            a.failed = true.into();
            report.errors.push(format!(
                "No playable animations in {:?}",
                playback.file.path().unwrap()
            ));
        } else {
            for &id in &playback.players {
                commands.entity(id).insert((
                    AnimationGraphHandle(library.graph.clone()),
                    AnimationTransitions::new(),
                    PausedFade::default(),
                ));
            }
            a.ready = true.into();
            a.requested = true.into();
        }
        playback.library = Some(library);
    }
}

impl Animator {
    fn selection(&self, file: &Gltf, values: &ScriptValues) -> Result<Option<usize>, String> {
        let name = values.resolve(self.clip).map_err(|e| e.to_string())?;
        if !name.is_empty() {
            let handle = file.named_animations.get(name.as_ref());
            return file
                .animations
                .iter()
                .position(|h| Some(h) == handle)
                .map(Some)
                .ok_or_else(|| format!("Unknown animation clip '{name}'"));
        }
        if self.clip_number == 0 {
            return Ok(None);
        }
        let index = i64::from(self.clip_number) - 1;
        if !(0..file.animations.len() as i64).contains(&index) {
            return Err(format!("Animation index {index} out of range"));
        }
        Ok(Some(index as usize))
    }
}

fn control(
    mut roots: Query<(&mut Animator, &mut Playback)>,
    mut players: Query<(
        &mut AnimationPlayer,
        &mut AnimationTransitions,
        &mut PausedFade,
    )>,
    gltfs: Res<Assets<Gltf>>,
    clips: Res<Assets<AnimationClip>>,
    values: Res<ScriptValues>,
    mut report: ResMut<ScriptReport>,
) {
    for (mut a, mut playback) in &mut roots {
        if !a.ready.get() {
            continue;
        }
        let controls = Controls {
            speed: a.speed,
            paused: a.paused.get(),
            looping: a.looping.get(),
        };
        // Leave Bevy in charge of advancing steady playback, including fades.
        let requested = a.requested.get();
        if !requested && !a.seeking.get() && playback.applied == Some(controls) {
            continue;
        }
        let Some(file) = gltfs.get(&playback.file) else {
            continue;
        };
        if requested {
            a.requested = false.into();
            match a.selection(file, &values) {
                Ok(index) => {
                    playback.current = index;
                    a.failed = false.into();
                }
                Err(error) => {
                    // Reject the entire selection, including Play's implicit resume.
                    a.failed = true.into();
                    a.seeking = false.into();
                    a.clip = StringId::default();
                    a.clip_number = playback.current.map_or(0, |i| i as i32 + 1);
                    if let Some(last) = playback.applied {
                        a.speed = last.speed;
                        a.paused = last.paused.into();
                        a.looping = last.looping.into();
                    }
                    report.errors.push(error);
                    continue;
                }
            }
        }
        let Some(library) = &playback.library else {
            continue;
        };
        let Some(index) = playback.current else {
            playback.applied = Some(controls);
            a.seeking = false.into();
            if requested {
                for &id in &playback.players {
                    if let Ok((mut player, mut fade, mut held)) = players.get_mut(id) {
                        player.stop_all();
                        *fade = AnimationTransitions::new();
                        held.0 = None;
                    }
                }
                a.current_index = -1;
                a.position_seconds = 0.;
                a.duration_seconds = 0.;
                a.blending = false.into();
                a.finished = false.into();
            }
            continue;
        };
        let Some(&node) = library.nodes.get(index) else {
            continue;
        };
        let Some(clip) = file.animations.get(index).and_then(|h| clips.get(h)) else {
            a.requested = requested.into();
            continue;
        };
        a.current_index = index as i32;
        a.duration_seconds = clip.duration();
        if !a.speed.is_finite() || a.speed < 0. {
            a.speed = 1.;
            report
                .errors
                .push("Animator speed must be finite and nonnegative".into());
        }
        for &id in &playback.players {
            let Ok((mut player, mut fade, mut held)) = players.get_mut(id) else {
                continue;
            };
            if let Some(previous) = held.0.take() {
                *fade = previous;
            }
            if requested {
                let duration = Duration::try_from_secs_f32(a.fade_seconds).unwrap_or_default();
                if duration.is_zero() || fade.get_main_animation() == Some(node) {
                    player.stop_all();
                    *fade = AnimationTransitions::new();
                }
                player.resume_all();
                let blending = fade.get_main_animation().is_some();
                let active = fade.play(&mut player, node, duration);
                if blending && a.paused.get() {
                    active.set_weight(0.);
                }
            }
            let Some(active) = player.animation_mut(node) else {
                continue;
            };
            active.set_repeat(if a.looping.get() {
                RepeatAnimation::Forever
            } else {
                RepeatAnimation::Never
            });
            if a.seeking.get() && a.seek_seconds.is_finite() {
                active.replay();
                active.set_seek_time(a.seek_seconds.clamp(0., clip.duration()));
            }
            for (_, animation) in player.playing_animations_mut() {
                animation.set_speed(a.speed);
            }
            if a.paused.get() {
                player.pause_all();
                held.0 = Some(std::mem::take(&mut *fade));
            } else {
                player.resume_all();
            }
        }
        playback.applied = Some(Controls {
            speed: a.speed,
            ..controls
        });
        a.seeking = false.into();
    }
}

fn feedback(mut roots: Query<(&mut Animator, &Playback)>, players: Query<&AnimationPlayer>) {
    for (mut a, playback) in &mut roots {
        let Some(index) = playback.current else {
            continue;
        };
        let Some(node) = playback
            .library
            .as_ref()
            .and_then(|library| library.nodes.get(index))
        else {
            continue;
        };
        let Some(player) = playback
            .players
            .first()
            .and_then(|id| players.get(*id).ok())
        else {
            continue;
        };
        let Some(active) = player.animation(*node) else {
            continue;
        };
        a.position_seconds = active.seek_time().min(a.duration_seconds);
        a.finished = active.is_finished().into();
        a.blending = (player.playing_animations().count() > 1).into();
    }
}
