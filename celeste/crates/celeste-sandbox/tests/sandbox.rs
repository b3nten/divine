#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{fs, io, os::unix::fs::symlink, time::Duration};

use celeste_sandbox::Sandbox;
use tempfile::{TempDir, tempdir};

const LIMIT: Duration = Duration::from_secs(5);

fn fixture() -> (TempDir, Sandbox) {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("work (\"test\")");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(tmp.path().join("secret"), "not visible").unwrap();
    symlink(tmp.path(), root.join("outside")).unwrap();
    let sandbox = Sandbox::new(root).unwrap();
    (tmp, sandbox)
}

#[tokio::test]
async fn confines_paths_environment_and_input() {
    let (tmp, sandbox) = fixture();
    let out = sandbox
        .run(
            r#"
        set -e
        [[ $PATH == /usr/bin:/bin || $PATH == /usr/bin:/bin:* ]]
        [[ $HOME != "$TMPDIR" && -d "$HOME" && -d "$TMPDIR" && -n "$CARGO_HOME" && -z ${USER+x} ]]
        if read -r line; then exit 4; fi
        echo ok > created
        echo private > "$TMPDIR/owned"
        echo home > "$HOME/owned"
        if cat ../outside/secret 2>/dev/null; then exit 5; fi
        if (echo bad > ../outside/write) 2>/dev/null; then exit 6; fi
        printf '%s' "$TMPDIR"
    "#,
            "sub",
            LIMIT,
            4096,
        )
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    assert_eq!(
        fs::read_to_string(tmp.path().join("work (\"test\")/sub/created")).unwrap(),
        "ok\n"
    );
    assert!(!tmp.path().join("write").exists());
    #[cfg(target_os = "macos")]
    assert!(!std::path::Path::new(&out.text).exists());
}

#[tokio::test]
async fn read_only_workspace_stays_unchanged_while_scratch_is_writable() {
    let (tmp, sandbox) = fixture();
    let root = tmp.path().join("work (\"test\")");
    fs::write(root.join("sub/existing"), "original").unwrap();
    let sandbox = sandbox.read_only();
    let out = sandbox
        .run(
            r#"
        set -e
        cat existing
        mkdir -p "$TMPDIR/sub"
        echo scratch > "$TMPDIR/owned"
        echo home > "$HOME/home"
        if (echo bad > existing) 2>/dev/null; then exit 10; fi
        if (echo bad > created) 2>/dev/null; then exit 11; fi
        if (echo bad > ../created) 2>/dev/null; then exit 12; fi
        if (mkdir newdir) 2>/dev/null; then exit 13; fi
        if (rm existing) 2>/dev/null; then exit 14; fi
        if (mv existing moved) 2>/dev/null; then exit 15; fi
        if (ln existing link) 2>/dev/null; then exit 16; fi
        if (chmod 000 existing) 2>/dev/null; then exit 17; fi
        if (ln existing "$TMPDIR/hardlink") 2>/dev/null; then exit 18; fi
        printf 'scratch'
        "#,
            "sub",
            LIMIT,
            4096,
        )
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    assert_eq!(out.text, "originalscratch");
    assert_eq!(
        fs::read_to_string(root.join("sub/existing")).unwrap(),
        "original"
    );
    for path in [
        root.join("created"),
        root.join("sub/created"),
        root.join("sub/newdir"),
        root.join("sub/moved"),
        root.join("sub/link"),
    ] {
        assert!(!path.exists(), "{} should not exist", path.display());
    }
}

#[tokio::test]
async fn configured_read_paths_are_visible_on_path_and_stay_read_only() {
    let (tmp, _) = fixture();
    let sandbox = Sandbox::new(tmp.path().join("work (\"test\")")).unwrap();
    let extra = tmp.path().join("tool chain");
    fs::create_dir_all(extra.join("bin")).unwrap();
    fs::create_dir_all(extra.join("share")).unwrap();
    fs::write(extra.join("share/data"), "tool data").unwrap();
    let script = extra.join("bin/greet");
    fs::write(&script, "#!/bin/sh\nprintf 'hello from tool'\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let extra = extra.canonicalize().unwrap();
    let sandbox = sandbox
        .with_read_paths(std::slice::from_ref(&extra))
        .unwrap();

    let out = sandbox
        .run(
            &format!("greet && cat '{}/share/data'", extra.display()),
            ".",
            LIMIT,
            4096,
        )
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    assert_eq!(out.text, "hello from tooltool data");

    let out = sandbox
        .run(
            &format!("echo bad > '{}/share/write'", extra.display()),
            ".",
            LIMIT,
            1024,
        )
        .await
        .unwrap();
    assert_ne!(out.exit_code, Some(0));
    assert!(!extra.join("share/write").exists());

    let sandbox = fixture().1;
    assert!(sandbox.with_read_paths(&["relative".into()]).is_err());
    assert!(
        fixture()
            .1
            .with_read_paths(&[extra.join("missing")])
            .is_err()
    );
    for broad in ["/", "/tmp", "/etc"] {
        assert!(
            fixture().1.with_read_paths(&[broad.into()]).is_err(),
            "{broad} should be rejected"
        );
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        assert!(
            fixture().1.with_read_paths(&[home.into()]).is_err(),
            "$HOME should be rejected"
        );
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test]
async fn default_rust_toolchain_is_visible_when_installed() {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let cargo = std::path::PathBuf::from(home).join(".cargo/bin/cargo");
    if !cargo.exists() {
        return;
    }
    let (_tmp, sandbox) = fixture();
    let out = sandbox
        .run(
            "cargo --version && rustc --version",
            ".",
            Duration::from_secs(30),
            4096,
        )
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    assert!(out.text.starts_with("cargo "), "{}", out.text);
    assert!(out.text.contains("rustc "), "{}", out.text);
}

#[tokio::test]
async fn rejects_invalid_workdirs_and_replacement() {
    let (tmp, sandbox) = fixture();
    let root = tmp.path().join("work (\"test\")");
    for dir in ["sub/..", "outside", root.to_str().unwrap(), "missing"] {
        assert!(sandbox.run("true", dir, LIMIT, 30).await.is_err());
    }
    fs::rename(&root, tmp.path().join("old")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(sandbox.run("touch bad", ".", LIMIT, 30).await.is_err());
    assert!(!root.join("bad").exists());
}

#[tokio::test]
async fn blocks_loopback() {
    let (_tmp, sandbox) = fixture();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cmd = format!(
        "echo bad >/dev/tcp/127.0.0.1/{}",
        listener.local_addr().unwrap().port()
    );
    let out = sandbox.run(&cmd, ".", LIMIT, 1024).await.unwrap();
    assert_ne!(out.exit_code, Some(0));
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn limits_combined_output_while_draining() {
    let (_tmp, sandbox) = fixture();
    let out = sandbox
        .run(
            "printf ab; printf cd >&2; printf '%1000000s' x; exit 7",
            ".",
            LIMIT,
            4,
        )
        .await
        .unwrap();
    assert_eq!(out.text, "abcd");
    assert_eq!(out.exit_code, Some(7));
    assert!(out.truncated);
    let out = sandbox.run("printf '\\377'", ".", LIMIT, 1).await.unwrap();
    assert!(out.text.len() <= 1 && out.truncated);
}

#[tokio::test]
async fn rejects_excessive_direct_limits_without_launching() {
    let (tmp, sandbox) = fixture();
    for (timeout, bytes) in [(Duration::MAX, 10), (LIMIT, usize::MAX)] {
        let error = sandbox
            .run("touch bad", ".", timeout, bytes)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
    assert!(!tmp.path().join("work (\"test\")/bad").exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn denies_shared_temp_and_session_changes() {
    let (_tmp, sandbox) = fixture();
    let outside = tempfile::tempdir_in("/private/tmp").unwrap();
    let command = format!(
        "if (touch '{}/escape') 2>/dev/null; then exit 6; fi; /usr/bin/perl -MPOSIX -e 'exit(POSIX::setsid() == -1 ? 0 : 7)'",
        outside.path().display()
    );
    let out = sandbox.run(&command, ".", LIMIT, 1024).await.unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    assert!(!outside.path().join("escape").exists());
}

#[tokio::test]
async fn timeout_survives_continuous_output() {
    let (_tmp, sandbox) = fixture();
    let error = sandbox
        .run(
            "while :; do echo spam; done",
            ".",
            Duration::from_millis(250),
            8,
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

#[tokio::test]
async fn dropping_future_and_normal_exit_stop_background_children() {
    let (tmp, sandbox) = fixture();
    let root = tmp.path().join("work (\"test\")");
    {
        let run = sandbox.run(
            "(sleep .5; touch leaked) & touch ready; wait",
            ".",
            LIMIT,
            128,
        );
        tokio::pin!(run);
        loop {
            tokio::select! {
                result = &mut run => panic!("unexpected exit: {result:?}"),
                _ = tokio::time::sleep(Duration::from_millis(10)) => if root.join("ready").exists() { break; }
            }
        }
    }
    let out = sandbox
        .run("(sleep .5; touch orphan) &", ".", LIMIT, 128)
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0));
    tokio::time::sleep(Duration::from_millis(650)).await;
    assert!(!root.join("orphan").exists());
    assert!(!root.join("leaked").exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_cargo_home_is_stable_and_read_only_and_supports_signals_and_dev_fd() {
    let (_tmp, sandbox) = fixture();
    let first = sandbox
        .run(
            r#"
        set -e
        out=$(cat <(printf 'from-fd'))
        [[ $out == from-fd ]]
        sleep 10 &
        pid=$!
        kill "$pid"
        wait "$pid" 2>/dev/null || true
        printf '%s' "$CARGO_HOME"
        "#,
            ".",
            LIMIT,
            1024,
        )
        .await
        .unwrap();
    assert_eq!(first.exit_code, Some(0), "{}", first.text);

    let second = sandbox
        .run(
            r#"
        set -e
        if [[ -e "$CARGO_HOME/registry" || -e "$CARGO_HOME/git" ]]; then
            if (echo bad > "$CARGO_HOME/poison") 2>/dev/null; then exit 9; fi
            if ls "$CARGO_HOME" >/dev/null 2>&1; then exit 10; fi
            if cat "$CARGO_HOME/credentials.toml" >/dev/null 2>&1; then exit 11; fi
            if cat "$CARGO_HOME/config.toml" >/dev/null 2>&1; then exit 12; fi
        fi
        printf '%s' "$CARGO_HOME"
        "#,
            ".",
            LIMIT,
            1024,
        )
        .await
        .unwrap();
    assert_eq!(second.exit_code, Some(0), "{}", second.text);
    if std::path::Path::new(&first.text).join("registry").exists()
        || std::path::Path::new(&first.text).join("git").exists()
    {
        assert_eq!(first.text, second.text);
        let (_other_tmp, other_sandbox) = fixture();
        let third = other_sandbox
            .run("printf '%s' \"$CARGO_HOME\"", ".", LIMIT, 1024)
            .await
            .unwrap();
        assert_eq!(third.exit_code, Some(0), "{}", third.text);
        assert_eq!(first.text, third.text);
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_developer_dir_matches_host_and_cc_works() {
    let host_xcode = std::process::Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .output();
    let Ok(host_xcode) = host_xcode else {
        return;
    };
    if !host_xcode.status.success() {
        return;
    }
    let host_developer_dir = std::env::var_os("DEVELOPER_DIR").filter(|v| !v.is_empty());
    let (_tmp, sandbox) = fixture();
    let out = sandbox
        .run(
            r#"
        set -e
        /usr/bin/xcode-select -p >/dev/null
        /usr/bin/cc --version >/dev/null
        if [[ -n ${DEVELOPER_DIR+x} ]]; then
            printf 'set:%s' "$DEVELOPER_DIR"
        else
            printf 'unset'
        fi
        "#,
            ".",
            Duration::from_secs(30),
            4096,
        )
        .await
        .unwrap();
    assert_eq!(out.exit_code, Some(0), "{}", out.text);
    match host_developer_dir {
        Some(expected) => {
            let expected = std::path::PathBuf::from(expected)
                .canonicalize()
                .unwrap_or_else(|_| std::path::PathBuf::from(std::env::var_os("DEVELOPER_DIR").unwrap()));
            assert_eq!(out.text, format!("set:{}", expected.display()));
        }
        None => assert_eq!(out.text, "unset"),
    }
}

#[cfg(target_os = "macos")]
fn find_cached_zero_dep_crate(cargo_home: &std::path::Path) -> Option<(String, String)> {
    let src = cargo_home.join("registry/src");
    let candidates = ["cfg-if", "itoa", "ryu", "once_cell", "unicode-ident"];
    for index in fs::read_dir(src).ok()?.flatten() {
        let Ok(entries) = fs::read_dir(index.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            for crate_name in candidates {
                let prefix = format!("{crate_name}-");
                if let Some(version) = name.strip_prefix(&prefix)
                    && entry.path().join("Cargo.toml").is_file()
                {
                    return Some((crate_name.to_string(), version.to_string()));
                }
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_cargo_build_cache_is_reused_between_sandbox_and_host() {
    let host_cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".cargo"))
        });
    let Some(cargo_home) = host_cargo_home else {
        return;
    };
    let cargo_bin = cargo_home.join("bin/cargo");
    if !cargo_bin.is_file() {
        return;
    }
    let Some((dep_name, dep_version)) = find_cached_zero_dep_crate(&cargo_home) else {
        return;
    };

    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap().join("proj");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        format!(
            "[package]\nname = \"cache-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{dep_name} = \"={dep_version}\"\n"
        ),
    )
    .unwrap();
    fs::write(
        root.join("build.rs"),
        r#"fn main() {
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let status = std::process::Command::new("/usr/bin/cc")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run cc");
    assert!(status.success());
}
"#,
    )
    .unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn ok() -> bool { true }\n").unwrap();

    // 1. Build inside the sandbox, then verify host cargo reuses the build with zero recompilation.
    let sandbox = Sandbox::new(&root).unwrap();
    let sb_build = sandbox
        .run("cargo check --offline", ".", Duration::from_secs(60), 64_000)
        .await
        .unwrap();
    assert_eq!(sb_build.exit_code, Some(0), "{}", sb_build.text);

    let host_check = std::process::Command::new(&cargo_bin)
        .args(["check", "--offline"])
        .current_dir(&root)
        .output()
        .unwrap();
    let host_stderr = String::from_utf8_lossy(&host_check.stderr);
    assert!(host_check.status.success(), "{host_stderr}");
    assert!(
        !host_stderr.contains("Compiling ") && !host_stderr.contains("Checking "),
        "host rebuilt after sandbox build:\n{host_stderr}"
    );

    // 2. Clean, build on the host, then verify a fresh Sandbox reuses the host build cleanly.
    fs::remove_dir_all(root.join("target")).unwrap();
    let host_build = std::process::Command::new(&cargo_bin)
        .args(["check", "--offline"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        host_build.status.success(),
        "{}",
        String::from_utf8_lossy(&host_build.stderr)
    );

    let fresh_sandbox = Sandbox::new(&root).unwrap();
    let sb_check = fresh_sandbox
        .run("cargo check --offline", ".", Duration::from_secs(60), 64_000)
        .await
        .unwrap();
    assert_eq!(sb_check.exit_code, Some(0), "{}", sb_check.text);
    assert!(
        !sb_check.text.contains("Compiling ") && !sb_check.text.contains("Checking "),
        "sandbox rebuilt after host build:\n{}",
        sb_check.text
    );
}
