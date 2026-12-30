use rust_cs::Plugin;
use std::fs;
use tempfile::tempdir;

#[test]
fn independent_instances_and_transactional_reload() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("hello world 🦀.cs");
    fs::write(
        &script,
        r#"
        using RustCS;
        Host.Log("👋");
        int n = 0;
        Host.OnUpdate(dt => Host.Log((n += (int)(dt * 10)).ToString()));
    "#,
    )
    .unwrap();
    let mut a = Plugin::load(&script).unwrap();
    let mut b = Plugin::load(&script).unwrap();
    assert_eq!(a.logs(), ["👋"]);
    a.update(0.5).unwrap();
    assert_eq!(a.logs(), ["5"]);

    fs::write(&script, "using RustCS;\nHost.Log(;").unwrap();
    let error = a.reload().unwrap_err().to_string();
    assert!(
        error.contains("hello world 🦀.cs(2,") && error.contains("error CS"),
        "{error}"
    );
    fs::write(&script, "throw new System.Exception(\"bad startup\");").unwrap();
    assert!(a.reload().unwrap_err().to_string().contains("bad startup"));
    a.update(0.5).unwrap();
    assert_eq!(a.logs(), ["10"]);

    fs::write(
        &script,
        "RustCS.Host.OnUpdate(_ => RustCS.Host.Log(\"new\"));",
    )
    .unwrap();
    a.reload().unwrap();
    a.update(0.25).unwrap();
    assert_eq!(a.logs(), ["new"]);
    b.update(0.5).unwrap();
    assert_eq!(b.logs(), ["5"]);
}

#[test]
fn directory_is_one_program() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    assert!(
        Plugin::load(root)
            .unwrap_err()
            .to_string()
            .contains("no .cs")
    );
    for ignored in ["bin", "obj", ".git"] {
        fs::create_dir(root.join(ignored)).unwrap();
        fs::write(root.join(ignored).join("bad.cs"), "not C#").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root, root.join("cycle")).unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(
        root.join("nested/Data.cs"),
        "class Data { public const string Text = \"Hi\"; }",
    )
    .unwrap();
    fs::write(root.join("Program.cs"), "RustCS.Host.Log(Data.Text);").unwrap();
    assert_eq!(Plugin::load(root).unwrap().logs(), ["Hi"]);
}

#[test]
fn callback_exception_does_not_escape_ffi() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Throw.cs");
    fs::write(
        &script,
        r#"
        using RustCS;
        Host.OnUpdate(dt => {
            if (dt < 0) throw new System.Exception("bad time");
            Host.Log("ok");
        });
    "#,
    )
    .unwrap();
    let mut plugin = Plugin::load(&script).unwrap();
    let err = plugin.update(-1.).unwrap_err().to_string();
    assert!(
        err.contains("bad time") && err.contains("Throw.cs"),
        "{err}"
    );
    plugin.update(1.).unwrap();
    assert_eq!(plugin.logs(), ["ok"]);
}

#[test]
fn reject_async_startup() {
    let dir = tempdir().unwrap();
    for text in [
        "await System.Threading.Tasks.Task.Yield();",
        "class Entry { static async System.Threading.Tasks.Task Main() { await System.Threading.Tasks.Task.Yield(); } }",
    ] {
        fs::write(dir.path().join("Main.cs"), text).unwrap();
        let err = Plugin::load(dir.path()).unwrap_err().to_string();
        assert!(err.contains("async"), "{err}");
    }
}
