//! Ordinary, composable drawing functions. State belongs to egui IDs or ECS data.
use crate::*;
use bevy::prelude::*;
use std::sync::{LazyLock, Mutex};

/// An empty icon cache for headless contexts, which have no camera or UI
/// runtime of their own to own one.
static HEADLESS_ICONS: LazyLock<Mutex<icon_cache::IconCache>> =
    LazyLock::new(|| Mutex::new(icon_cache::IconCache::default()));

pub trait UiComponent {
    type Props<'a>;
    fn draw(ui: &mut egui::Ui, world: &mut World, context: &UiContext<'_>, props: Self::Props<'_>);
}

/// A stored root renderer. Children can use arbitrary props and normal Rust calls.
pub type UiDraw = fn(&mut egui::Ui, &mut World, &UiContext<'_>);

/// Services and identity independent of the parent's mutable egui allocation.
/// View and surface entity IDs belong to the application drawing World.
#[derive(Clone, Copy)]
pub struct UiContext<'a> {
    pub view: Entity,
    pub surface: Entity,
    pub theme: &'a Theme,
    pub metrics: &'a Metrics,
    pub motion: MotionPolicy,
    pub(crate) icons: &'a Mutex<icon_cache::IconCache>,
}
impl<'a> UiContext<'a> {
    /// A context for drawing a component headlessly (tests, tools): no view or
    /// surface entities, with an empty headless icon cache. Set `view`/`surface`
    /// when the drawing needs them.
    pub fn headless(theme: &'a Theme, metrics: &'a Metrics, motion: MotionPolicy) -> Self {
        Self {
            view: Entity::PLACEHOLDER,
            surface: Entity::PLACEHOLDER,
            theme,
            metrics,
            motion,
            icons: &HEADLESS_ICONS,
        }
    }
    pub fn for_view(&self, view: Entity) -> Self {
        Self { view, ..*self }
    }
    /// Optional access to existing icon, clipping and motion helpers.
    /// Ordinary egui layout remains available through the separate Ui argument.
    pub fn frame<'b>(&'b self, ui: &'b mut egui::Ui) -> UiFrame<'b> {
        UiFrame {
            view: self.view,
            surface: self.surface,
            ui,
            theme: self.theme,
            metrics: self.metrics,
            motion: self.motion,
            icons: self.icons,
        }
    }
}
