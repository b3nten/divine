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

#[cfg(feature = "audio")]
#[test]
fn a_native_button_can_spawn_a_bevy_sound_from_a_csharp_message() {
    use bevy_audio::{AudioPlayer, AudioSource, PlaybackMode, PlaybackSettings};
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        ImagePlugin::default(),
    ))
    .init_asset::<AudioSource>();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let server = app.world().resource::<AssetServer>();
    builder.register_graphics(server).unwrap();
    builder.register_ui().unwrap();
    builder.register_hierarchy().unwrap();
    let sounds = builder.register_audio(server).unwrap();
    let source = app
        .world_mut()
        .resource_mut::<Assets<AudioSource>>()
        .add(AudioSource {
            bytes: include_bytes!("../examples/sound/assets/click.wav")
                .as_slice()
                .into(),
        });
    sounds.insert("click", source.clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.Spawn(new Camera2d());
        Commands.Spawn(Ui.Button("Play"));
    }
    [System(Schedule.Update)] static void Click(MessageReader<ButtonClick> clicks) {
        foreach (var click in clicks.Read())
            Commands.SpawnChild(click.Target, Audio.Player(Host.Sound("click"), volume: 0.35f));
    }
}"#,
    )
    .unwrap();
    // SAFETY: all references stay local to the message reader invocation.
    app.add_plugins(
        unsafe { builder.load(dir.path()) }
            .unwrap()
            .collect_shared_values(),
    );
    let world = app.world_mut();
    let button = world
        .query_filtered::<Entity, With<Button>>()
        .single(world)
        .unwrap();
    world.trigger(Activate { entity: button });
    app.update();
    let world = app.world_mut();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let (player, settings, parent) = world
        .query::<(&AudioPlayer, &PlaybackSettings, &ChildOf)>()
        .single(world)
        .unwrap();
    assert_eq!(player.0, source);
    assert_eq!(settings.volume.to_linear(), 0.35);
    assert!(matches!(settings.mode, PlaybackMode::Despawn));
    assert_eq!(parent.parent(), button);
    world.despawn(button);
    assert_eq!(world.query::<&AudioPlayer>().iter(world).count(), 0);
}
