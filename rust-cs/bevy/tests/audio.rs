#![cfg(feature = "audio")]

use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::{AssetApp, AssetPlugin, AssetServer, Assets};
use bevy_audio::{
    AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, Decodable, PlaybackMode,
    PlaybackSettings,
};
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptReport};
use std::fs;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
        .init_asset::<AudioSource>();
    app
}

#[test]
fn loop_settings_and_live_controls_reach_a_device_free_sink() {
    let mut app = app();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let sounds = builder
        .register_audio(app.world().resource::<AssetServer>())
        .unwrap();
    let sound = AudioSource {
        bytes: include_bytes!("../examples/sound/assets/click.wav")
            .as_slice()
            .into(),
    };
    let decoder = sound.decoder();
    let source = app
        .world_mut()
        .resource_mut::<Assets<AudioSource>>()
        .add(sound);
    sounds.insert("loop", source.clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), r#"using RustCS; using RustCS.Ecs;
static class Game {
    static int turn;
    [System(Schedule.Startup)] static void Start() {
        Commands.Spawn(Audio.Player(Host.Sound("loop"), volume: 0.25f, loop: true, speed: 2, paused: true));
    }
    [System(Schedule.Update)] static void Control(Query<Write<AudioSink>, Read<AudioPlayer>> q) {
        foreach (var b in q.Batches()) {
            if (b.Read<AudioPlayer>()[0].Source != Host.Sound("loop"))
                throw new System.Exception("incorrect player");
            ref var sink = ref b.Write<AudioSink>()[0];
            if (++turn == 1) {
                sink.Volume = 0.5f;
                sink.Speed = 1.25f;
                sink.Paused = true;
                sink.Muted = true;
            } else if (turn == 2) {
                sink.Paused = sink.Muted = false;
            } else sink.Stop = true;
        }
    }
}"#).unwrap();
    // SAFETY: the fixture never retains borrowed views.
    app.add_plugins(unsafe { builder.load(dir.path()) }.unwrap());
    let world = app.world_mut();
    let (id, player, settings) = world
        .query::<(bevy_ecs::entity::Entity, &AudioPlayer, &PlaybackSettings)>()
        .single(world)
        .unwrap();
    assert_eq!(player.0, source);
    assert!(matches!(settings.mode, PlaybackMode::Loop));
    assert!(settings.paused);
    assert_eq!(settings.volume.to_linear(), 0.25);
    assert_eq!(settings.speed, 2.);
    let (player, mut output) = rodio::Player::new();
    player.append(decoder);
    world.entity_mut(id).insert(AudioSink::new(player));
    for frame in 1..=3 {
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(report.errors.is_empty(), "{report:?}");
        let sink = app.world().get::<AudioSink>(id).unwrap();
        assert_eq!(sink.is_paused(), frame == 1);
        assert_eq!(sink.is_muted(), frame == 1);
        assert_eq!(sink.speed(), 1.25);
        assert_eq!(sink.volume().to_linear(), 0.5);
    }
    // Rodio processes stop on the next pull from the source queue.
    for _ in 0..256 {
        let _ = output.next();
    }
    assert!(app.world().get::<AudioSink>(id).unwrap().empty());
}

#[test]
fn audio_helper_rejects_an_empty_or_unregistered_sound() {
    let app = app();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder
        .register_audio(app.world().resource::<AssetServer>())
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Start() => Audio.Play(Host.Sound("missing"));
}"#,
    )
    .unwrap();
    // SAFETY: the fixture uses no borrowed data.
    let err = unsafe { builder.load(dir.path()) }.err().unwrap();
    assert!(err.to_string().contains("Unknown sound handle"), "{err}");
}
