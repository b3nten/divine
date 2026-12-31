use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_transform::components::Transform;
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::{DynamicBuilder, DynamicPlugin, ScriptComponents, ScriptReport};
use std::fs;

#[derive(Component)]
struct Body {
    velocity: f32,
    label: String,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Motion {
    pub speed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Size {
    pub width: f32,
}

fn speed(body: &Body) -> Motion {
    Motion {
        speed: body.velocity,
    }
}
fn edit(body: &mut Body, m: Motion) {
    body.velocity = m.speed;
}

fn load(builder: DynamicBuilder, source: &str) -> Result<DynamicPlugin, rust_cs::Error> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: the test scripts never retain borrowed views.
    unsafe { builder.load(dir.path()) }
}

#[test]
fn multiple_adapters_work_across_tables_and_preserve_private_state() {
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder
        .register_component_adapter::<Body, Motion>(speed, edit)
        .unwrap();
    builder
        .register_component_adapter::<Transform, Size>(
            |t| Size { width: t.scale.x },
            |t, size| t.scale.x = size.width,
        )
        .unwrap();
    let game = load(
        builder,
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)]
    static void Tick(Query<Write<Motion>, Optional<Write<Size>>> q) {
        foreach (var batch in q.Batches()) {
            var m = batch.Write<Motion>();
            var s = batch.Write<Size>();
            for (int i = 0; i < m.Length; i++) {
                m[i].Speed += 2;
                if (!s.IsEmpty) s[i].Width += m[i].Speed;
            }
        }
    }
}"#,
    )
    .unwrap();
    let mut app = App::new();
    app.add_plugins(game);
    let ids: Vec<_> = (0..4)
        .map(|i| {
            let mut entity = app.world_mut().spawn(Body {
                velocity: i as f32,
                label: format!("body {i}"),
            });
            if i != 0 {
                entity.insert(Transform::from_xyz(10., 20., 30.));
            }
            entity.id()
        })
        .collect();
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(
        report.errors.is_empty() && report.batches == 2,
        "{report:?}"
    );
    let components = world.resource::<ScriptComponents>();
    for (i, id) in ids.into_iter().enumerate() {
        let body = world.get::<Body>(id).unwrap();
        assert_eq!(body.velocity, i as f32 + 2.);
        assert_eq!(body.label, format!("body {i}"));
        assert_eq!(
            components.read_f32(world, id, "Motion", "Speed").unwrap(),
            body.velocity
        );
        if i != 0 {
            let transform = world.get::<Transform>(id).unwrap();
            assert_eq!(transform.translation.x, 10.);
            assert_eq!(transform.scale.x, body.velocity + 1.);
        }
    }
}

#[test]
fn reject_aliases_writable_queries_and_structural_edits_without_constructor() {
    let builder = || {
        let mut b = DynamicPlugin::builder(CSharp::new());
        b.register_readonly_component_adapter::<Body, Motion>(speed)
            .unwrap();
        b
    };
    assert!(
        builder()
            .register_readonly_component_adapter::<Body, Size>(|_| Size { width: 0. })
            .is_err()
    );
    let bad = load(
        builder(),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Run(Query<Write<Motion>> q) {}
}"#,
    )
    .err()
    .unwrap();
    assert!(bad.to_string().contains("read-only"), "{bad}");
    let bad = load(
        builder(),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Run() => Commands.Spawn(new Motion());
}"#,
    )
    .err()
    .unwrap();
    assert!(bad.to_string().contains("constructor"), "{bad}");
    let game = load(
        builder(),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Run(Query<Read<Motion>> q) {
        foreach (var batch in q.Batches()) {
            Host.Log(batch.Read<Motion>()[0].Speed.ToString());
            Commands.Spawn(new Motion());
            Commands.Remove<Motion>(batch.Entity(0));
        }
    }
}"#,
    )
    .unwrap();
    let mut app = App::new();
    app.add_plugins(game);
    let id = app
        .world_mut()
        .spawn(Body {
            velocity: 4.,
            label: String::new(),
        })
        .id();
    let before = app.world().entities().len();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.logs, ["4"]);
    assert_eq!(report.errors.len(), 2);
    assert!(app.world().get::<Body>(id).is_some());
    assert_eq!(before, app.world().entities().len());
}

#[repr(C)]
#[derive(Resource, Clone, Copy, CSharpPod)]
struct Settings {
    pub step: f32,
}

#[derive(Resource)]
struct Meter {
    label: String,
    value: f32,
    writes: usize,
}

fn resources() -> DynamicBuilder {
    let mut b = DynamicPlugin::builder(CSharp::new());
    b.register_resource::<Settings>().unwrap();
    b.register_resource_adapter::<Meter, Motion>(
        |m| Motion { speed: m.value },
        |m, view| {
            m.value = view.speed;
            m.writes += 1;
        },
    )
    .unwrap();
    b
}

#[test]
fn native_resources_mix_with_script_values_and_commit_once_per_system() {
    use rust_cs_bevy::ScriptResources;
    let b = resources();
    let dir = tempfile::tempdir().unwrap();
    b.generate_project(dir.path()).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(
        editor.contains("public partial struct Settings")
            && editor.contains("public partial struct Motion")
    );
    let game = load(b, r#"using RustCS; using RustCS.Ecs;
[Component] struct A { public float X; }
[Component] struct B { public float X; }
[Resource] struct Score { public float Total; }
static class Game {
    [System(Schedule.Startup)] static void Start() {
        Commands.InsertResource(new Score());
        Commands.Spawn(new A());
        Commands.Spawn(new A(), new B());
    }
    [System(Schedule.Update)]
    static void Update(Res<Settings> settings, Query<Read<A>> q, ResMut<Motion> m, ResMut<Score> score) {
        m.Value.Speed += settings.Value.Step;
        score.Value.Total += m.Value.Speed;
    }
    [System(Schedule.PostUpdate)]
    static void Check(Res<Motion> m, ResMut<Settings> settings) {
        settings.Value.Step = m.Value.Speed;
    }
}"#).unwrap();
    let mut app = App::new();
    app.insert_resource(Settings { step: 2. }).add_plugins(game);
    app.update();
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("missing resource Motion"));
    app.insert_resource(Meter {
        label: "keep".into(),
        value: 10.,
        writes: 0,
    });
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(
        report.errors.is_empty() && report.batches == 2,
        "{report:?}"
    );
    let registry = world.resource::<ScriptResources>().clone();
    assert_eq!(registry.id("Motion"), world.component_id::<Meter>());
    assert_eq!(registry.id("Settings"), world.component_id::<Settings>());
    assert_eq!(world.resource::<Settings>().step, 14.);
    assert_eq!(registry.read::<f32>(world, "Motion", "Speed").unwrap(), 14.);
    assert_eq!(registry.read::<f32>(world, "Score", "Total").unwrap(), 26.);
    assert_eq!(world.resource::<Meter>().writes, 1);
    registry
        .write(app.world_mut(), "Motion", "Speed", 99f32)
        .unwrap();
    let meter = app.world().resource::<Meter>();
    assert_eq!(
        (meter.value, meter.writes, meter.label.as_str()),
        (99., 2, "keep")
    );
}

#[test]
fn native_resource_permissions_and_aliases_are_checked_before_dispatch() {
    let mut b = resources();
    assert!(
        b.register_component_adapter::<Settings, Size>(
            |s| Size { width: s.step },
            |s, w| s.step = w.width
        )
        .is_err()
    );
    let bad = load(
        b,
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Setup() => Commands.InsertResource(new Settings());
}"#,
    )
    .err()
    .unwrap();
    assert!(bad.to_string().contains("Settings"), "{bad}");
    let readonly = || {
        let mut b = DynamicPlugin::builder(CSharp::new());
        b.register_readonly_resource_adapter::<Settings, Size>(|s| Size { width: s.step })
            .unwrap();
        b
    };
    let source = r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Run(Res<Size> s) => Host.Log(s.Value.Width.ToString());
}"#;
    let bad = load(readonly(), &source.replace("Res<", "ResMut<"))
        .err()
        .unwrap();
    assert!(bad.to_string().contains("read-only"), "{bad}");
    let mut app = App::new();
    app.insert_resource(Settings { step: 8. })
        .add_plugins(load(readonly(), source).unwrap());
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["8"]);
    let registry = app
        .world()
        .resource::<rust_cs_bevy::ScriptResources>()
        .clone();
    assert!(
        registry
            .write(app.world_mut(), "Size", "Width", 9f32)
            .is_err()
    );
    assert_eq!(app.world().resource::<Settings>().step, 8.);
}

#[test]
fn projected_resource_changes_survive_managed_exceptions() {
    let game = load(
        resources(),
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Update(ResMut<Motion> m) {
        m.Value.Speed = 8;
        throw new System.Exception("stop");
    }
}"#,
    )
    .unwrap();
    let mut app = App::new();
    app.insert_resource(Meter {
        label: "keep".into(),
        value: 0.,
        writes: 0,
    })
    .add_plugins(game);
    app.update();
    let meter = app.world().resource::<Meter>();
    assert_eq!((meter.value, meter.writes), (8., 1));
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("stop"));
}

#[derive(Component)]
struct External(bevy_math::Vec3, bool);

rust_cs_bevy::bridge_component! {
    External as PhysicsBody {
        horizontal: f32 = 0.x,
        sleeping: u32 {
            get: |body| u32::from(body.1),
            set: |body, flag| body.1 = flag != 0,
        }
    }
}

rust_cs_bevy::bridge_resource! {
    Settings as ClockSettings {
        step: f32,
        doubled: f32 { get: |s| 2. * s.step }
    }
}

rust_cs_bevy::bridge_resource! {
    Settings as ReadonlyClock {
        speed: f32 { get: |s| s.step }
    }
}

rust_cs_bevy::bridge_component! {
    pub Body as ReadonlyMotion {
        velocity: f32 { get: |body| body.velocity }
    }
}

#[test]
fn generated_mappings_support_tuple_fields_methods_and_partial_write_back() {
    let mut builder = DynamicPlugin::builder(CSharp::new());
    PhysicsBody::register(&mut builder).unwrap();
    ClockSettings::register(&mut builder).unwrap();
    let source = r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)]
    static void Run(Query<Write<PhysicsBody>> q, ResMut<ClockSettings> settings) {
        foreach (var batch in q.Batches()) {
            var bodies = batch.Write<PhysicsBody>();
            bodies[0].Horizontal += settings.Value.Doubled;
            bodies[0].Sleeping = 1;
            settings.Value.Step += 1;
        }
    }
}"#;
    let mut app = App::new();
    app.insert_resource(Settings { step: 2. })
        .add_plugins(load(builder, source).unwrap());
    let id = app
        .world_mut()
        .spawn(External(bevy_math::Vec3::ONE, false))
        .id();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let body = app.world().get::<External>(id).unwrap();
    assert_eq!(body.0.to_array(), [5., 1., 1.]);
    assert!(body.1);
    assert_eq!(app.world().resource::<Settings>().step, 3.);
}

#[test]
fn getter_only_macros_reject_write_access() {
    for (signature, expected) in [
        ("ResMut<ReadonlyClock> s", "read-only resource"),
        ("Query<Write<ReadonlyMotion>> q", "read-only component"),
    ] {
        let mut builder = DynamicPlugin::builder(CSharp::new());
        ReadonlyMotion::register(&mut builder).unwrap();
        ReadonlyClock::register(&mut builder).unwrap();
        let source = format!(
            "using RustCS; using RustCS.Ecs; static class Game {{ [System(Schedule.Update)] static void Run({signature}) {{}} }}"
        );
        let err = load(builder, &source).err().unwrap();
        assert!(err.to_string().contains(expected), "{err}");
    }
}
