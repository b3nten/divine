use rust_cs::Plugin;
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(input) = args.next().filter(|_| args.next().is_none()) else {
        eprintln!("usage: rust-cs <file.cs | directory | --bundle-dir>");
        return ExitCode::from(2);
    };
    if input == "--bundle-dir" {
        println!("{}", rust_cs::bundle_dir().display());
        return ExitCode::SUCCESS;
    }
    // The demo host runs startup and one frame. Real applications drive update.
    let result = Plugin::load(input).and_then(|mut plugin| {
        for line in plugin.logs() {
            println!("{line}");
        }
        plugin.update(1. / 60.)?;
        for line in plugin.logs() {
            println!("{line}");
        }
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
