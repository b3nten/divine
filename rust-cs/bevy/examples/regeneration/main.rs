use bevy_app::App;
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptDelta, ScriptReport};
use std::{env, thread, time::Duration};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/regeneration");

fn main() -> Result<(), Error> {
    let mut cs = CSharp::new();
    let watch = match env::args().nth(1).as_deref() {
        Some("--generate") => {
            cs.enable_ecs();
            return cs.generate_project(SCRIPTS);
        }
        Some("--watch") => true,
        None => false,
        _ => return Err(Error::new("expected --generate, --watch or no argument")),
    };
    // SAFETY: these trusted scripts (and edits during watch) use the spans
    // only in their callbacks and only mutate the declared writable column.
    let mut plugin = unsafe { DynamicPlugin::load(cs, SCRIPTS)? };
    if watch {
        plugin = plugin.watch(Duration::from_millis(200), Duration::from_millis(150));
    }
    let mut app = App::new();
    app.insert_resource(ScriptDelta(1.0)).add_plugins(plugin);
    for frame in 1.. {
        app.update();
        let world = app.world();
        let report = world.resource::<ScriptReport>();
        for message in &report.logs {
            println!("{message}");
        }
        for error in &report.errors {
            eprintln!("{error}");
        }
        if report.reloaded {
            println!("Reloaded systems; kept the world.");
        }
        // Inspection only: no Rust Health or Regeneration definition.
        let components = world.resource::<ScriptComponents>();
        let mut health = Vec::new();
        for e in world.iter_entities() {
            if let Ok(hp) = components.read_f32(world, e.id(), "Health", "Current") {
                health.push(hp);
            }
        }
        health.sort_by(f32::total_cmp);
        println!(
            "Frame {frame}: health {health:?} ({} matching rows)",
            report.rows
        );
        if !watch && frame == 3 {
            break;
        }
        if watch {
            thread::sleep(Duration::from_secs(1));
        }
    }
    Ok(())
}
