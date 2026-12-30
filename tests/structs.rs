use rust_cs::{CSharp, CSharpType};
use std::{fs, time::Duration};
use tempfile::tempdir;

#[derive(CSharpType, Clone, Debug, PartialEq)]
struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[derive(CSharpType, Clone, Debug, PartialEq)]
struct Player {
    pub position: Vec2,
    pub display_name: String,
    pub is_alive: bool,
    pub health: i32,
    pub level: u32,
    pub score: i64,
    pub id: u64,
    pub stamina: f64,
}

#[test]
fn nested_values_flow_both_ways_without_aliasing() {
    let mut cs = CSharp::new();
    cs.register_function("move_player", |mut p: Player, delta: Vec2| {
        p.position.x += delta.x;
        p.position.y += delta.y;
        p.display_name.push('!');
        p.is_alive = !p.is_alive;
        p
    })
    .unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Main.cs"),
        r#"
        using RustCS;
        Host.Export("move", (Player p, float dx) => {
            p.Health -= 2;
            p.DisplayName += "🐈";
            var result = Host.MovePlayer(p, new Vec2 { X = dx, Y = 5 });
            Host.Log(p.DisplayName);
            return result;
        });
    "#,
    )
    .unwrap();
    cs.generate_project(dir.path()).unwrap();
    let stubs = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert_eq!(stubs.matches("public struct Vec2").count(), 1);
    assert!(stubs.contains("public string DisplayName;"));
    assert!(!stubs.contains("IRustValue"));
    let mut game = cs.load(dir.path()).unwrap();
    let input = Player {
        position: Vec2 { x: -2., y: 1. },
        display_name: "Mèo\0".into(),
        is_alive: true,
        health: 42,
        level: u32::MAX,
        score: i64::MIN,
        id: u64::MAX,
        stamina: f64::MAX,
    };
    let moved = game.call::<Player>("move", (input.clone(), 3_f32)).unwrap();
    assert_eq!(game.logs(), ["Mèo\0🐈"]);
    assert_eq!(
        moved,
        Player {
            position: Vec2 { x: 1., y: 6. },
            display_name: "Mèo\0🐈!".into(),
            is_alive: false,
            health: 40,
            ..input
        }
    );
    assert_eq!(input.health, 42);
}

#[derive(CSharpType, Debug)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

#[test]
fn equal_layout_is_not_equal_type_and_mismatches_have_no_side_effects() {
    let mut cs = CSharp::new();
    cs.register_type::<Vec2>().unwrap();
    cs.register_type::<Velocity>().unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Main.cs"),
        r#"
        using RustCS;
        int calls = 0;
        Host.Export("echo", (Vec2 v) => { ++calls; return v; });
        Host.Export("calls", () => calls);
    "#,
    )
    .unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    let point = Vec2 { x: 0., y: 0. };
    assert!(game.call::<Velocity>("echo", (point.clone(),)).is_err());
    assert!(
        game.call::<Vec2>("echo", (Velocity { x: 0., y: 0. },))
            .is_err()
    );
    assert_eq!(game.call::<i32>("calls", ()).unwrap(), 0);
    assert_eq!(game.call::<Vec2>("echo", (point.clone(),)).unwrap(), point);
}

#[test]
fn registration_is_atomic_and_idempotent() {
    #[derive(CSharpType)]
    struct Container {
        pub one: Vec2,
        pub two: other::Vec2,
    }
    mod other {
        #[derive(rust_cs::CSharpType, Debug)]
        pub struct Vec2 {
            pub x: i32,
        }
    }
    let mut cs = CSharp::new();
    let before = cs.bindings();
    assert!(
        cs.register_function("broken", |value: Container| value)
            .is_err()
    );
    assert_eq!(before, cs.bindings());
    cs.register_type::<Player>().unwrap();
    let full = cs.bindings();
    cs.register_type::<Vec2>().unwrap();
    cs.register_type::<Player>().unwrap();
    assert!(
        cs.register_type::<other::Vec2>()
            .unwrap_err()
            .to_string()
            .contains("Vec2")
    );
    assert_eq!(full, cs.bindings());
}

#[test]
fn cached_reload_keeps_the_registered_schema_and_uses_the_new_closure() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Game.cs");
    let source = "using RustCS; Host.Export(\"origin\", () => Host.Origin());";
    fs::write(&path, source).unwrap();
    for x in [3., 4.] {
        let mut cs = CSharp::new();
        cs.register_function("origin", move || Vec2 { x, y: 1. })
            .unwrap();
        let mut game = cs.load(&path).unwrap();
        game.set_reload_timing(Duration::ZERO, Duration::ZERO);
        assert_eq!(game.call::<Vec2>("origin", ()).unwrap().x, x);
        fs::write(
            &path,
            "using RustCS; Host.Export(\"origin\", () => new Vec2 { X = -1 });",
        )
        .unwrap();
        assert!(game.poll_reload().unwrap());
        assert_eq!(game.call::<Vec2>("origin", ()).unwrap().x, -1.);
        fs::write(&path, source).unwrap();
        assert!(game.poll_reload().unwrap());
        assert!(game.cache_hit());
        assert_eq!(game.call::<Vec2>("origin", ()).unwrap().x, x);
    }
}
