use rust_cs::{CSharp, Error};
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [flag] if flag == "--bundle-dir" => {
            println!("{}", rust_cs::bundle_dir().display());
            Ok(())
        }
        [flag, dir] if flag == "--generate" => CSharp::new().generate_project(dir),
        [path] if path != "--generate" => run(path),
        _ => {
            eprintln!("usage: rust-cs <file.cs | directory | --bundle-dir | --generate directory>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// The demo host runs startup and one frame. Real applications drive update.
fn run(path: &std::ffi::OsStr) -> Result<(), Error> {
    let mut plugin = CSharp::new().load(path)?;
    for line in plugin.logs() {
        println!("{line}");
    }
    plugin.update(1. / 60.)?;
    for line in plugin.logs() {
        println!("{line}");
    }
    Ok(())
}
