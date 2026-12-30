//! C# creates and animates native Bevy sprites without a Rust presentation system.
use bevy::{
    image::{CompressedImageFormats, ImageLoader},
    prelude::*,
};
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{CSharpUpdate, DynamicPlugin, ScriptReport, sync_script_delta};
use std::time::{Duration, Instant};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/sprites");

fn main() -> Result<(), Error> {
    let mut app = App::new();
    let generate = std::env::args().any(|arg| arg == "--generate");
    let headless = std::env::args().any(|arg| arg == "--headless");
    let assets = AssetPlugin {
        file_path: format!("{SCRIPTS}/assets"),
        ..default()
    };
    if headless || generate {
        app.add_plugins((
            MinimalPlugins,
            assets,
            ImagePlugin::default(),
            TransformPlugin,
        ))
        .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE));
    } else {
        app.add_plugins(DefaultPlugins.set(assets))
            .insert_resource(ClearColor(Color::srgb_u8(10, 13, 33)))
            .add_systems(PreUpdate, sync_script_delta.before(CSharpUpdate));
    }
    let server = app.world().resource::<AssetServer>().clone();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let images = builder.register_graphics(&server)?;
    if generate {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: the example uses borrowed spans only within the calling system.
    let game = unsafe { builder.load(SCRIPTS)? };
    app.add_plugins(game);
    if headless {
        let image = images.resolve(images.lookup("stars.png").unwrap()).unwrap();
        let start = Instant::now();
        loop {
            app.update();
            let report = app.world().resource::<ScriptReport>();
            assert!(report.errors.is_empty(), "{report:?}");
            if report.logs.iter().any(|line| line == "stars ready") {
                assert!(server.is_loaded_with_dependencies(image.id()));
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "image failed to load"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let world = app.world_mut();
        let (id, before) = world
            .query_filtered::<(Entity, &Transform), With<Sprite>>()
            .iter(world)
            .next()
            .map(|(id, t)| (id, t.translation))
            .unwrap();
        let first_frame = world.get::<Sprite>(id).unwrap().rect.unwrap();
        for _ in 0..8 {
            app.update();
            let report = app.world().resource::<ScriptReport>();
            assert!(report.errors.is_empty(), "{report:?}");
        }
        let world = app.world_mut();
        assert_ne!(world.get::<Sprite>(id).unwrap().rect.unwrap(), first_frame);
        assert_eq!(
            world
                .resource::<Assets<Image>>()
                .get(&image)
                .unwrap()
                .size(),
            UVec2::new(256, 128)
        );
        assert_ne!(world.get::<Transform>(id).unwrap().translation, before);
        assert_eq!(world.query::<&Camera2d>().iter(world).count(), 1);
        let mut query = world.query::<(&Transform, &Sprite)>();
        assert_eq!(query.iter(world).count(), 12);
        for (transform, sprite) in query.iter(world) {
            assert!(transform.translation.length() >= 69.);
            assert_eq!(sprite.image, image);
            let rect = sprite.rect.unwrap();
            assert_eq!(rect.size(), Vec2::splat(64.));
            assert!(rect.min.cmpge(Vec2::ZERO).all());
            assert!(rect.max.cmple(Vec2::new(256., 128.)).all());
        }
        println!("Loaded stars.png, 1 camera and 12 animated Bevy sprites");
    } else {
        app.run();
    }
    Ok(())
}
