use bevy::prelude::*;

#[derive(Resource, Clone, Copy)]
pub(crate) struct Appearance {
    pub measure: f32,
    pub scale: f32,
    pub toolbar: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            measure: 52.,
            scale: 1.,
            toolbar: true,
        }
    }
}

#[cfg(feature = "persistence")]
bedtime_workbench::settings! {
    "Markdown" {
        pub LiveWidth: f32 {
            default: 52.0,
            key: "markdown.live_width",
            label: "Live column width",
            ui: slider(28.0..=100.0).suffix(" em"),
            apply: |world, value| world.resource_mut::<Appearance>().measure = if value.is_finite() {value.clamp(28.,100.)} else {52.},
        }
        pub LiveScale: f32 {
            default: 100.0,
            key: "markdown.live_scale",
            label: "Live text size",
            ui: slider(75.0..=200.0).suffix("%"),
            apply: |world, value| world.resource_mut::<Appearance>().scale = if value.is_finite() {value.clamp(75.,200.)/100.} else {1.},
        }
        pub FormattingToolbar: bool {
            default: true,
            key: "markdown.toolbar",
            label: "Show formatting toolbar",
            description: "Turn off to write with just the mode switcher. Formatting remains available from the context menu and shortcuts.",
            apply: |world, value| world.resource_mut::<Appearance>().toolbar = *value,
        }
    }
}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Appearance>();
    #[cfg(feature = "persistence")]
    {
        use bedtime_workbench::settings::SettingsAppExt;
        app.register_setting::<LiveWidth>()
            .register_setting::<LiveScale>()
            .register_setting::<FormattingToolbar>();
    }
}
