//! Layout of the block under the caret. Every displayed character boundary
//! points back into the original file, even when a delimiter is hidden.
use super::*;
use bedtime_ui::{
    fonts,
    theme::{self, SyntaxPalette},
};
use egui::text::{CCursor, CCursorRange, LayoutJob};
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::sync::Arc;

pub(super) struct LineMap {
    pub revision: u64,
    pub range: Range<usize>,
    pub galley: Arc<egui::Galley>,
    positions: Vec<usize>,
}

impl LineMap {
    pub fn cursor(&self, byte: usize) -> CCursor {
        CCursor::new(
            self.positions
                .partition_point(|&p| p < byte)
                .min(self.positions.len() - 1),
        )
    }
    pub fn byte(&self, cursor: CCursor) -> usize {
        self.positions[usize::from(cursor.index).min(self.positions.len() - 1)]
    }
    pub fn vertical(&self, head: usize, down: bool, x: &mut Option<f32>) -> Option<usize> {
        let old = self.cursor(head);
        let (new, preferred) = if down {
            self.galley.cursor_down_one_row(&old, *x)
        } else {
            self.galley.cursor_up_one_row(&old, *x)
        };
        if self.galley.pos_from_cursor(old).top() == self.galley.pos_from_cursor(new).top() {
            return None;
        }
        *x = preferred;
        Some(self.byte(new))
    }
}

#[derive(Default)]
struct Projection {
    job: LayoutJob,
    positions: Vec<usize>,
}

impl Projection {
    fn push(&mut self, text: &str, start: usize, format: egui::TextFormat) {
        self.positions
            .extend(text.char_indices().map(|(offset, _)| start + offset));
        self.job.append(text, 0., format);
    }
}

// Keep the original text (including escapes and entities). Only suppress
// paired delimiters the parser actually recognized, never unmatched input.
fn prose(
    ui: &egui::Ui,
    context: &UiContext<'_>,
    text: &str,
    start: usize,
    selection: Range<usize>,
    level: Option<u8>,
) -> Projection {
    let palette = &context.theme.palette;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let font = level.map_or(body.clone(), |level| {
        egui::FontId::monospace(body.size * [1.75, 1.45, 1.25, 1.1, 1., 0.95][level as usize - 1])
    });
    let mut out = Projection::default();
    let mut spans = Vec::new();
    let mut ends = vec![0, text.len()];
    for (event, range) in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        let width = match event {
            Event::Start(Tag::Emphasis) => 1,
            Event::Start(Tag::Strong) => 2,
            Event::Start(Tag::Strikethrough) => {
                if text[range.clone()].starts_with("~~") {
                    2
                } else {
                    1
                }
            }
            Event::Code(_) => text[range.clone()]
                .bytes()
                .take_while(|&b| b == b'`')
                .count(),
            Event::Start(Tag::Link { .. }) => 0,
            _ => continue,
        };
        if range.len() < 2 * width
            || !text.is_char_boundary(range.start + width)
            || !text.is_char_boundary(range.end - width)
        {
            continue;
        }
        let inner = range.start + width..range.end - width;
        let reveal = selection.end >= start + range.start && selection.start <= start + range.end;
        ends.extend([range.start, inner.start, inner.end, range.end]);
        spans.push((range, inner, event, reveal));
    }
    ends.sort_unstable();
    ends.dedup();
    let mut active = Vec::new();
    let mut spans = spans.iter().peekable();
    for pair in ends.windows(2) {
        let at = pair[0];
        let mut format = egui::TextFormat {
            color: theme::color(palette.text),
            ..Default::default()
        };
        let (mut bold, mut italic, mut code, mut hidden) = (level.is_some(), false, false, false);
        while let Some(span) = spans.next_if(|span| span.0.start <= at) {
            active.push(span);
        }
        active.retain(|span| span.0.end > at);
        for (_, inner, event, reveal) in &active {
            if !inner.contains(&at) {
                hidden |= !reveal;
                format.color = theme::color(palette.muted);
            } else {
                match event {
                    Event::Start(Tag::Strong) => bold = true,
                    Event::Start(Tag::Emphasis) => italic = true,
                    Event::Start(Tag::Strikethrough) => {
                        format.strikethrough = egui::Stroke::new(1., format.color)
                    }
                    Event::Start(Tag::Link { .. }) => format.color = theme::color(palette.accent),
                    Event::Code(_) => {
                        code = true;
                        format.background =
                            theme::color(theme::mix(palette.panel_background, palette.text, 0.07));
                    }
                    _ => {}
                }
            }
        }
        if !hidden {
            let base = if code {
                egui::FontId::monospace(font.size)
            } else {
                font.clone()
            };
            format.font_id = fonts::styled(ui.ctx(), base, bold, italic);
            out.push(&text[at..pair[1]], start + at, format);
        }
    }
    out
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    context: &UiContext<'_>,
    page: &Page,
    part: &Part,
    surface: &TextSurface<'_>,
) -> (egui::Rect, LineMap) {
    let range = part.range.clone();
    let text = &page.source[range.clone()];
    let block = part.block.map(|index| &page.view.markdown().blocks[index]);
    let heading = match block {
        Some(Block::Heading { level, .. }) => Some(*level),
        _ => None,
    };
    let body = egui::TextStyle::Body.resolve(ui.style());
    if matches!(heading, Some(1 | 2)) {
        ui.add_space(body.size * 0.4);
    }
    let selection = surface.selection();
    let mut out = if matches!(
        block,
        Some(
            Block::Paragraph(_) | Block::Heading { .. } | Block::Quote { .. } | Block::List { .. }
        )
    ) {
        prose(ui, context, text, range.start, selection.range(), heading)
    } else {
        let mut out = Projection::default();
        let palette = SyntaxPalette::from_theme(context.theme);
        let mut at = range.start;
        let mut append = |start, end, color| {
            out.push(
                &page.source[start..end],
                start,
                egui::TextFormat {
                    font_id: egui::FontId::monospace(body.size),
                    color,
                    ..Default::default()
                },
            );
        };
        let i = page.colours.partition_point(|(r, _)| r.end <= range.start);
        for (span, role) in page.colours[i..]
            .iter()
            .take_while(|(r, _)| r.start < range.end)
        {
            if span.start > at {
                append(at, span.start, palette.text);
            }
            let end = span.end.min(range.end);
            append(at.max(span.start), end, palette.role(*role));
            at = end;
        }
        if at < range.end {
            append(at, range.end, palette.text);
        }
        out
    };
    out.positions.push(range.end);
    if out.job.text.is_empty() {
        out.job.append(
            "",
            0.,
            egui::TextFormat {
                font_id: body,
                ..Default::default()
            },
        );
    }
    out.job.wrap.max_width = ui.available_width().max(1.);
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(out.job));
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(
            ui.available_width(),
            galley
                .size()
                .y
                .max(ui.text_style_height(&egui::TextStyle::Body)),
        ),
        egui::Sense::hover(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, surface.writable(), text)
    });
    let map = LineMap {
        revision: page.revision,
        range,
        galley,
        positions: out.positions,
    };
    let mut painted = map.galley.clone();
    let selected = CCursorRange::two(map.cursor(selection.anchor()), map.cursor(selection.head()));
    egui::text_selection::visuals::paint_text_selection(
        &mut painted,
        ui.visuals(),
        &selected,
        None,
    );
    ui.painter()
        .galley(rect.min, painted, theme::color(context.theme.palette.text));
    (rect, map)
}
