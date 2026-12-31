//! What bEd's C# scenes share: the image the chosen scene draws into, on a
//! render layer no other camera sees, and the theme and frame pacing it
//! follows. The cat uses the same render layers.
use super::FRAME_RATE;
use bedtime::ui::{MotionPolicy, Theme, layouts::LayoutSurface};
use bedtime::workbench::LayoutCamera;
use bevy::prelude::*;
use std::time::Duration;

/// What the chosen scene's camera draws into: the window's backdrop.
#[derive(Resource)]
pub struct SceneImage(pub Handle<Image>);

/// A scene that stopped takes its image back, unless another scene's is
/// already there in its place.
pub fn retire(world: &mut World, image: &Handle<Image>) {
    if world
        .get_resource::<SceneImage>()
        .is_some_and(|shown| shown.0 == *image)
    {
        world.remove_resource::<SceneImage>();
    }
}

pub use bedtime::ui::free_layer;

/// Ask for the window's next frame, for a scene that moves.
pub fn request_frame(world: &mut World) {
    let frame = Duration::from_secs_f32(1.0 / FRAME_RATE);
    let mut contexts = world.query_filtered::<&mut bevy_egui::EguiContext, With<LayoutCamera>>();
    for mut context in contexts.iter_mut(world) {
        context.get_mut().request_repaint_after(frame);
    }
}

/// The first layout surface's theme, and whether animations are on.
pub fn surface_style(world: &mut World) -> Option<(Theme, bool)> {
    world
        .query_filtered::<(&Theme, Option<&MotionPolicy>), With<LayoutSurface>>()
        .iter(world)
        .next()
        .map(|(theme, motion)| (theme.clone(), motion.is_none_or(|motion| motion.enabled)))
}
