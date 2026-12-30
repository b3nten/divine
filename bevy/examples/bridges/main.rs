//! Bind two dependency-owned types without modifying either crate.
use bevy_app::App;
use bevy_time::{Time, Virtual};
use bevy_transform::components::Transform;
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptReport, bridge_component, bridge_resource};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/bridges");

bridge_component! {
    Transform as Position {
        x: f32 = translation.x,
        y: f32 = translation.y,
    }, create: |p| Transform::from_xyz(p.x, p.y, 0.)
}

bridge_resource! {
    Time<Virtual> as Clock {
        elapsed: f32 { get: |time| time.elapsed_secs() }
        speed: f32 {
            get: |time| time.relative_speed(),
            set: |time, speed| {
                if speed.is_finite() && speed >= 0. {
                    time.set_relative_speed(speed);
                }
            },
        }
    }
}

fn main() -> Result<(), Error> {
    let mut builder = DynamicPlugin::builder(CSharp::new());
    Position::register(&mut builder)?;
    Clock::register(&mut builder)?;
    if std::env::args().any(|arg| arg == "--generate") {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: Game.cs uses its borrowed views only within each system call.
    let plugin = unsafe { builder.load(SCRIPTS)? };
    let mut app = App::new();
    app.insert_resource(Time::<Virtual>::default())
        .add_plugins(plugin);
    let id = app
        .world_mut()
        .spawn(Transform::from_xyz(10., 20., 30.))
        .id();
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let translation = world.get::<Transform>(id).unwrap().translation;
    let speed = world.resource::<Time<Virtual>>().relative_speed();
    assert_eq!(report.rows, 2);
    assert_eq!(translation.to_array(), [11., 20., 30.]);
    assert_eq!(speed, 0.5);
    println!("Native translation {translation:?}, virtual clock speed {speed}");
    Ok(())
}
