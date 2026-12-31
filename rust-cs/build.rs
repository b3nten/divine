use sha2::{Digest, Sha512};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const NET: &str = "10.0.16";
const ROSLYN: &str = "5.0.0";
const COMPILER_HASH: &str = "150373e8827e0518c78856540be2a190617df0bb4c6542977eedcc5c333cbcbeda9fe91072e5226aac406ef34d67734d476c95b3c14745f7bc9cdc178e1af424";

// Runtime archives, not SDKs. Source: dotnet/release-metadata/10.0/releases.json.
fn runtime_hash(rid: &str) -> &'static str {
    match rid {
        "osx-arm64" => {
            "33373e33c543962c02936761c1f5f0fa766896b503f878bc4b6bcb153175f1595e2788c40a9c8592bfc338cfc13080189668cc9b97dba396d8370dee1ba727f7"
        }
        "osx-x64" => {
            "d0ee2807121728e01e0520f8e87c6cec3f0b450c86e6ceb41e52b73df2a02cf5f13d9845f7c2df0085ae93346710c4de12c91ddafe079d336f5ce78b9a2fa5cb"
        }
        "linux-x64" => {
            "b4cd850a1a2e35254220372ee825feca202df3f51d869c14e7b98ea348ee125c3bbc4f6fa41270f73041d3a167cac2010f148aa2e3070c7791eeb75ad706265d"
        }
        "linux-arm64" => {
            "b49e0acb2ec8c0c0d47b10d7aaef4d400f3bf621823bf3522e589fa3ffe2afd2728a1b8405ef5bc2df6ff5d04ec77389878bc0c0e351d2fe07bfac6e1b8895c7"
        }
        "win-x64" => {
            "49d59abed15d08c1369a9b8b4441dc472ef95a915d38c0c1090d0b2d6b5fa9e430cf4e6a410629afeab54dac4b3b0d102ebcdc07ae3930f5954dcf8fe0c30858"
        }
        "win-arm64" => {
            "e72917884cf40bc236d201797916dda0d0f40a1f753163affaecd9b022f115f27bf37fa1e2d44a294370ff27c4233c1c8ef669c5ccf1ef781ef5b498cbf04caf"
        }
        _ => panic!("unsupported desktop runtime: {rid}"),
    }
}

fn run(cmd: &mut Command) {
    let output = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(
        output.status.success(),
        "{cmd:?} failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn archive(out: &Path, url: &str, expected: &str) -> PathBuf {
    let name = url.rsplit('/').next().unwrap();
    let path = match env::var_os("RUST_CS_ARCHIVES") {
        Some(dir) => PathBuf::from(dir).join(name),
        None => out.join(name),
    };
    let download = !path.exists();
    let source = if download {
        assert!(
            env::var_os("RUST_CS_ARCHIVES").is_none()
                && env::var("CARGO_NET_OFFLINE").as_deref() != Ok("true"),
            "missing {} (from {url})",
            path.display()
        );
        let tmp = out.join("download.part");
        run(Command::new("curl")
            .args([
                "-q",
                "-fsSL",
                "--proto",
                "=https",
                "--retry",
                "2",
                "--max-time",
                "180",
                url,
                "-o",
            ])
            .arg(&tmp));
        tmp
    } else {
        path.clone()
    };
    let mut hash = Sha512::new();
    io::copy(&mut fs::File::open(&source).unwrap(), &mut hash).unwrap();
    assert_eq!(
        format!("{:x}", hash.finalize()),
        expected,
        "invalid SHA512 for {}",
        source.display()
    );
    if download {
        fs::rename(source, &path).unwrap();
    }
    path
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=managed/Bridge.cs");
    println!("cargo:rerun-if-changed=managed/Values.cs");
    println!("cargo:rerun-if-changed=managed/Collections.cs");
    println!("cargo:rerun-if-changed=managed/Layouts.cs");
    println!("cargo:rerun-if-changed=managed/Ecs.cs");
    println!("cargo:rerun-if-changed=managed/Gameplay.cs");
    println!("cargo:rerun-if-changed=managed/Input.cs");
    println!("cargo:rerun-if-env-changed=RUST_CS_ARCHIVES");
    assert_eq!(
        env::var("HOST"),
        env::var("TARGET"),
        "native desktop builds only"
    );
    let os = match env::consts::OS {
        "macos" => "osx",
        "windows" => "win",
        other => other,
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let rid = format!("{os}-{arch}");
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let runtime = archive(
        &out,
        &format!(
            "https://builds.dotnet.microsoft.com/dotnet/Runtime/{NET}/dotnet-runtime-{NET}-{rid}.{ext}"
        ),
        runtime_hash(&rid),
    );
    let compiler = archive(
        &out,
        &format!(
            "https://api.nuget.org/v3-flatcontainer/microsoft.net.compilers.toolset/{ROSLYN}/microsoft.net.compilers.toolset.{ROSLYN}.nupkg"
        ),
        COMPILER_HASH,
    );

    let bundle = out.join("rust-cs");
    let root = bundle.join("runtime");
    let managed = bundle.join("managed");
    if bundle.exists() {
        fs::remove_dir_all(&bundle)?;
    }
    fs::create_dir_all(&root)?;
    fs::create_dir_all(&managed)?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(runtime)
        .arg("-C")
        .arg(&root));
    if cfg!(windows) {
        run(Command::new("tar")
            .arg("-xf")
            .arg(compiler)
            .arg("-C")
            .arg(&out)
            .arg("tasks/netcore/bincore/*"));
    } else {
        run(Command::new("unzip")
            .arg("-qo")
            .arg(compiler)
            .args(["tasks/netcore/bincore/*", "ThirdPartyNotices.rtf", "-d"])
            .arg(&out));
    }
    if !cfg!(windows) {
        fs::copy(
            out.join("ThirdPartyNotices.rtf"),
            managed.join("ThirdPartyNotices.rtf"),
        )?;
    }
    let tools = out.join("tasks/netcore/bincore");
    let mut refs = String::new();
    for name in [
        "Microsoft.CodeAnalysis.dll",
        "Microsoft.CodeAnalysis.CSharp.dll",
    ] {
        fs::copy(tools.join(name), managed.join(name))?;
        refs.push_str(&format!("-r:{name}\n"));
    }
    // Compile the bridge with the private runtime and Roslyn's command-line driver.
    // No dotnet on PATH, MSBuild, package restore or SDK is involved.
    let framework = format!("../runtime/shared/Microsoft.NETCore.App/{NET}");
    for file in fs::read_dir(managed.join(&framework))? {
        let name = file?.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("System.") && name.ends_with(".dll") && !name.ends_with(".Native.dll"))
            || name == "netstandard.dll"
        {
            refs.push_str(&format!("-r:{framework}/{name}\n"));
        }
    }
    fs::write(out.join("refs.rsp"), refs)?;
    let dotnet = root.join(if cfg!(windows) {
        "dotnet.exe"
    } else {
        "dotnet"
    });
    run(Command::new(dotnet)
        .current_dir(&managed)
        .arg(tools.join("csc.dll"))
        .args([
            "-nologo",
            "-nostdlib",
            "-target:library",
            "-unsafe",
            "-nullable:enable",
            "-out:RustCS.Bridge.dll",
            "@../../refs.rsp",
        ])
        .arg(env::current_dir()?.join("managed/Bridge.cs"))
        .arg("-define:RUST_CS_BRIDGE")
        .arg(env::current_dir()?.join("managed/Values.cs"))
        .arg(env::current_dir()?.join("managed/Collections.cs"))
        .arg(env::current_dir()?.join("managed/Layouts.cs"))
        .arg(env::current_dir()?.join("managed/Ecs.cs"))
        .arg(env::current_dir()?.join("managed/Gameplay.cs"))
        .arg(env::current_dir()?.join("managed/Input.cs")));
    fs::write(
        managed.join("RustCS.Bridge.runtimeconfig.json"),
        format!(
            r#"{{"runtimeOptions":{{"tfm":"net10.0","framework":{{"name":"Microsoft.NETCore.App","version":"{NET}"}}}}}}"#
        ),
    )?;
    println!("cargo:rustc-env=RUST_CS_NET_VERSION={NET}");
    Ok(())
}
