#![cfg(feature = "graphics")]

use bevy::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptReport};
use std::fs;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        ImagePlugin::default(),
    ));
    app
}

#[test]
fn native_images_survive_round_trip_and_projection_preserves_unbound_fields() {
    let mut app = app();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let images = builder
        .register_graphics(app.world().resource::<AssetServer>())
        .unwrap();
    let mut assets = app.world_mut().resource_mut::<Assets<Image>>();
    let first = assets.add(Image::default());
    let second = assets.add(Image::default());
    let foreign = assets.add(Image::default());
    let key = images.insert("first", first.clone()).unwrap();
    let alias = images.insert("alias", first.clone()).unwrap();
    assert_eq!(images.key_for(&first), Some(key));
    images.remove("first").unwrap();
    assert_eq!(images.key_for(&first), Some(alias));
    let second_key = images.insert("second", second.clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Start() {
        Commands.Spawn(new Camera2d());
        Commands.Spawn(new Sprite { Image = Host.LoadImage("alias"),
            Tint = new Color { R = 1, A = 1 }, Width = 10, Height = 12 },
            new Transform { X = 4 });
    }
    [System(Schedule.Update)] static void Hide(Query<Write<Sprite>, Write<Visibility>, Read<GlobalTransform>> q) {
        foreach (var b in q.Batches()) {
            var sprites = b.Write<Sprite>();
            var vis = b.Write<Visibility>();
            for (int i = 0; i < sprites.Length; i++) {
                if (sprites[i].Image == Host.Image("alias")) sprites[i].Image = Host.Image("second");
                sprites[i].Tint.G = 0.5f;
                vis[i].Hidden = true;
            }
        }
    }
    [System(Schedule.Update)] static void Disable(Query<Read<Camera2d>, Write<Camera>> q) {
        foreach (var b in q.Batches()) {
            if (!b.Read<Camera2d>()[0].Present) throw new System.Exception("missing camera");
            b.Write<Camera>()[0].Active = false;
        }
    }
}"#).unwrap();
    // SAFETY: the fixture never escapes a borrowed column.
    let game = unsafe { builder.load(dir.path()) }.unwrap();
    app.add_plugins(game);
    let native = app
        .world_mut()
        .spawn(Sprite {
            image: foreign.clone(),
            flip_x: true,
            ..default()
        })
        .id();
    app.update();
    let world = app.world_mut();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let camera = world
        .query_filtered::<&Camera, With<Camera2d>>()
        .single(world)
        .unwrap();
    assert!(!camera.is_active);
    let sprite = world.get::<Sprite>(native).unwrap();
    assert!(sprite.flip_x);
    assert_eq!(sprite.image, foreign);
    let mut seen = false;
    for (e, sprite, transform, visibility) in world
        .query::<(Entity, &Sprite, &Transform, &Visibility)>()
        .iter(world)
    {
        assert_eq!(*visibility, Visibility::Hidden);
        assert_eq!(sprite.color.to_srgba().green, 0.5);
        if e != native {
            assert_eq!(transform.translation.x, 4.);
            assert_eq!(sprite.image, second);
            assert_eq!(sprite.custom_size, Some(Vec2::new(10., 12.)));
            seen = true;
        }
    }
    assert!(seen);
    images.insert("second", first.clone()).unwrap();
    assert_eq!(images.key_for(&second), None);
    assert_eq!(images.resolve(second_key), Some(first));
}

#[test]
fn world_translation_and_marker_payloads_are_read_only() {
    for name in ["GlobalTransform", "Camera2d"] {
        let app = app();
        let mut builder = DynamicPlugin::builder(CSharp::new());
        builder
            .register_graphics(app.world().resource::<AssetServer>())
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("Game.cs"),
            r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Move(Query<Write<T>> q) {}
}"#
            .replace("Write<T>", &format!("Write<{name}>")),
        )
        .unwrap();
        // SAFETY: no script borrows any data.
        let err = unsafe { builder.load(dir.path()) }.err().unwrap();
        assert!(err.to_string().contains("read-only"), "{err}");
    }
}
