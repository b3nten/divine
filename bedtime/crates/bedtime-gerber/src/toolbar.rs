use super::*;
use bedtime_ui::{Floating, UiFrame, icons};
use egui::{Align2, Popup, PopupCloseBehavior};

impl State {
    fn appearance(&mut self, ui: &mut egui::Ui) {
        let old = self.orbiting();
        ui.add(Text::heading("View"));
        ui.add(bedtime_ui::Segmented::with(
            &mut self.mode,
            &[Mode::Artwork, Mode::Physical, Mode::Exploded],
            |m| format!("{m:?}"),
        ));
        match self.mode {
            Mode::Physical => {
                ui.add(Checkbox::new(&mut self.flat, "Flat view for measuring"));
                if !self.flat {
                    ui.add(Text::small(format!(
                        "Assumed thickness · {:.2} mm",
                        self.stack.thickness
                    )));
                    ui.add(
                        bedtime_ui::Slider::new(&mut self.stack.thickness, 0.2..=4.)
                            .step(0.1)
                            .label("Board thickness")
                            .fill_width(),
                    );
                }
                self.surface.controls(ui);
            }
            Mode::Exploded => {
                ui.add(Text::small("Layer spacing"));
                ui.add(
                    bedtime_ui::Slider::new(&mut self.stack.spread, 0.0..=1.5)
                        .label("Layer spacing")
                        .fill_width(),
                );
            }
            Mode::Artwork => {}
        }
        if old != self.orbiting() {
            self.view = Camera::default();
        }
        ui.separator();
        ui.add(
            Text::small(format!(
                "Artwork · {:.2} × {:.2} mm",
                self.mm[0], self.mm[1]
            ))
            .muted(),
        );
        if ui
            .add(Button::new("Reload layers").icon(icons::REFRESH_CW).ghost())
            .clicked()
        {
            self.source = None;
            ui.ctx().request_repaint();
        }
    }
    pub(super) fn toolbar(
        &mut self,
        frame: &mut UiFrame<'_>,
        id: egui::Id,
        rect: egui::Rect,
        status: String,
        notes: Vec<&str>,
        ink: impl Fn(Kind) -> Color32,
    ) {
        let warnings = !notes.is_empty() || !self.warnings.is_empty();
        Floating::new(id.with("tools"), rect, Align2::RIGHT_TOP)
            .shown(warnings)
            .show(frame, |f| {
                if warnings {
                    let alert = f.floating_button(icons::CIRCLE_ALERT, "Preview warnings");
                    Popup::menu(&alert).show(|ui| {
                        ui.set_width(300.);
                        egui::ScrollArea::vertical()
                            .max_height(250.)
                            .show(ui, |ui| {
                                for message in self.warnings.iter().map(String::as_str).chain(notes)
                                {
                                    ui.add(Text::small(message).wrap());
                                }
                            });
                    });
                }
                if f.floating_button(icons::FIT, "Frame All").clicked() {
                    self.view = Camera::default();
                    self.stack.reset();
                }
                if f.floating_toggle(
                    icons::REPEAT,
                    if self.flipped {
                        "Show top"
                    } else {
                        "Show bottom"
                    },
                    self.flipped,
                )
                .clicked()
                {
                    self.flipped = !self.flipped;
                    self.view.pan.x *= -1.;
                }
                if !self.orbiting() {
                    if f.ui
                        .add(Button::new("Measure").ghost().selected(self.ruler.enabled))
                        .clicked()
                    {
                        self.ruler.enabled = !self.ruler.enabled;
                    }
                    if self.ruler.enabled
                        && f.floating_button(icons::CLOSE, "Clear measurement")
                            .clicked()
                    {
                        self.ruler.clear();
                    }
                }
                let layers = f.floating_button(icons::LAYERS, "Layers");
                Popup::menu(&layers)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.layers_menu(ui, ink));
                let appearance = f.floating_button(icons::SLIDERS, "Appearance");
                Popup::menu(&appearance)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| self.appearance(ui));
            });
        if self.layers.is_empty() {
            Floating::new(id.with("error"), rect, Align2::CENTER_CENTER)
                .shown(true)
                .show(frame, |f| {
                    f.ui.set_max_width((rect.width() - 28.).max(1.));
                    f.ui.add(
                        Text::small(
                            self.warnings
                                .first()
                                .map(String::as_str)
                                .unwrap_or("No drawable layers"),
                        )
                        .wrap(),
                    );
                });
        } else {
            Floating::new(id.with("readout"), rect, Align2::LEFT_BOTTOM).show(frame, |f| {
                f.ui.set_max_width((rect.width() - 28.).max(1.));
                f.ui.add(
                    Text::small(format!(
                        "{:?} · {} · {:.0}%    {}",
                        self.mode,
                        if self.flipped { "Bottom" } else { "Top" },
                        self.view.zoom * 100.,
                        status
                    ))
                    .muted()
                    .wrap()
                    .unselectable(),
                );
            });
        }
    }
}
