//! A table is a grid while editing a single cell. When the selection crosses
//! delimiters, expose the original source instead of hiding editable bytes.
use super::*;
use bedtime_ui::theme;
use egui::{Rect, vec2};

pub(super) struct Grid {
    pub rect: Rect,
    pub current: (Rect, active::LineMap),
    pub hit: usize,
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    context: &UiContext<'_>,
    page: &Page,
    part: &Part,
    surface: &TextSurface<'_>,
) -> Option<Grid> {
    let start = part.range.start;
    let cells = commands::grid(&page.source[part.range.clone()])?;
    let columns = cells.first()?.len();
    let width = ui.available_width() / columns.max(1) as f32;
    let range = surface.selection().range();
    let selected =
        |cell: &Range<usize>| start + cell.start <= range.start && range.end <= start + cell.end;
    if width < 48. || !cells.iter().flatten().any(selected) {
        return None;
    }
    let origin = ui.cursor().min;
    let palette = &context.theme.palette;
    let border = theme::color(theme::mix(palette.panel_background, palette.text, 0.18));
    let point = ui.input(|i| i.pointer.interact_pos());
    let mut current = None;
    let mut hit = start;
    let mut distance = f32::INFINITY;
    let mut y = origin.y;
    for row in &cells {
        let mut height = 0f32;
        for (col, cell) in row.iter().enumerate() {
            let pos = egui::pos2(origin.x + col as f32 * width, y);
            let rect = Rect::from_min_size(pos + vec2(5., 4.), vec2(width - 10., f32::INFINITY));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            let cell_part = Part {
                range: start + cell.start..start + cell.end,
                block: None,
                height: None,
            };
            let (bounds, map) = active::draw(&mut child, context, page, &cell_part, surface);
            height = height.max(bounds.height() + 8.);
            if let Some(p) = point
                && bounds.distance_sq_to_pos(p) < distance
            {
                distance = bounds.distance_sq_to_pos(p);
                hit = map.byte(map.galley.cursor_from_pos(p - bounds.min));
            }
            if selected(cell) {
                ui.painter().rect_stroke(
                    bounds.expand(3.),
                    2.,
                    egui::Stroke::new(1., theme::color(palette.accent)),
                    egui::StrokeKind::Inside,
                );
                current = Some((bounds, map));
            }
        }
        ui.painter().hline(
            origin.x..=origin.x + width * columns as f32,
            y,
            egui::Stroke::new(1., border),
        );
        y += height;
    }
    let rect = Rect::from_min_size(origin, vec2(width * columns as f32, y - origin.y));
    ui.painter()
        .hline(rect.x_range(), y, egui::Stroke::new(1., border));
    for col in 0..=columns {
        ui.painter().vline(
            origin.x + col as f32 * width,
            rect.y_range(),
            egui::Stroke::new(1., border),
        );
    }
    ui.advance_cursor_after_rect(rect);
    Some(Grid {
        rect,
        current: current?,
        hit,
    })
}
