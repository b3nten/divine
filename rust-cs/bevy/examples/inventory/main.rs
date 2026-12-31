//! C# owns the inventory schema. Rust awards a bonus between frames.
use bevy_app::App;
use rust_cs::{CSharp, CollectionId, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptReport, ScriptResources, ScriptValues};
use std::collections::HashMap;

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/inventory");

fn collect(app: &mut App) -> Result<(), Error> {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    if !report.errors.is_empty() {
        return Err(Error::new(report.errors.join("\n")));
    }
    for log in &report.logs {
        println!("{log}");
    }
    Ok(())
}

fn main() -> Result<(), Error> {
    let builder = DynamicPlugin::builder(CSharp::new());
    if std::env::args().any(|arg| arg == "--generate") {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: Game.cs uses its borrowed resource only within Collect.
    let game = unsafe { builder.load(SCRIPTS)? };
    let mut app = App::new();
    app.add_plugins(game);
    collect(&mut app)?;

    let world = app.world();
    let values = world.resource::<ScriptValues>().clone();
    let id =
        world
            .resource::<ScriptResources>()
            .read::<CollectionId>(world, "Inventory", "Counts")?;
    let mut counts = values.map::<String, i32>(id)?;
    println!("Rust awards 10 bonus coins");
    *counts.entry("coin".to_owned()).or_default() += 10;
    values.replace_map(id, counts)?;

    collect(&mut app)?;
    assert_eq!(
        values.map::<String, i32>(id)?,
        HashMap::from([("coin".to_owned(), 12), ("gem".to_owned(), 2)])
    );
    Ok(())
}
