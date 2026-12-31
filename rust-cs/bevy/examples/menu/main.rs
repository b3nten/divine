//! A C# prefab menu backed by Bevy UI nodes, text and a native widget.
use bevy::{
    prelude::*,
    ui_widgets::{Activate, Button},
};
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptReport};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/menu");

fn main() -> Result<(), Error> {
    let mut app = App::new();
    let generate = std::env::args().any(|arg| arg == "--generate");
    let headless = std::env::args().any(|arg| arg == "--headless");
    if generate || headless {
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            ImagePlugin::default(),
        ));
    } else {
        app.add_plugins(DefaultPlugins)
            .insert_resource(ClearColor(Color::srgb_u8(16, 20, 38)));
    }
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_graphics(app.world().resource::<AssetServer>())?;
    builder.register_ui()?;
    if generate {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: the script confines all borrowed views to the calling systems.
    let game = unsafe { builder.load(SCRIPTS)? }.collect_shared_values();
    app.add_plugins(game);
    if headless {
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<Button>>()
            .single(world)
            .unwrap();
        for count in 1..=3 {
            app.world_mut().trigger(Activate { entity });
            app.update();
            let world = app.world_mut();
            let report = world.resource::<ScriptReport>();
            assert!(report.errors.is_empty(), "{report:?}");
            assert!(
                world
                    .query::<&Text>()
                    .iter(world)
                    .any(|t| t.0 == format!("Clicks: {count}"))
            );
        }
        println!("Three native activations updated the C# counter");
    } else {
        app.run();
    }
    Ok(())
}
