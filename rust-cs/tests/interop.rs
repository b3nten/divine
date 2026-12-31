use rust_cs::{CSharp, Plugin};
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tempfile::tempdir;

fn load(cs: &CSharp, code: &str) -> Plugin {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Test.cs"), code).unwrap();
    cs.load(dir.path()).unwrap()
}

#[test]
fn round_trip_through_generated_methods() {
    let mut cs = CSharp::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let output = seen.clone();
    cs.register_function("save_message", move |s: String| {
        output.lock().unwrap().push(s)
    })
    .unwrap();
    cs.register_function("format_message", |s: String, x: i32, y: u32, flag: bool| {
        format!("{s} {x} {y} {flag}")
    })
    .unwrap();
    cs.register_function("initial", || 30_i32).unwrap();
    let mut game = load(
        &cs,
        r#"
        using RustCS;
        int score = Host.Initial();
        Host.OnUpdate(dt => score += (int)dt);
        Host.Export("save", (string s, int x, uint y, bool flag) => {
            var text = Host.FormatMessage(s, x, y, flag);
            Host.SaveMessage(text);
            Host.Log(text);
            return text;
        });
        Host.Export("score", () => score);
        Host.Export("reset", () => { score = 0; });
    "#,
    );
    game.update(12.).unwrap();
    assert_eq!(game.call::<i32>("score", ()).unwrap(), 42);
    let text = game
        .call::<String>("save", ("🦀\0Δ".to_string(), i32::MIN, u32::MAX, true))
        .unwrap();
    assert_eq!(text, "🦀\0Δ -2147483648 4294967295 true");
    assert_eq!(seen.lock().unwrap().as_slice(), game.logs());
    assert_eq!(game.logs(), [text]);
    game.call::<()>("reset", ()).unwrap();
    assert_eq!(game.call::<i32>("score", ()).unwrap(), 0);
}

#[test]
fn numeric_values_are_not_coerced() {
    let mut cs = CSharp::new();
    cs.register_function("big", |x: i64| x).unwrap();
    cs.register_function("unsigned", |x: u64| x).unwrap();
    cs.register_function("single", |x: f32| x).unwrap();
    cs.register_function("wide", |x: f64| x).unwrap();
    cs.register_function("flip", |x: bool| !x).unwrap();
    let mut game = load(
        &cs,
        r#"
        using RustCS;
        Host.Export("big", (long value) => Host.Big(value));
        Host.Export("unsigned", (ulong value) => Host.Unsigned(value));
        Host.Export("single", (float value) => Host.Single(value));
        Host.Export("wide", (double value) => Host.Wide(value));
        Host.Export("flip", (bool value) => Host.Flip(value));
    "#,
    );
    assert_eq!(game.call::<i64>("big", (i64::MIN,)).unwrap(), i64::MIN);
    assert_eq!(game.call::<u64>("unsigned", (u64::MAX,)).unwrap(), u64::MAX);
    assert_eq!(
        game.call::<f32>("single", (-0_f32,)).unwrap().to_bits(),
        (-0_f32).to_bits()
    );
    assert_eq!(
        game.call::<f64>("wide", (f64::INFINITY,)).unwrap(),
        f64::INFINITY
    );
    assert!(game.call::<bool>("flip", (false,)).unwrap());
}

#[test]
fn mismatched_calls_have_no_side_effects() {
    let counter = Arc::new(AtomicUsize::new(0));
    let captured = counter.clone();
    let mut cs = CSharp::new();
    cs.register_function("inc", move |value: i32| {
        captured.fetch_add(1, Ordering::Relaxed);
        value
    })
    .unwrap();
    let mut game = load(
        &cs,
        r#"
        using RustCS;
        Host.Export("inc", (int x) => Host.Inc(x));
        Host.Export("fail", () => { throw new System.Exception("script error"); });
    "#,
    );
    assert!(game.call::<i32>("missing", ()).is_err());
    assert!(game.call::<i32>("inc", ()).is_err());
    assert!(game.call::<i32>("inc", (1_u32,)).is_err());
    assert!(game.call::<()>("inc", (1,)).is_err());
    assert_eq!(counter.load(Ordering::Relaxed), 0);
    let err = game.call::<()>("fail", ()).unwrap_err().to_string();
    assert!(err.contains("script error"), "{err}");
    assert_eq!(game.call::<i32>("inc", (1,)).unwrap(), 1);
    assert_eq!(counter.load(Ordering::Relaxed), 1);
}

#[test]
fn host_failure_and_recursive_entry_are_recoverable() {
    let mut cs = CSharp::new();
    cs.register_function("oops", || -> i32 { panic!("oops") })
        .unwrap();
    cs.register_function("nested", || {
        Plugin::load("missing.cs").unwrap_err().to_string()
    })
    .unwrap();
    let mut game = load(
        &cs,
        r#"
        using RustCS;
        Host.Export("nested", () => Host.Nested());
        Host.Export("oops", () => Host.Oops());
        Host.Export("ok", () => 17);
    "#,
    );
    let err = game.call::<i32>("oops", ()).unwrap_err().to_string();
    assert!(err.contains("panic"), "{err}");
    assert!(
        game.call::<String>("nested", ())
            .unwrap()
            .contains("re-enter")
    );
    assert_eq!(game.call::<i32>("ok", ()).unwrap(), 17);
}

#[test]
fn reload_preserves_bindings_and_replaces_exports_only_on_success() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Test.cs");
    let mut cs = CSharp::new();
    cs.register_function("base_score", || 42).unwrap();
    cs.generate_project(dir.path()).unwrap();
    let stub = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(stub.contains("int BaseScore()"));
    fs::write(
        &script,
        "RustCS.Host.Export(\"old\", () => RustCS.Host.BaseScore());",
    )
    .unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    cs.register_function("later", || 10).unwrap();
    fs::write(
        &script,
        "RustCS.Host.Export(\"new\", () => RustCS.Host.Later());",
    )
    .unwrap();
    assert!(game.reload().unwrap_err().to_string().contains("Later"));
    assert_eq!(game.call::<i32>("old", ()).unwrap(), 42);
    let mut newer = cs.load(dir.path()).unwrap();
    assert_eq!(newer.call::<i32>("new", ()).unwrap(), 10);
    fs::write(
        &script,
        "RustCS.Host.Export(\"new\", () => RustCS.Host.BaseScore() + 1);",
    )
    .unwrap();
    game.reload().unwrap();
    assert!(game.call::<i32>("old", ()).is_err());
    assert_eq!(game.call::<i32>("new", ()).unwrap(), 43);
}

#[test]
fn invalid_script_registrations_fail_during_startup() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Register.cs");
    for (code, reason) in [
        (
            r#"Host.Export("f", () => 0); Host.Export("f", () => 1);"#,
            "already registered",
        ),
        (r#"Host.Export("f", (decimal x) => x);"#, "unsupported"),
        (
            r#"Host.Export("f", (int a, int b, int c, int d, int e) => 0);"#,
            "at most 4",
        ),
        (
            r#"System.Action<float> f = async dt => await System.Threading.Tasks.Task.Yield();
            f += dt => { }; Host.OnUpdate(f);"#,
            "synchronous",
        ),
        (
            r#"System.Action f = async () => await System.Threading.Tasks.Task.Yield();
            f += () => { }; Host.Export("f", f);"#,
            "synchronous",
        ),
    ] {
        fs::write(&script, format!("using RustCS;\n{code}")).unwrap();
        let error = Plugin::load(&script).unwrap_err().to_string();
        assert!(error.contains(reason), "{code}: {error}");
    }
}

#[test]
fn roslyn_checks_generated_signatures_before_running_startup() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Setup.cs");
    let mut cs = CSharp::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let captured = calls.clone();
    cs.register_function("reset", move |_: i32| {
        captured.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    fs::write(
        &script,
        "using RustCS;\nHost.Reset(2);\nHost.Reset(\"oops\");",
    )
    .unwrap();
    let err = cs.load(&script).unwrap_err().to_string();
    assert!(
        err.contains("Setup.cs(3,") && err.contains("CS1503"),
        "{err}"
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}
