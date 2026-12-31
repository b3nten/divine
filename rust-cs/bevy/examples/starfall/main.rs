//! Minimal Bevy host for a C# game. Without `graphics` the same scripts run a
//! deterministic smoke test, so gameplay can be exercised on a headless machine.
use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_input::{ButtonInput, keyboard::KeyCode};
use bevy_transform::components::Transform;
use rust_cs::{CSharp, CSharpPod, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptDelta, ScriptReport};
use std::sync::{Arc, Mutex};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/starfall");

// Presentation contract. Bevy owns this column; C# chooses the art and layout.
#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
struct Visual {
    pub width: f32,
    pub height: f32,
    pub angle: f32,
    pub tint: u32,
}

#[derive(Resource, Clone, Default)]
struct WindowTitle(Arc<Mutex<String>>);

fn main() -> Result<(), Error> {
    let title = WindowTitle::default();
    let mut cs = CSharp::new();
    let output = title.clone();
    cs.register_function("title", move |text: String| {
        *output.0.lock().unwrap() = text
    })?;

    let mut builder = DynamicPlugin::builder(cs);
    builder.register_native::<Visual>()?;
    builder.register_transform()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|s| s == "--generate") {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: the bundled game only uses spans during synchronous callbacks,
    // writing to the declared output and queuing structural edits via Commands.
    let mut game = unsafe { builder.load(SCRIPTS)? };
    if args.iter().any(|s| s == "--watch") {
        game = game.watch(
            std::time::Duration::from_millis(200),
            std::time::Duration::from_millis(150),
        );
    }
    let mut app = App::new();
    app.insert_resource(title.clone());
    #[cfg(feature = "graphics")]
    if !args.iter().any(|s| s == "--headless") {
        graphics::run(app, game);
        return Ok(());
    }
    #[cfg(feature = "graphics")]
    graphics::headless(&mut app);
    app.add_plugins(game).insert_resource(ScriptDelta(1. / 60.));
    let mut peak = 0;
    for frame in 0..600 {
        // Simulate the same Bevy keys the windowed version receives.
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        if frame % 60 == 0 {
            keys.release_all();
            keys.press(if frame % 120 == 0 {
                KeyCode::KeyD
            } else {
                KeyCode::KeyA
            });
        }
        app.update();
        let report = app.world().resource::<ScriptReport>();
        if !report.errors.is_empty() {
            return Err(Error::new(report.errors.join("\n")));
        }
        peak = peak.max(report.rows);
    }
    let world = app.world_mut();
    let count = world.query::<(&Transform, &Visual)>().iter(world).count();
    #[cfg(feature = "graphics")]
    assert_eq!(
        count,
        world
            .query::<(&Transform, &Visual, &bevy::prelude::Sprite)>()
            .iter(world)
            .count()
    );
    let title = title.0.lock().unwrap();
    assert!(peak > 1 && count > 1 && !title.is_empty());
    println!("600 headless frames, {count} visuals, {peak} peak queried rows\n{title}");
    Ok(())
}

#[cfg(feature = "graphics")]
mod graphics {
    use super::{DynamicPlugin, ScriptReport, Visual, WindowTitle};
    use bevy::prelude::*;
    use rust_cs_bevy::{CSharpUpdate, sync_script_delta};

    // Exercise the same sprite creation and transform propagation without a
    // window or a GPU when running the graphical binary with --headless.
    pub fn headless(app: &mut App) {
        app.add_plugins(bevy_transform::TransformPlugin)
            .add_systems(Update, present.after(CSharpUpdate));
    }

    pub fn run(mut app: App, game: DynamicPlugin) {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Starfall".into(),
                resolution: (800, 540).into(),
                resizable: false,
                ..default()
            }),
            ..default()
        }))
        .insert_resource(Time::<Virtual>::from_max_delta(
            std::time::Duration::from_millis(50),
        ))
        .insert_resource(ClearColor(Color::srgb_u8(10, 13, 33)))
        .add_plugins(game)
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(PreUpdate, sync_script_delta.before(CSharpUpdate))
        .add_systems(Update, present.after(CSharpUpdate))
        .run();
    }

    fn present(
        mut commands: Commands,
        mut visuals: Query<(Entity, &Visual, &mut Transform), Without<Sprite>>,
        mut windows: Query<&mut Window>,
        title: Res<WindowTitle>,
        report: Res<ScriptReport>,
    ) {
        for (entity, visual, mut transform) in &mut visuals {
            let [r, g, b, a] = visual.tint.to_be_bytes();
            transform.rotation = Quat::from_rotation_z(visual.angle);
            commands.entity(entity).insert(Sprite::from_color(
                Color::srgba_u8(r, g, b, a),
                Vec2::new(visual.width, visual.height),
            ));
        }
        for message in &report.errors {
            eprintln!("{message}");
        }
        let title = title.0.lock().unwrap();
        for mut window in &mut windows {
            if window.title != *title {
                window.title.clone_from(&title);
            }
        }
    }
}
