//! Play a short interface click, or verify loading and decoding without a device.
use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::{AssetApp, AssetPlugin, AssetServer, Assets};
use bevy_audio::{
    AudioLoader, AudioPlayer, AudioPlugin, AudioSource, Decodable, PlaybackMode, PlaybackSettings,
};
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{DynamicPlugin, ScriptReport};
use std::time::{Duration, Instant};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/sound");

fn main() -> Result<(), Error> {
    let generate = std::env::args().any(|arg| arg == "--generate");
    let headless = std::env::args().any(|arg| arg == "--headless");
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: format!("{SCRIPTS}/assets"),
            ..Default::default()
        },
    ));
    if headless || generate {
        app.init_asset::<AudioSource>()
            .init_asset_loader::<AudioLoader>();
    } else {
        app.add_plugins(AudioPlugin::default());
    }
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_audio(app.world().resource::<AssetServer>())?;
    if generate {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: the sample uses no borrowed columns.
    app.add_plugins(unsafe { builder.load(SCRIPTS)? });
    app.finish();
    app.cleanup();
    let start = Instant::now();
    let mut started = false;
    while start.elapsed() < Duration::from_secs(5) {
        app.update();
        let world = app.world_mut();
        let report = world.resource::<ScriptReport>();
        if !report.errors.is_empty() {
            return Err(Error::new(report.errors.join("\n")));
        }
        if let Some((player, settings)) = world
            .query::<(&AudioPlayer, &PlaybackSettings)>()
            .iter(world)
            .next()
        {
            started = true;
            if headless {
                assert!(matches!(settings.mode, PlaybackMode::Despawn));
                assert_eq!(settings.volume.to_linear(), 0.6);
                let source = world
                    .resource::<Assets<AudioSource>>()
                    .get(&player.0)
                    .unwrap();
                assert!(source.decoder().any(|sample| sample.abs() > 0.01));
                println!("C# requested a one-shot and Bevy decoded click.wav");
                return Ok(());
            }
        } else if started {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(Error::new(
        "click playback timed out, check asset and output device",
    ))
}
