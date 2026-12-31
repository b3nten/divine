use bevy::prelude::*;

fn main() -> AppExit {
    if let Some(exit) = bed::handle_shell_command() {
        return exit;
    }
    // Packaging needs the runtime built for this exact executable.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--print-csharp-bundle"))
    {
        println!("{}", bedtime::scripting::runtime::bundle_dir().display());
        return AppExit::Success;
    }
    App::new()
        .add_plugins((
            bed::default_plugins(),
            bed::BedPlugins,
            bed::runtime::LowLatencyPlugin,
        ))
        .run()
}
