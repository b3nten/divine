use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use rust_cs::{CSharp, CSharpPod, Error};
use rust_cs_bevy::{CSharpPlugin, CSharpUpdate, ScriptDelta, ScriptReport};
use std::{env, sync::mpsc, time::Duration};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/movement");

#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

fn observe(changed: Query<&Position, Changed<Position>>, report: Res<ScriptReport>) {
    for message in &report.logs {
        println!("{message}");
    }
    for error in &report.errors {
        eprintln!("{error}");
    }
    if report.reloaded {
        println!("Reloaded movement; kept the world.");
    }
    println!("{} rows in {} batch(es):", report.rows, report.batches);
    for p in &changed {
        println!("  ({:.1}, {:.1})", p.x, p.y);
    }
}

fn main() -> Result<(), Error> {
    let mut cs = CSharp::new();
    // Spawn is a game-specific binding. The callback never borrows the World.
    // Close the queue after initial load so reloading won't duplicate entities.
    let (send, receive) = mpsc::channel();
    cs.register_function("spawn", move |p: Position, v: Velocity| {
        send.send((p, v)).is_ok()
    })?;
    let watch = match env::args().nth(1).as_deref() {
        Some("--generate") => return cs.generate_project(SCRIPTS),
        Some("--watch") => true,
        None => false,
        _ => return Err(Error::new("expected --generate, --watch or no argument")),
    };
    // SAFETY: Movement and any trusted edits must use the two columns only for
    // the span callback, without retaining references or modifying velocities.
    let mut plugin = unsafe { CSharpPlugin::<Position, Velocity>::load(cs, SCRIPTS, "Movement")? };
    let mut entities: Vec<_> = receive.try_iter().collect();
    drop(receive);
    if watch {
        plugin = plugin.watch(Duration::from_millis(200), Duration::from_millis(150));
    }
    let mut app = App::new();
    app.insert_resource(ScriptDelta(0.5))
        .add_plugins(plugin)
        .add_systems(Startup, move |mut commands: Commands| {
            commands.spawn_batch(std::mem::take(&mut entities));
        })
        .add_systems(Update, observe.after(CSharpUpdate));
    if watch {
        loop {
            app.update();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    for _ in 0..3 {
        app.update();
    }
    Ok(())
}
