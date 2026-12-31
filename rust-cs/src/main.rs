use rust_cs::{CSharp, Error, Plugin};
use std::{
    env,
    ffi::OsStr,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [flag] if flag == "--bundle-dir" => {
            println!("{}", rust_cs::bundle_dir().display());
            Ok(())
        }
        [flag, path] if flag == "--generate" => CSharp::new().generate_project(path),
        [flag, path] if flag == "--watch" => run(path, true),
        [path] if path != "--generate" && path != "--watch" => run(path, false),
        _ => {
            eprintln!(
                "usage: rust-cs [--watch] <file.cs | directory>\n       rust-cs --bundle-dir | --generate <file.cs | directory>"
            );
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

fn print_logs(plugin: &Plugin) {
    for line in plugin.logs() {
        println!("{line}");
    }
}

fn run(path: &OsStr, watch: bool) -> Result<(), Error> {
    let mut plugin = Plugin::load(path)?;
    print_logs(&plugin);
    if !watch {
        plugin.update(1. / 60.)?;
        print_logs(&plugin);
        return Ok(());
    }

    eprintln!("Watching {} (Ctrl+C to stop)", path.to_string_lossy());
    let frame = Duration::from_secs_f64(1. / 60.);
    let mut previous = Instant::now();
    let mut paused = false;
    loop {
        let start = Instant::now();
        match plugin.poll_reload() {
            Ok(true) => {
                let source = if plugin.cache_hit() {
                    "cached"
                } else {
                    "compiled"
                };
                eprintln!("Reloaded ({source})");
                print_logs(&plugin);
                paused = false;
            }
            Err(error) => eprintln!("Reload failed; keeping previous instance: {error}"),
            Ok(false) => {}
        }
        if !paused {
            match plugin.update(start.duration_since(previous).as_secs_f32()) {
                Ok(()) => print_logs(&plugin),
                Err(error) => {
                    eprintln!("Updates paused until the next successful reload: {error}");
                    paused = true;
                }
            }
        }
        previous = start;
        thread::sleep(frame.saturating_sub(start.elapsed()));
    }
}
