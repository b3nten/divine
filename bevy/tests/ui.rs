#![cfg(feature = "ui")]

use bevy::{
    picking::hover::Hovered,
    prelude::*,
    ui_widgets::{Activate, Button},
};
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptReport};
use std::fs;

#[test]
fn button_clicks_identify_the_native_target_and_update_text_once() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.Spawn(Ui.Button("start", 145, 40));
    }
    [System(Schedule.Update)] static void Clicks(MessageReader<ButtonClick> reader,
        Query<Write<Text>, Read<Parent>> q) {
        var clicks = reader.Read();
        foreach (var batch in q.Batches()) {
            foreach (var click in clicks) {
                if (click.Target != batch.Read<Parent>()[0].Entity)
                    throw new System.Exception("wrong button");
                ref var label = ref batch.Write<Text>()[0];
                label.Value = label.Value.Value + "!";
                Host.Log(label.Value.Value);
            }
        }
    }
}"#,
    )
    .unwrap();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_ui().unwrap();
    builder.register_hierarchy().unwrap();
    // SAFETY: the fixture never retains borrowed columns.
    let game = unsafe { builder.load(dir.path()) }
        .unwrap()
        .collect_shared_values();
    let mut app = App::new();
    app.add_plugins(game);
    let world = app.world_mut();
    let button = world
        .query_filtered::<Entity, With<Button>>()
        .single(world)
        .unwrap();
    let label = world.get::<Children>(button).unwrap()[0];
    assert!(world.get::<Hovered>(button).is_some());
    let node = world.get::<Node>(button).unwrap();
    assert_eq!(node.width, Val::Px(145.));
    assert_eq!(node.height, Val::Px(40.));
    assert_eq!(node.align_items, AlignItems::Center);
    assert_eq!(world.get::<Text>(label).unwrap().0, "start");
    world.trigger(Activate { entity: label });
    world.trigger(Activate { entity: button });
    world.trigger(Activate { entity: button });
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, ["start!", "start!!"]);
    app.update();
    assert!(app.world().resource::<ScriptReport>().logs.is_empty());
    assert_eq!(app.world().get::<Text>(label).unwrap().0, "start!!");
}
