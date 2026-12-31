use bevy_app::{App, PreUpdate};
use bevy_ecs::prelude::*;
use bevy_input::{
    ButtonInput, ButtonState, InputPlugin,
    gamepad::{Gamepad, GamepadAxis, GamepadButton},
    keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput},
    mouse::{MouseButton, MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
    touch::TouchPhase,
};
use bevy_math::Vec2;
use bevy_time::{TimePlugin, TimeUpdateStrategy};
use bevy_window::{PrimaryWindow, Window};
use rust_cs::CSharp;
use rust_cs_bevy::{CSharpUpdate, DynamicPlugin, ScriptReport};
use std::{fs, time::Duration};

fn install(source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.cs"), source).unwrap();
    // SAFETY: these synchronous test scripts never retain borrowed views.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

fn step(app: &mut App) -> &[String] {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    &report.logs
}

#[test]
fn bevy_events_are_visible_in_preupdate_and_reading_does_not_consume_them() {
    let (_dir, mut app) = install(
        r#"using RustCS; using RustCS.Ecs;
    static class Game {
        [System(Schedule.PreUpdate)] static void Read(Input input) {
            Host.Log($"{input.Pressed(KeyCode.Space)} {input.JustPressed(KeyCode.Space)} {input.JustReleased(KeyCode.Space)}");
            Host.Log($"{input.Pressed(MouseButton.Back)} {input.JustPressed(MouseButton.Back)} {input.JustReleased(MouseButton.Back)}");
            Host.Log($"{input.MouseDelta.X} {input.MouseDelta.Y} {input.ScrollDelta.X} {input.ScrollDelta.Y} {input.ScrollUnit}");
            Host.Log(input.CursorPosition is { } p ? $"{p.X} {p.Y}" : "outside");
        }
    }"#,
    );
    app.add_plugins(InputPlugin);
    let mut win = Window::default();
    win.set_cursor_position(Some(Vec2::new(33., 44.)));
    let window = app.world_mut().spawn((win, PrimaryWindow)).id();
    let world = app.world_mut();
    world.write_message(KeyboardInput {
        key_code: KeyCode::Space,
        logical_key: Key::Space,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    });
    for state in [ButtonState::Pressed, ButtonState::Released] {
        world.write_message(MouseButtonInput {
            button: MouseButton::Back,
            state,
            window,
        });
    }
    for delta in [Vec2::new(12., -4.), Vec2::new(-2., 1.)] {
        world.write_message(MouseMotion { delta });
    }
    world.write_message(MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 2.,
        y: -7.,
        phase: TouchPhase::Moved,
        window,
    });
    assert_eq!(
        step(&mut app),
        [
            "True True False",
            "False True True",
            "10 -3 2 -7 Pixel",
            "33 44"
        ]
    );
    assert!(
        app.world()
            .resource::<ButtonInput<KeyCode>>()
            .just_pressed(KeyCode::Space)
    );
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .just_released(MouseButton::Back)
    );
    app.world_mut()
        .get_mut::<Window>(window)
        .unwrap()
        .set_cursor_position(None);
    assert_eq!(
        step(&mut app),
        [
            "True False False",
            "False False False",
            "0 0 0 0 Line",
            "outside"
        ]
    );
    app.world_mut().write_message(KeyboardFocusLost);
    assert_eq!(step(&mut app)[0], "False False True");
    assert_eq!(step(&mut app)[0], "False False False");
}

#[test]
fn gamepads_keep_ids_and_report_analog_and_digital_state() {
    let (_dir, mut app) = install(
        r#"using RustCS; using RustCS.Ecs;
    static class Game {
        [System(Schedule.Update)] static void Check(Input input) {
            foreach (var pad in input.Gamepads) {
                Host.Log($"{pad.Id} {pad.Pressed(GamepadButton.South)} {pad.JustPressed(GamepadButton.South)} {pad.JustReleased(GamepadButton.South)}");
                Host.Log($"{(int)(pad.Value(GamepadButton.LeftTrigger2)*100)} {(int)(pad.LeftStick.X*100)} {(int)(pad.RightStick.Y*100)} {(int)(pad.Axis(GamepadAxis.RightZ)*100)}");
            }
        }
    }"#,
    );
    assert!(step(&mut app).is_empty());
    let mut pad = Gamepad::default();
    pad.digital_mut().press(GamepadButton::South);
    pad.analog_mut().set(GamepadButton::LeftTrigger2, 0.75);
    pad.analog_mut().set(GamepadAxis::LeftStickX, -0.25);
    pad.analog_mut().set(GamepadAxis::RightStickY, 0.5);
    pad.analog_mut().set(GamepadAxis::RightZ, -1.);
    let a = app.world_mut().spawn(pad).id();
    let b = app.world_mut().spawn(Gamepad::default()).id();
    let mut expected = [
        (a.to_bits(), "True True False", "75 -25 50 -100"),
        (b.to_bits(), "False False False", "0 0 0 0"),
    ];
    expected.sort_by_key(|r| r.0);
    let expected: Vec<_> = expected
        .into_iter()
        .flat_map(|(id, flags, axes)| [format!("{id} {flags}"), axes.to_owned()])
        .collect();
    assert_eq!(step(&mut app), expected);
    app.world_mut().despawn(b);
    let mut pad = app.world_mut().get_mut::<Gamepad>(a).unwrap();
    pad.digital_mut().clear();
    pad.digital_mut().release(GamepadButton::South);
    assert_eq!(
        step(&mut app)[0],
        format!("{} False False True", a.to_bits())
    );
    app.world_mut().despawn(a);
    assert!(step(&mut app).is_empty());
}

#[test]
fn input_is_shared_across_phases_tables_and_fixed_steps() {
    let (_dir, mut app) = install(
        r#"using RustCS; using RustCS.Ecs;
    [Component] public struct A { public float X; }
    [Component] public struct B { public int X; }
    [Resource] public struct Count { public int N; }
    static class Game {
        [System(Schedule.Startup)] static void Init() {
            Commands.InsertResource(new Count());
            Commands.Spawn(new A()); Commands.Spawn(new A(), new B());
        }
        static void Check(Input input, string phase) {
            if (input.JustPressed(KeyCode.F35)) Host.Log(phase);
        }
        [System(Schedule.PreUpdate)] static void Pre(Input i) => Check(i,"pre");
        [System(Schedule.FixedUpdate)] static void Tick(Time t, Input i) => Check(i,"fixed");
        [System(Schedule.Update)] static void Move(Query<Write<A>, Read<B>> q, Time t, Input i) => Check(i,"move");
        [System(Schedule.PostUpdate)] static void AfterFrame(Input i, Query<Read<A>> q, ResMut<Count> count) {
            Check(i,"post"); count.Value.N++;
        }
    }"#,
    );
    app.add_plugins(TimePlugin)
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(2))
        .add_systems(
            PreUpdate,
            (|mut keys: ResMut<ButtonInput<KeyCode>>| keys.reset_all()).after(CSharpUpdate),
        );
    assert!(step(&mut app).is_empty());
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::F35);
    assert_eq!(
        step(&mut app),
        ["pre", "fixed", "fixed", "move", "post", "post"]
    );
    assert!(step(&mut app).is_empty());
}

#[test]
fn reload_delivers_live_input_and_rejects_signature_drift() {
    let script = r#"using RustCS; using RustCS.Ecs;
        class Game {
            [System(Schedule.Update)] static void Poll(Input i) {
                if (i.Pressed(KeyCode.KeyA)) Host.Log("old");
            }
        }"#;
    let (dir, mut app) = install(script);
    assert!(step(&mut app).is_empty());
    let path = dir.path().join("Main.cs");
    fs::write(&path, script.replace("old", "new")).unwrap();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyA);
    assert_eq!(step(&mut app), ["new"]);
    assert!(app.world().resource::<ScriptReport>().reloaded);
    for bad in [
        script.replace("Input i", "Input i, Input j"),
        script
            .replace("Input i", "")
            .replace("i.Pressed(KeyCode.KeyA)", "true"),
    ] {
        fs::write(&path, bad).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(!report.reloaded && report.errors.len() == 1, "{report:?}");
        assert_eq!(report.logs, ["new"]);
    }
}

#[test]
fn input_is_opt_in_and_malformed_frames_are_rejected() {
    let (_dir, mut app) =
        install("using RustCS.Ecs; class Game { [System(Schedule.Update)] static void Tick() {} }");
    assert!(step(&mut app).is_empty());
    assert!(!app.world().contains_resource::<ButtonInput<KeyCode>>());
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Main.cs"),
        "using RustCS.Ecs; class Game { [System(Schedule.Update)] static void Tick(Input i) {} }",
    )
    .unwrap();
    let mut host = CSharp::new();
    host.enable_ecs();
    let mut plugin = host.load(dir.path()).unwrap();
    let mut bytes = vec![0; 230];
    bytes[0] = 1;
    plugin.set_ecs_input(&bytes).unwrap();
    assert!(plugin.set_ecs_input(&bytes[..229]).is_err());
    for (index, bad) in [(0, 2), (1, 8), (200, 2), (225, 2), (226, 1), (229, 255)] {
        let mut invalid = bytes.clone();
        invalid[index] = bad;
        assert!(plugin.set_ecs_input(&invalid).is_err(), "offset {index}");
    }
}
