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

#[test]
fn script_loads_retry_failures_and_release_only_script_owned_names() {
    use bevy::image::{CompressedImageFormats, ImageLoader};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let png = include_bytes!("../examples/sprites/assets/spark.png");
    fs::write(dir.path().join("ok.png"), png).unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: dir.path().to_str().unwrap().to_owned(),
            ..default()
        },
        ImagePlugin::default(),
    ))
    .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE));
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let server = app.world().resource::<AssetServer>();
    let images = builder.register_graphics(server).unwrap();
    // Ensure a second loader shares control functions and retains typed keys.
    builder
        .register_asset_loader::<Image>(server, "icon")
        .unwrap();
    images.insert("external", Handle::default()).unwrap();
    fs::write(dir.path().join("Game.cs"), r#"using RustCS; using RustCS.Ecs;
static class Game {
    static AssetHandle ok, missing, icon;
    static int step;
    static void Check(bool ok) { if (!ok) throw new System.Exception("asset check failed"); }
    [System(Schedule.Startup)] static void Start() {
        var files = Assets.Preload<Image>("ok.png", "missing.png", "ok.png");
        ok = files[0]; missing = files[1]; icon = Host.LoadIcon("ok.png");
        Check(files.Length == 3 && files[2] == ok && ok != icon && !ok.IsEmpty);
        Check(Assets.Status(default) == AssetStatus.Invalid && !Assets.Reload(default));
        var external = Assets.Load<Image>("external");
        Check(Assets.Status(external) == AssetStatus.External && !Assets.Release(external));
        Check(!Assets.Reload(external) && !Assets.Release(Host.LoadImage("")));
    }
    [System(Schedule.Update)] static void Update() {
        if (step == 0) {
            if (Assets.Status(ok) != AssetStatus.Ready || Assets.Status(missing) != AssetStatus.Failed) return;
            Check(Assets.Error(missing).Contains("missing.png") && Assets.Error(ok) == "");
            Check(Assets.Status(icon) == AssetStatus.Ready && Host.ImageReady(ok));
            Host.Log("failed");
            step++;
        } else if (step == 1) {
            Check(Assets.Reload(missing));
            step++;
        } else if (step == 2 && Assets.Status(missing) == AssetStatus.Ready) {
            Check(Assets.Error(missing) == "" && missing == Host.LoadImage("missing.png"));
            Check(Assets.Release(ok) && !Assets.Release(ok) && !Assets.Reload(ok));
            Check(Assets.Status(ok) == AssetStatus.Invalid && Host.Image("ok.png").IsEmpty);
            Check(Assets.Status(icon) == AssetStatus.Ready && Assets.Release(icon));
            Check(Assets.Load<Image>("ok.png") != ok && !Assets.Release(missing));
            Host.Log("recovered");
            step++;
        }
    }
}"#).unwrap();
    // SAFETY: the systems retain only opaque asset keys.
    let plugin = unsafe { builder.load(dir.path()) }.unwrap();
    app.add_plugins(plugin);
    let ok = images.lookup("ok.png").unwrap();
    let missing = images.lookup("missing.png").unwrap();
    let native = images.resolve(missing).unwrap();
    let start = Instant::now();
    loop {
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(report.errors.is_empty(), "{report:?}");
        if report.logs == ["failed"] {
            fs::write(dir.path().join("missing.png"), png).unwrap();
            // Rust rebinding an existing name takes ownership of the key.
            assert_eq!(
                images.insert("missing.png", native.clone()).unwrap(),
                missing
            );
        }
        if report.logs == ["recovered"] {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{report:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(images.resolve(missing), Some(native));
    assert!(images.resolve(ok).is_none());
    assert_ne!(images.lookup("ok.png").unwrap(), ok);
}

#[test]
fn animation_uses_native_pixel_rects_and_retains_fractional_progress_on_reload() {
    use rust_cs_bevy::ScriptDelta;
    use std::time::Duration;

    let mut app = app();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let images = builder
        .register_graphics(app.world().resource::<AssetServer>())
        .unwrap();
    let image = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::default());
    images.insert("grid", image.clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Game.cs");
    let source = r#"using RustCS; using RustCS.Ecs;
static class Game {
    static void Check(bool ok) { if (!ok) throw new System.Exception("animation check failed"); }
    [System(Schedule.Startup)] static void Start() {
        var sheet = new SpriteSheet(Assets.Load<Image>("grid"), 16, 12, 3, 2);
        Check(sheet.FrameCount == 6);
        try { sheet.Region(-1); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
        try { sheet.Region(6); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
        try { new SpriteAnimation(sheet, 5, 2, 8); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
        try { new SpriteAnimation(sheet, 1, 2, 0); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
        var sprite = sheet.Sprite(0);
        var once = new SpriteAnimation(sheet, 2, 3, 4, loop: false);
        once.Paused = true;
        once.Tick(ref sprite, 2);
        Check(once.Frame == 2 && sprite.Region.X == 32 && sprite.Region.Y == 0);
        once.Paused = false;
        once.Tick(ref sprite, 0.5f);
        Check(!once.Finished && once.Frame == 4 && sprite.Region.X == 16 && sprite.Region.Y == 12);
        once.Tick(ref sprite, 0.25f);
        Check(once.Finished && once.Frame == 4);
        once.Tick(ref sprite, 2);
        Check(once.Finished && once.Frame == 4);
        once.Restart();
        once.Tick(ref sprite, 0);
        Check(!once.Finished && once.Frame == 2 && sprite.Region.Y == 0);
        Commands.Spawn(new SpriteAnimation(sheet, 1, 4, 4).Prefab(32, 24));
    }
    [System(Schedule.Update)] static void Play(Query<Write<SpriteAnimation>, Write<Sprite>> q, Time time) {
        foreach (var batch in q.Batches()) {
            var sprites = batch.Write<Sprite>();
            var clips = batch.Write<SpriteAnimation>();
            for (int i = 0; i < clips.Length; i++) clips[i].Tick(ref sprites[i], time.DeltaSeconds);
        }
        Host.Log("before");
    }
}"#;
    fs::write(&path, source).unwrap();
    // SAFETY: all spans and sprite references stay within the callback.
    let game = unsafe { builder.load(dir.path()) }.unwrap();
    app.insert_resource(ScriptDelta(0.375))
        .add_plugins(game.watch(Duration::ZERO, Duration::ZERO));
    let world = app.world_mut();
    let id = world
        .query_filtered::<Entity, With<Sprite>>()
        .single(world)
        .unwrap();
    let mut sprite = world.get_mut::<Sprite>(id).unwrap();
    sprite.flip_x = true;
    sprite.color = Color::srgba(1., 0.5, 0.25, 1.);
    let check = |app: &App, x, y| {
        let world = app.world();
        let report = world.resource::<ScriptReport>();
        assert!(report.errors.is_empty(), "{report:?}");
        let sprite = world.get::<Sprite>(id).unwrap();
        assert_eq!(sprite.rect, Some(Rect::new(x, y, x + 16., y + 12.)));
        assert!(sprite.flip_x);
        assert_eq!(sprite.color.to_srgba().green, 0.5);
        assert_eq!(sprite.custom_size, Some(Vec2::new(32., 24.)));
        assert_eq!(sprite.image, image);
    };
    check(&app, 16., 0.);
    app.update();
    check(&app, 32., 0.);
    fs::write(&path, source.replace("before", "after")).unwrap();
    app.world_mut().resource_mut::<ScriptDelta>().0 = 0.125;
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.logs == ["after"], "{report:?}");
    check(&app, 0., 12.);
    app.world_mut().resource_mut::<ScriptDelta>().0 = 1.5;
    app.update();
    check(&app, 16., 0.);
}
