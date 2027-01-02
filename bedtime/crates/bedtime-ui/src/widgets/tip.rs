use super::Text;

/// What something is, shown beside it when it's pointed at.
///
/// ```ignore
/// ui.add(Button::icon_only(crate::icons::PIN, "Pin")).tip("Keep showing this editor");
/// ```
///
/// On the `Response` of anything: a widget needs no surface or panel in
/// hand to explain itself.
pub trait Tip: Sized {
    /// A line of text.
    fn tip(self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.tip_ui(|ui| {
            // egui remembers the last popup size by widget ID. A short preview
            // must not become the wrapping width for the next one on the same rail.
            let width = ui
                .spacing()
                .tooltip_width
                .min(ui.ctx().content_rect().width());
            let padding = egui::Frame::popup(ui.style()).total_margin().sum().x;
            ui.set_max_width((width - padding).max(0.0));
            ui.add(Text::new(text));
        })
    }
    /// Anything drawn.
    fn tip_ui(self, draw: impl FnOnce(&mut egui::Ui)) -> Self;
}

impl Tip for egui::Response {
    fn tip_ui(self, draw: impl FnOnce(&mut egui::Ui)) -> Self {
        let style = self.ctx.global_style();
        let font = egui::TextStyle::Body.resolve(&style).size;
        let gap = crate::theme::popup_gap(font);
        // Frame::popup uses the theme's menu margin, the same padding as
        // menus and egui's own tooltips.
        let tooltip = egui::Tooltip::for_enabled(&self).gap(gap);
        tooltip.show(draw);
        self
    }
}

/// The same on a borrowed `Response`, for one that's still needed after:
/// `(&response).tip("…")`, or `response.tip("…")` where it's already a
/// reference.
impl Tip for &egui::Response {
    fn tip_ui(self, draw: impl FnOnce(&mut egui::Ui)) -> Self {
        let _ = self.clone().tip_ui(draw);
        self
    }
}
