use super::*;
use egui::{Pos2, Rect, vec2};

// The bar floats over the page, not a reserved strip. Allow the last
// line to scroll clear of its button, frame, shadow and bottom inset.
fn toolbar_clearance(context: &UiContext<'_>) -> f32 {
    bedtime_ui::theme::control_height(context.metrics) + 20.
}

#[derive(Default)]
struct Hit {
    byte: usize,
    task: Option<usize>,
    link: Option<String>,
    fold: Option<(String, usize)>,
}

impl LiveState {
    pub(super) fn document(
        &mut self,
        ui: &mut egui::Ui,
        context: &UiContext<'_>,
        surface: &mut TextSurface<'_>,
        page: &mut Page,
        measure_em: f32,
    ) -> Result<Option<String>, EditorError> {
        let rect = ui.available_rect_before_wrap();
        let response = ui.interact(rect, surface.id, egui::Sense::click_and_drag());
        if response.hovered() {
            ui.set_cursor_icon(egui::CursorIcon::Text);
        }
        toolbar::context_menu(&response, self);
        let mut hit = Hit::default();
        let size = egui::TextStyle::Body.resolve(ui.style()).size;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt(surface.id.with("live"))
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: egui::scroll_area::DragScroll::Never,
                ..Default::default()
            })
            .show(ui, |ui| {
                ui.add_space(size * 1.2);
                let width = ui.available_width();
                let measure = (size * measure_em).min(width - size * 3.).max(1.);
                let origin = ui.cursor().min + vec2((width - measure) * 0.5, 0.);
                let column = Rect::from_min_size(origin, vec2(measure, f32::INFINITY));
                ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                    self.column(ui, context, surface, page, &mut hit);
                });
                ui.add_space((size * 3.).max(toolbar_clearance(context)));
            });
        self.pointer(ui, surface, page, &response, hit)
    }

    fn column(
        &mut self,
        ui: &mut egui::Ui,
        context: &UiContext<'_>,
        surface: &TextSurface<'_>,
        page: &mut Page,
        hit: &mut Hit,
    ) {
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let measure = ui.available_width();
        let size = egui::TextStyle::Body.resolve(ui.style()).size;
        ui.spacing_mut().item_spacing = vec2(size * 0.4, size * 0.28);
        if page.measure != (measure, size) {
            page.measure = (measure, size);
            for part in &mut page.parts {
                part.height = None;
            }
        }
        let selection = surface.selection();
        let range = selection.range();
        let head = selection.head();
        let current = page
            .parts
            .partition_point(|p| p.range.start <= head)
            .saturating_sub(1);
        let active = self.editing || surface.preedit().is_some();
        let mut best = f32::INFINITY;
        self.lines = None;
        let mut skip_until = 0;
        for index in 0..page.parts.len() {
            if index < skip_until {
                continue;
            }
            let part = &page.parts[index];
            let kind = part.block.map(|i| &page.view.markdown().blocks[i]);
            let heading = if let Some(Block::Heading { level, anchor, .. }) = kind {
                if self.folded.contains(anchor) {
                    let end = (index+1..page.parts.len()).find(|&i| {
                                    matches!(page.parts[i].block.map(|n| &page.view.markdown().blocks[n]),Some(Block::Heading{level:l,..}) if l <= level)
                                }).unwrap_or(page.parts.len());
                    let next = page
                        .parts
                        .get(end)
                        .map_or(page.source.len() + 1, |p| p.range.start);
                    if range.end > part.range.end && range.start < next {
                        self.folded.remove(anchor);
                    } else {
                        skip_until = end;
                    }
                }
                Some(anchor.clone())
            } else {
                None
            };
            let selected = range.start < part.range.end && range.end > part.range.start;
            let editing = active && (index == current || selected);
            let top = ui.cursor().top();
            if !editing
                && let Some(height) = part.height
                && (top > ui.clip_rect().bottom() || top + height < ui.clip_rect().top())
            {
                ui.add_space(height);
                continue;
            }
            let mut block = None;
            let mut cell_hit = None;
            let mut lines = None;
            let rect = if editing
                && index == current
                && matches!(kind, Some(Block::Table { .. }))
                && let Some(grid) = grid::draw(ui, context, page, part, surface)
            {
                let (bounds, map) = grid.current;
                self.paint_cursor(ui, context, surface, bounds, &map);
                lines = Some(map);
                cell_hit = Some(grid.hit);
                grid.rect
            } else if !editing && let Some(i) = part.block {
                let drawn = page.view.draw_block(ui, context, i).expect("mapped block");
                let rect = drawn.rect;
                if drawn.task_clicked {
                    hit.task = drawn.task_marker;
                }
                if drawn.link.is_some() {
                    hit.link = drawn.link.clone();
                }
                block = Some(drawn);
                rect
            } else if !editing && page.source[part.range.clone()].trim().is_empty() {
                let count = page.source[part.range.clone()].matches('\n').count();
                ui.allocate_exact_size(
                    vec2(measure, size * (0.38 + count as f32)),
                    egui::Sense::hover(),
                )
                .0
            } else {
                let (rect, map) = active::draw(ui, context, page, part, surface);
                if current == index && active {
                    self.paint_cursor(ui, context, surface, rect, &map);
                }
                lines = Some(map);
                rect
            };
            if let Some(anchor) = heading {
                let folded = self.folded.contains(&anchor);
                let at = egui::pos2(rect.left() - size * 0.8, rect.center().y);
                let toggle = ui.interact(
                    Rect::from_center_size(at, vec2(size * 1.4, size * 1.6)),
                    surface.id.with(("fold", index)),
                    egui::Sense::click(),
                );
                let color = if toggle.hovered() || folded {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.painter().text(
                    at,
                    egui::Align2::CENTER_CENTER,
                    if folded { "▶" } else { "▼" },
                    egui::FontId::proportional(size * 0.72),
                    color,
                );
                if toggle.clicked() {
                    hit.fold = Some((anchor, part.range.start));
                }
                toggle.on_hover_text(if folded {
                    "Expand section"
                } else {
                    "Fold section"
                });
            }
            if let Some(point) = pointer {
                let distance = (rect.top() - point.y).max(point.y - rect.bottom()).max(0.);
                if distance < best {
                    best = distance;
                    let byte = if let Some(cell) = cell_hit {
                        cell
                    } else if let Some(block) = block {
                        block.source_offset(point).unwrap_or(part.range.start)
                    } else if let Some(map) = &lines {
                        map.byte(map.galley.cursor_from_pos(point - rect.min))
                    } else {
                        part.range.start
                    };
                    hit.byte = surface
                        .snapshot()
                        .text
                        .clamp_boundary(byte.clamp(part.range.start, part.range.end));
                }
            }
            if current == index {
                self.lines = lines;
            }
            if !editing {
                page.parts[index].height = Some(ui.cursor().top() - top);
            }
        }
    }

    fn pointer(
        &mut self,
        ui: &mut egui::Ui,
        surface: &mut TextSurface<'_>,
        page: &Page,
        response: &egui::Response,
        hit: Hit,
    ) -> Result<Option<String>, EditorError> {
        let inside = ui.rect_contains_pointer(response.rect);
        self.reveal = false;
        let (pressed, down, clicked, twice, thrice, secondary, modifiers, dragging) =
            ui.input(|i| {
                let p = &i.pointer;
                (
                    p.primary_pressed(),
                    p.primary_down(),
                    p.primary_clicked(),
                    p.button_double_clicked(egui::PointerButton::Primary),
                    p.button_triple_clicked(egui::PointerButton::Primary),
                    p.secondary_pressed(),
                    i.modifiers,
                    p.is_decidedly_dragging(),
                )
            });
        if inside && pressed {
            self.drag = Some(if modifiers.shift {
                surface.selection().anchor()
            } else {
                hit.byte
            });
        }
        let anchor = self.drag;
        if !down {
            self.drag = None;
        }
        if let Some((anchor, at)) = hit.fold {
            if !self.folded.remove(&anchor) {
                self.folded.insert(anchor);
                surface.select(at, at)?;
                self.editing = false;
            }
            ui.ctx().request_repaint();
            return Ok(None);
        }
        if inside
            && self.writable
            && let Some(replacement) = images::dropped(ui, page.view.base.as_deref())
        {
            let head = hit.byte + replacement.len();
            surface.replace(
                TextEdit {
                    range: hit.byte..hit.byte,
                    replacement,
                },
                head,
                head,
            )?;
            response.request_focus();
            self.reveal = true;
            ui.ctx().request_repaint();
            return Ok(None);
        }
        if let Some(marker) = hit.task
            && self.writable
        {
            // Replace only the middle byte, preserving list markers, whitespace
            // and selection. The hit came from this exact document revision.
            if let Some(value @ (b'x' | b'X' | b' ')) = page.source.as_bytes().get(marker + 1) {
                let sel = surface.selection();
                let replacement = if *value == b' ' { "x" } else { " " }.to_owned();
                surface.replace(
                    TextEdit {
                        range: marker + 1..marker + 2,
                        replacement,
                    },
                    sel.anchor(),
                    sel.head(),
                )?;
                ui.ctx().request_repaint();
            }
            return Ok(None);
        }
        if inside && clicked && modifiers.command {
            let link = hit
                .link
                .or_else(|| page.target(hit.byte).map(|(_, _, target)| target));
            if link.is_some() {
                return Ok(link);
            }
        }
        let right = inside && secondary && !surface.selection().range().contains(&hit.byte);
        if (inside && clicked) || (dragging && anchor.is_some()) || right {
            let text = &surface.snapshot().text;
            let (a, b) = if thrice || twice {
                let range = if thrice {
                    text.line_range(text.line_of(hit.byte))
                } else {
                    word_at(text, hit.byte)
                };
                (range.start, range.end)
            } else if dragging || modifiers.shift {
                (anchor.unwrap_or(surface.selection().anchor()), hit.byte)
            } else {
                (hit.byte, hit.byte)
            };
            surface.select(a, b)?;
            response.request_focus();
            self.editing = true;
            self.preferred_x = None;
            self.reveal = true;
            ui.ctx().request_repaint();
        }
        Ok(None)
    }

    fn paint_cursor(
        &mut self,
        ui: &egui::Ui,
        context: &UiContext<'_>,
        surface: &TextSurface<'_>,
        rect: Rect,
        map: &active::LineMap,
    ) {
        let head = surface.selection().head();
        let cursor = map
            .galley
            .pos_from_cursor(map.cursor(head))
            .translate(rect.min.to_vec2());
        if self.reveal {
            let mut target = cursor.expand(4.);
            let align = surface.reveal.as_ref().map(|_| egui::Align::Center);
            if align.is_none() {
                target.max.y += toolbar_clearance(context).min(ui.clip_rect().height() * 0.4);
            }
            ui.scroll_to_rect(target, align);
        }
        if !surface.focused(ui) {
            return;
        }
        self.caret.paint(
            ui,
            ui.clip_rect(),
            Pos2::ZERO,
            true,
            head,
            cursor,
            false,
            bedtime_ui::rainbow_ink(ui, context.motion),
            true,
        );
        if let Some(preedit) = surface.preedit() {
            let galley = ui.painter().layout_no_wrap(
                preedit.to_string(),
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
            );
            let rect = Rect::from_min_size(cursor.min, galley.size());
            ui.painter()
                .rect_filled(rect, 0., ui.visuals().extreme_bg_color);
            ui.painter()
                .galley(rect.min, galley, ui.visuals().text_color());
            ui.painter().hline(
                rect.x_range(),
                rect.bottom(),
                egui::Stroke::new(1., ui.visuals().text_color()),
            );
        }
        if surface.writable() {
            let transform = ui
                .ctx()
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or_default();
            ui.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: transform * ui.clip_rect(),
                    cursor_rect: transform * cursor,
                    should_interrupt_composition: false,
                })
            });
        }
    }
}
