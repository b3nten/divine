//! `MarkdownView`: Markdown drawn as a document (a readable measure, centred,
//! scrolling) or compact (for tooltips and popups, in the caller's scroll
//! area). Links come back from `show` for the caller to follow; headings can
//! be scrolled to by anchor; images beside `base` show with `egui::Image`.
//!
//! Code blocks are coloured from spans the caller gives (`colour`, from its
//! analysis of the whole source), or with the `syntax` feature by
//! `code_language`, which analyses them on a thread of its own.
use super::parse::RunSource;
use super::{Block, Callout, Code, Item, Markdown, Run, SourceMap, parse, parse_mapped};
use crate::ContextMenuExt as _;
use crate::{
    UiContext, egui,
    theme::{self, SyntaxPalette, SyntaxRole, Theme},
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

/// How a `MarkdownView` is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkdownStyle {
    /// A page: its own scroll area, a readable measure centred in it, large
    /// headings with rules under the first two levels.
    #[default]
    Document,
    /// Tight, for a tooltip or popup: no scroll area of its own, smaller
    /// headings, less space.
    Compact,
}

/// Result of drawing one rendered top-level block with
/// [`MarkdownView::draw_block`].
#[derive(Clone)]
pub struct BlockDraw {
    /// Screen-space rectangle of the drawn block (at least the caller's column
    /// width and the block's vertical extent).
    pub rect: egui::Rect,
    /// A link clicked in the block, for the caller to follow.
    pub link: Option<String>,
    /// Whether a task-list checkbox was clicked.
    pub task_clicked: bool,
    /// Source byte offset of the clicked task marker's `[` in `[ ]`/`[x]`,
    /// when source mapping is available.
    pub task_marker: Option<usize>,
    /// Galley-based hit testing for this block's text.
    pub hit: BlockHit,
}

impl BlockDraw {
    /// Approximate nearest UTF-8 source byte offset for `pointer`, if this
    /// block has source mapping.
    pub fn source_offset(&self, pointer: egui::Pos2) -> Option<usize> {
        self.hit.source_offset(pointer)
    }
}

/// Galley-based hit testing for one drawn block.
#[derive(Clone, Default)]
pub struct BlockHit {
    galleys: Vec<GalleyHit>,
    regions: Vec<(egui::Rect, Range<usize>)>,
    fallback: Option<Range<usize>>,
}

impl BlockHit {
    /// Approximate nearest UTF-8 source byte offset for `pointer` in this
    /// block. Uses each text galley's cursor position, then maps rendered text
    /// back to the source; pointers outside the text use the nearest galley.
    pub fn source_offset(&self, pointer: egui::Pos2) -> Option<usize> {
        if let Some((_, range)) = self.regions.iter().find(|(rect, _)| rect.contains(pointer)) {
            return Some(range.start);
        }
        if self.galleys.is_empty() {
            return self.fallback.as_ref().map(|range| range.start);
        }
        let nearest = self.galleys.iter().min_by(|a, b| {
            let a = rect_distance_sq(a.rect, pointer);
            let b = rect_distance_sq(b.rect, pointer);
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        })?;
        let local = pointer - nearest.rect.min;
        let local = egui::vec2(
            local.x.clamp(0.0, nearest.rect.width()),
            local.y.clamp(0.0, nearest.rect.height()),
        );
        let cursor = nearest.galley.cursor_from_pos(local);
        let byte = nearest
            .galley
            .job
            .text
            .char_indices()
            .nth(cursor.index.into())
            .map_or(nearest.galley.job.text.len(), |(byte, _)| byte);
        Some(nearest.map.source_offset(byte))
    }
}

fn rect_distance_sq(rect: egui::Rect, point: egui::Pos2) -> f32 {
    let dx = if point.x < rect.left() {
        rect.left() - point.x
    } else if point.x > rect.right() {
        point.x - rect.right()
    } else {
        0.0
    };
    let dy = if point.y < rect.top() {
        rect.top() - point.y
    } else if point.y > rect.bottom() {
        point.y - rect.bottom()
    } else {
        0.0
    };
    dx * dx + dy * dy
}

#[derive(Clone)]
struct GalleyHit {
    rect: egui::Rect,
    galley: std::sync::Arc<egui::Galley>,
    map: TextMap,
}

/// Maps byte offsets in one rendered galley back to source offsets.
#[derive(Clone, Default)]
struct TextMap {
    pieces: Vec<TextPiece>,
    fallback: Range<usize>,
}

#[derive(Clone)]
struct TextPiece {
    /// Byte range in the galley's text.
    rendered: Range<usize>,
    /// Source range it came from.
    source: Range<usize>,
    /// True when `source` holds exactly the rendered text.
    exact: bool,
}

impl TextMap {
    fn source_offset(&self, byte: usize) -> usize {
        let mut best: Option<&TextPiece> = None;
        for piece in &self.pieces {
            if byte < piece.rendered.start {
                break;
            }
            best = Some(piece);
            if byte < piece.rendered.end {
                return piece_offset(piece, byte - piece.rendered.start);
            }
        }
        match best {
            Some(piece) => piece_offset(piece, piece.rendered.len()),
            None => self.fallback.start,
        }
    }
}

fn piece_offset(piece: &TextPiece, offset: usize) -> usize {
    let len = piece.rendered.len();
    let offset = offset.min(len);
    if piece.exact && piece.source.len() >= len {
        piece.source.start + offset
    } else if len == 0 || offset == 0 {
        piece.source.start
    } else if offset >= len {
        piece.source.end
    } else if offset * 2 < len {
        piece.source.start
    } else {
        piece.source.end
    }
}

/// Parsed Markdown, ready to draw, and what drawing it needs to remember.
pub struct MarkdownView {
    markdown: Markdown,
    /// Present only for views built with [`MarkdownView::new_mapped`].
    source_map: Option<SourceMap>,
    /// The folder image paths are relative to; without one only absolute
    /// paths show.
    pub base: Option<PathBuf>,
    /// Show images (needs bedtime-ui's `image` feature for its loaders).
    pub images: bool,
    pub style: MarkdownStyle,
    /// Wrap code blocks and fit tables to the width instead of scrolling them
    /// sideways: for a chat transcript in a narrow panel.
    pub wrap_blocks: bool,
    /// A heading to scroll to, by anchor, when next drawn.
    pub scroll_to: Option<String>,
    #[cfg(feature = "syntax")]
    analysis: Option<Analysis>,
}

/// Code blocks being coloured: their text, fenced, in one Markdown source
/// (so each is coloured as its own language), and where each block is in it.
#[cfg(feature = "syntax")]
struct Analysis {
    session: bedtime_syntax::AnalysisSession,
    blocks: Vec<Range<usize>>,
}

impl MarkdownView {
    pub fn new(text: &str) -> Self {
        Self::from(parse(text))
    }

    /// Like [`MarkdownView::new`], but with a [`SourceMap`] for live editing:
    /// top-level source segments, per-block hit testing, and task markers.
    pub fn new_mapped(text: &str) -> Self {
        let (markdown, source_map) = parse_mapped(text);
        let mut view = Self::from(markdown);
        view.source_map = Some(source_map);
        view
    }

    /// The source map, when built with [`MarkdownView::new_mapped`].
    pub fn source_map(&self) -> Option<&SourceMap> {
        self.source_map.as_ref()
    }

    /// `text` as one paragraph, not read as Markdown.
    pub fn plain(text: &str) -> Self {
        Self::from(Markdown {
            blocks: vec![Block::Paragraph(vec![Run {
                text: text.to_owned(),
                style: Default::default(),
                link: None,
                image: None,
            }])],
        })
    }

    pub fn style(mut self, style: MarkdownStyle) -> Self {
        self.style = style;
        self
    }

    /// Wrap code blocks and fit tables to the width instead of letting them
    /// scroll sideways.
    pub fn wrap_blocks(mut self, wrap: bool) -> Self {
        self.wrap_blocks = wrap;
        self
    }

    pub fn markdown(&self) -> &Markdown {
        &self.markdown
    }

    /// Colour code blocks from `spans` over the source (sorted, disjoint).
    pub fn colour(&mut self, spans: &[(Range<usize>, SyntaxRole)]) {
        self.markdown.colour(spans);
        #[cfg(feature = "syntax")]
        {
            self.analysis = None;
        }
    }

    /// Colour code blocks on a thread of the view's own, each as its fence's
    /// language, or `default` (a name or file name) without one. Without the
    /// `syntax` feature they stay plain.
    pub fn code_language(self, default: &str) -> Self {
        #[cfg(feature = "syntax")]
        {
            let mut this = self;
            let mut source = String::new();
            let mut blocks = Vec::new();
            this.markdown.visit_code(&mut |code| {
                let language = if code.language.is_empty() {
                    default
                } else {
                    code.language.as_str()
                };
                // A fence longer than any run of backticks inside.
                let longest = code
                    .text
                    .split(|c| c != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or(0);
                let fence = "`".repeat(longest.max(2) + 1);
                source.push_str(&format!("{fence}{language}\n"));
                let start = source.len();
                source.push_str(&code.text);
                blocks.push(start..source.len());
                source.push_str(&format!("\n{fence}\n\n"));
            });
            if !blocks.is_empty() {
                let mut session = bedtime_syntax::AnalysisSession::new();
                session.request(std::sync::Arc::new(source), 0, "markdown", None);
                this.analysis = Some(Analysis { session, blocks });
            }
            this
        }
        #[cfg(not(feature = "syntax"))]
        {
            let _ = default;
            self
        }
    }

    /// Whether code colours are still on their way.
    pub fn colouring(&self) -> bool {
        #[cfg(feature = "syntax")]
        if let Some(analysis) = &self.analysis {
            return analysis.session.status() == &bedtime_syntax::AnalysisStatus::Pending;
        }
        false
    }

    /// Draw it with the theme and rounding of `context`. Returns the link
    /// clicked, if one was.
    pub fn show(&mut self, ui: &mut egui::Ui, context: &UiContext<'_>) -> Option<String> {
        self.show_themed(ui, context.theme, context.metrics.rounding)
    }

    /// Draw it with `theme`, for a caller without a `UiContext`.
    pub fn show_themed(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        rounding: f32,
    ) -> Option<String> {
        self.poll(ui.ctx());
        let mut clicked = None;
        let mut draw = Draw::new(ui, theme, rounding, &mut clicked, self.scroll_to.take());
        draw.base = self.base.clone();
        draw.images = self.images;
        draw.wrap_blocks = self.wrap_blocks;
        match self.style {
            MarkdownStyle::Document => draw.document(ui, &self.markdown),
            MarkdownStyle::Compact => {
                draw.compact = true;
                let size = draw.body.size;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(size * 0.35, size * 0.45);
                    draw.blocks(ui, &self.markdown.blocks);
                });
            }
        }
        // Not reached yet (the heading isn't drawn): try again next time.
        self.scroll_to = draw.scroll_to.take();
        clicked
    }

    /// Draw one rendered top-level block in the caller's UI/scroll area,
    /// without the document scroll area or readable-measure centering. Uses
    /// the view's `style`, `base`, `images` and `wrap_blocks`.
    ///
    /// Returns `None` when `block` is out of range. With a mapped view the
    /// result includes the block rect, clicked link/task marker, and
    /// galley-based hit testing.
    pub fn draw_block(
        &mut self,
        ui: &mut egui::Ui,
        context: &UiContext<'_>,
        block: usize,
    ) -> Option<BlockDraw> {
        self.draw_block_themed(ui, context.theme, context.metrics.rounding, block)
    }

    /// [`MarkdownView::draw_block`] with an explicit theme and rounding.
    pub fn draw_block_themed(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        rounding: f32,
        block: usize,
    ) -> Option<BlockDraw> {
        self.poll(ui.ctx());
        let style = self.style;
        let base = self.base.clone();
        let images = self.images;
        let wrap_blocks = self.wrap_blocks;
        let markdown = &self.markdown;
        let block_ref = markdown.blocks.get(block)?;
        let source = self
            .source_map
            .as_ref()
            .and_then(|map| map.block_source(block));
        let (block_range, runs, tasks) = match source {
            Some((range, runs, tasks)) => (Some(range), runs, tasks),
            None => (None, &[][..], &[][..]),
        };
        let mut clicked = None;
        let mut draw = Draw::new(ui, theme, rounding, &mut clicked, None);
        draw.base = base;
        draw.images = images;
        draw.wrap_blocks = wrap_blocks;
        draw.compact = style == MarkdownStyle::Compact;
        draw.live = true;
        draw.source_range = block_range.clone();
        draw.source_runs = runs;
        draw.source_tasks = tasks;
        draw.hit = Some(BlockHit {
            fallback: block_range,
            ..Default::default()
        });
        let size = draw.body.size;
        let outer = ui.max_rect();
        let inner = ui.scope(|ui| {
            ui.spacing_mut().item_spacing = match style {
                MarkdownStyle::Document => egui::vec2(size * 0.4, size * 0.75),
                MarkdownStyle::Compact => egui::vec2(size * 0.35, size * 0.45),
            };
            draw.block(ui, block_ref);
        });
        let mut rect = inner.response.rect;
        rect.min.x = rect.min.x.min(outer.left());
        rect.max.x = rect.max.x.max(outer.right());
        let task_clicked = draw.task_clicked;
        let task_marker = draw.task_marker;
        let hit = draw.hit.take().unwrap_or_default();
        drop(draw);
        Some(BlockDraw {
            rect,
            link: clicked,
            task_clicked,
            task_marker,
            hit,
        })
    }

    /// Take code colours that arrived.
    fn poll(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "syntax")]
        if let Some(analysis) = &mut self.analysis {
            analysis.session.poll();
            match analysis.session.status() {
                bedtime_syntax::AnalysisStatus::Pending => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
                bedtime_syntax::AnalysisStatus::Ready => {
                    if let Some(observation) = analysis.session.observation() {
                        let spans: Vec<_> = observation
                            .highlights
                            .iter()
                            .filter_map(|h| {
                                Some((h.range.clone(), SyntaxRole::of_capture(&h.capture)?))
                            })
                            .collect();
                        let blocks = std::mem::take(&mut analysis.blocks);
                        let mut index = 0;
                        self.markdown.visit_code(&mut |code| {
                            if let Some(range) = blocks.get(index) {
                                code.highlights = spans_in(&spans, range.clone());
                            }
                            index += 1;
                        });
                    }
                    self.analysis = None;
                }
                _ => self.analysis = None,
            }
        }
        #[cfg(not(feature = "syntax"))]
        let _ = ctx;
    }
}

impl From<Markdown> for MarkdownView {
    fn from(markdown: Markdown) -> Self {
        Self {
            markdown,
            source_map: None,
            base: None,
            images: false,
            style: MarkdownStyle::Document,
            wrap_blocks: false,
            scroll_to: None,
            #[cfg(feature = "syntax")]
            analysis: None,
        }
    }
}

/// `spans` within `range`, moved to start at 0.
#[cfg(feature = "syntax")]
fn spans_in(
    spans: &[(Range<usize>, SyntaxRole)],
    range: Range<usize>,
) -> Vec<(Range<usize>, SyntaxRole)> {
    let first = spans.partition_point(|(span, _)| span.end <= range.start);
    spans[first..]
        .iter()
        .take_while(|(span, _)| span.start < range.end)
        .map(|(span, role)| {
            let start = span.start.max(range.start) - range.start;
            let end = span.end.min(range.end) - range.start;
            (start..end, *role)
        })
        .filter(|(span, _)| !span.is_empty())
        .collect()
}

/// The file an image's source names, relative to `base`; `None` for web and
/// inline (`data:`) images.
pub fn source_path(base: Option<&Path>, source: &str) -> Option<PathBuf> {
    if source.contains("://") || source.starts_with("data:") || source.is_empty() {
        return None;
    }
    let file = source.split(['#', '?']).next().unwrap_or(source);
    let file = percent_decode(file);
    let file = Path::new(&file);
    if file.is_absolute() {
        return Some(file.to_owned());
    }
    Some(base?.join(file))
}

/// `%20` and the like decoded, as in a link to a file.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(i + 1).and_then(|&b| hex(b)),
                bytes.get(i + 2).and_then(|&b| hex(b)),
            )
        {
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What drawing needs: fonts and colours, and what was clicked.
struct Draw<'a> {
    palette: SyntaxPalette,
    text: egui::Color32,
    muted: egui::Color32,
    accent: egui::Color32,
    code_fill: egui::Color32,
    border: egui::Color32,
    callouts: [egui::Color32; 5],
    body: egui::FontId,
    mono: egui::FontId,
    rounding: f32,
    clicked: &'a mut Option<String>,
    scroll_to: Option<String>,
    /// Numbers code blocks and tables, for their scroll areas' IDs.
    counter: usize,
    /// The Markdown file's folder, which image paths are relative to.
    base: Option<PathBuf>,
    /// Show images (`bedtime_ui::image`'s loaders read and decode them).
    images: bool,
    /// The compact style: tighter, smaller headings, no rules under them.
    compact: bool,
    /// Wrap code blocks and fit tables to the width instead of scrolling.
    wrap_blocks: bool,
    /// Drawing a single block for live editing: disable Label selection and
    /// code context menus so live input gets the pointer.
    live: bool,
    /// Source range of the top-level block being drawn, when mapped.
    source_range: Option<Range<usize>>,
    /// Source mappings for the runs of the top-level block being drawn.
    source_runs: &'a [RunSource],
    source_cursor: usize,
    /// Task marker source offsets in the block being drawn.
    source_tasks: &'a [usize],
    task_cursor: usize,
    task_counter: usize,
    /// Hit-testing data, collected only by `draw_block`.
    hit: Option<BlockHit>,
    task_marker: Option<usize>,
    task_clicked: bool,
}

impl<'a> Draw<'a> {
    fn new(
        ui: &egui::Ui,
        theme: &Theme,
        rounding: f32,
        clicked: &'a mut Option<String>,
        scroll_to: Option<String>,
    ) -> Self {
        let p = &theme.palette;
        let c = theme::color;
        Self {
            palette: SyntaxPalette::from_theme(theme),
            text: c(p.text),
            muted: c(p.muted),
            accent: c(p.accent),
            code_fill: c(theme::mix(p.panel_background, p.text, 0.06)),
            border: c(theme::mix(p.panel_background, p.text, 0.16)),
            callouts: [
                c(p.accent),
                c(p.success),
                c(theme::mix(p.accent, p.error, 0.5)),
                c(p.warning),
                c(p.error),
            ],
            body: egui::TextStyle::Body.resolve(ui.style()),
            mono: egui::TextStyle::Monospace.resolve(ui.style()),
            rounding,
            clicked,
            scroll_to,
            counter: 0,
            base: None,
            images: false,
            compact: false,
            wrap_blocks: false,
            live: false,
            source_range: None,
            source_runs: &[],
            source_cursor: 0,
            source_tasks: &[],
            task_cursor: 0,
            task_counter: 0,
            hit: None,
            task_marker: None,
            task_clicked: false,
        }
    }

    fn collect_hit(&self) -> bool {
        self.hit.is_some() && self.source_range.is_some()
    }

    fn take_sources(&mut self, count: usize) -> &'a [RunSource] {
        let runs = self.source_runs;
        let start = self.source_cursor.min(runs.len());
        let end = (start + count).min(runs.len());
        self.source_cursor = end;
        &runs[start..end]
    }

    fn record_galley(
        &mut self,
        rect: egui::Rect,
        galley: std::sync::Arc<egui::Galley>,
        map: TextMap,
    ) {
        if let Some(hit) = &mut self.hit {
            hit.galleys.push(GalleyHit { rect, galley, map });
        }
    }

    fn record_region(&mut self, rect: egui::Rect, range: Option<Range<usize>>) {
        if let (Some(hit), Some(range)) = (&mut self.hit, range) {
            hit.regions.push((rect, range));
        }
    }

    fn next_task_marker(&mut self) -> Option<usize> {
        let marker = self.source_tasks.get(self.task_cursor).copied();
        if marker.is_some() {
            self.task_cursor += 1;
        }
        marker
    }

    fn document(&mut self, ui: &mut egui::Ui, markdown: &Markdown) {
        let size = self.body.size;
        egui::ScrollArea::vertical()
            .id_salt("markdown")
            .auto_shrink(false)
            .show(ui, |ui| {
                // A readable measure, centred in wide panels.
                let width = ui.available_width();
                let measure = (size * 52.0).min(width - size * 3.0).max(size * 8.0);
                let side = ((width - measure) / 2.0).max(0.0);
                ui.add_space(size * 1.2);
                let rect = egui::Rect::from_min_size(
                    ui.cursor().min + egui::vec2(side, 0.0),
                    egui::vec2(measure, f32::INFINITY),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(size * 0.4, size * 0.75);
                    self.blocks(ui, &markdown.blocks);
                });
                ui.add_space(size * 3.0);
            });
    }

    fn blocks(&mut self, ui: &mut egui::Ui, blocks: &[Block]) {
        for block in blocks {
            self.block(ui, block);
        }
    }

    fn block(&mut self, ui: &mut egui::Ui, block: &Block) {
        match block {
            Block::Heading {
                level,
                text,
                anchor,
            } => self.heading(ui, *level, text, anchor),
            Block::Paragraph(runs) => {
                self.inline(ui, runs, &self.body.clone(), self.text);
            }
            Block::Code(code) => self.code(ui, code),
            Block::Quote { kind, blocks } => self.quote(ui, *kind, blocks),
            Block::List { start, items } => self.list(ui, *start, items),
            Block::Table {
                alignments,
                head,
                rows,
            } => self.table(ui, alignments, head, rows),
            Block::Rule => {
                ui.add(egui::Separator::default().spacing(self.body.size));
            }
            Block::Html(html) => {
                let job = egui::text::LayoutJob::simple(
                    html.clone(),
                    self.mono.clone(),
                    self.muted,
                    ui.available_width(),
                );
                let hit_job = self.collect_hit().then(|| job.clone());
                let response = ui.add(egui::Label::new(job).selectable(!self.live));
                if let Some(job) = hit_job {
                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                    let fallback = self.source_range.clone().unwrap_or(0..0);
                    let mut pieces = Vec::new();
                    if !html.is_empty() {
                        pieces.push(TextPiece {
                            rendered: 0..html.len(),
                            source: fallback.clone(),
                            exact: false,
                        });
                    }
                    self.record_galley(response.rect, galley, TextMap { pieces, fallback });
                }
            }
        }
    }

    fn heading(&mut self, ui: &mut egui::Ui, level: u8, text: &[Run], anchor: &str) {
        let scales = if self.compact {
            [1.2, 1.12, 1.05, 1.0, 1.0, 0.95]
        } else {
            [1.75, 1.45, 1.25, 1.1, 1.0, 0.95]
        };
        let scale = scales[(level.clamp(1, 6) - 1) as usize];
        if level <= 2 && !self.compact {
            ui.add_space(self.body.size * 0.4);
        }
        let font = crate::fonts::styled(
            ui.ctx(),
            egui::FontId::monospace(self.body.size * scale),
            true,
            false,
        );
        let color = if level >= 6 { self.muted } else { self.text };
        let response = self.inline(ui, text, &font, color);
        if self.scroll_to.as_deref() == Some(anchor) {
            response.scroll_to_me(Some(egui::Align::TOP));
            self.scroll_to = None;
        }
        if level <= 2 && !self.compact {
            let y = ui.cursor().top() - ui.spacing().item_spacing.y * 0.5;
            let x = ui.max_rect().x_range();
            ui.painter()
                .hline(x, y, egui::Stroke::new(1.0, self.border));
        }
    }

    /// Wrapped text with clickable links, and images in place.
    fn inline(
        &mut self,
        ui: &mut egui::Ui,
        runs: &[Run],
        font: &egui::FontId,
        color: egui::Color32,
    ) -> egui::Response {
        let sources = self.take_sources(runs.len());
        if runs.iter().all(|run| run.image.is_none()) {
            return self.text(ui, runs, font, color, sources);
        }
        // Text and images, one after another, wrapping.
        let full = ui.max_rect().width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut rest = runs;
            let mut offset = 0;
            while let Some(first) = rest.first() {
                let same = |run: &Run| match &first.image {
                    Some(source) => run.image.as_ref() == Some(source),
                    None => run.image.is_none(),
                };
                let length = rest.iter().take_while(|run| same(run)).count();
                let (piece, after) = rest.split_at(length);
                let piece_sources = sources
                    .get(offset..(offset + length).min(sources.len()))
                    .unwrap_or(&[]);
                offset += length;
                rest = after;
                match &first.image {
                    Some(source) if self.image(ui, source, piece, full, piece_sources) => {}
                    _ => {
                        self.text(ui, piece, font, color, piece_sources);
                    }
                }
            }
        })
        .response
    }

    /// The image `source`, no wider than `full`; false when it can't show
    /// (not loaded, failed, or on the web), for its description to show.
    fn image(
        &mut self,
        ui: &mut egui::Ui,
        source: &str,
        runs: &[Run],
        full: f32,
        sources: &[RunSource],
    ) -> bool {
        let Some(path) = source_path(self.base.as_deref(), source) else {
            return false;
        };
        if !self.images {
            return false;
        }
        let description: String = runs.iter().map(|run| run.text.as_str()).collect();
        let uri = format!("file://{}", path.display());
        let size = match ui.ctx().try_load_image(&uri, egui::SizeHint::default()) {
            Ok(egui::load::ImagePoll::Ready { image }) => image.source_size,
            Ok(egui::load::ImagePoll::Pending { .. }) => return false,
            Err(error) => {
                let error = format!("{}: {error}", path.display());
                self.text(ui, runs, &self.body.clone(), self.text, sources)
                    .on_hover_text(error);
                return true;
            }
        };
        let shown = if size.x > full {
            size * (full / size.x)
        } else {
            size
        };
        let response = ui.add(
            egui::Image::new(uri)
                .fit_to_exact_size(shown)
                .alt_text(&description)
                .sense(if self.live {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click()
                }),
        );
        if self.collect_hit() {
            let range = sources
                .first()
                .and_then(|source| source.fallback_range())
                .or_else(|| self.source_range.clone());
            self.record_region(response.rect, range);
        }
        let link = runs.iter().find_map(|run| run.link.clone());
        if let Some(link) = link {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let clicked = if self.live {
                response.hovered() && ui.input(|i| i.pointer.primary_clicked())
            } else {
                response.clicked()
            };
            if clicked {
                *self.clicked = Some(link.clone());
            }
            response.on_hover_text_at_pointer(link);
        } else if !description.is_empty() {
            response.on_hover_text(description);
        }
        true
    }

    /// Wrapped text with clickable links (images as their descriptions).
    fn text(
        &mut self,
        ui: &mut egui::Ui,
        runs: &[Run],
        font: &egui::FontId,
        color: egui::Color32,
        sources: &[RunSource],
    ) -> egui::Response {
        let collect = self.collect_hit();
        let fallback = if collect {
            self.source_range.clone().unwrap_or(0..0)
        } else {
            0..0
        };
        let mut job = egui::text::LayoutJob::default();
        let mut links = Vec::new();
        let mut pieces = Vec::new();
        for (index, run) in runs.iter().enumerate() {
            let start = job.text.len();
            let text = if run.style.image {
                format!(
                    "[{}]",
                    if run.text.is_empty() {
                        "image"
                    } else {
                        &run.text
                    }
                )
            } else {
                run.text.clone()
            };
            job.append(&text, 0.0, self.format(ui.ctx(), run, font, color));
            if let Some(link) = &run.link {
                links.push((start..job.text.len(), link.clone()));
            }
            if collect {
                let source = sources.get(index);
                if run.style.image {
                    let image_range = source
                        .and_then(|source| source.fallback_range())
                        .unwrap_or_else(|| fallback.clone());
                    if run.text.is_empty() {
                        if start < job.text.len() {
                            pieces.push(TextPiece {
                                rendered: start..job.text.len(),
                                source: image_range,
                                exact: false,
                            });
                        }
                    } else if let Some(source) = source {
                        pieces.push(TextPiece {
                            rendered: start..start + 1,
                            source: image_range.clone(),
                            exact: false,
                        });
                        for piece in source.pieces() {
                            let len = piece.len.min(run.text.len().saturating_sub(piece.at));
                            if len == 0 {
                                continue;
                            }
                            let rendered = start + 1 + piece.at;
                            if rendered + len > start + text.len() {
                                continue;
                            }
                            pieces.push(TextPiece {
                                rendered: rendered..rendered + len,
                                source: piece.source.clone(),
                                exact: piece.exact,
                            });
                        }
                        pieces.push(TextPiece {
                            rendered: start + text.len() - 1..start + text.len(),
                            source: image_range,
                            exact: false,
                        });
                    } else if start < job.text.len() {
                        pieces.push(TextPiece {
                            rendered: start..job.text.len(),
                            source: image_range,
                            exact: false,
                        });
                    }
                } else if let Some(source) = source {
                    let mut any = false;
                    for piece in source.pieces() {
                        let len = piece.len.min(run.text.len().saturating_sub(piece.at));
                        if len == 0 {
                            continue;
                        }
                        let rendered = start + piece.at;
                        pieces.push(TextPiece {
                            rendered: rendered..rendered + len,
                            source: piece.source.clone(),
                            exact: piece.exact,
                        });
                        any = true;
                    }
                    if !any && start < start + text.len() {
                        let range = source.fallback_range().unwrap_or_else(|| fallback.clone());
                        pieces.push(TextPiece {
                            rendered: start..start + text.len(),
                            source: range,
                            exact: false,
                        });
                    }
                } else if start < start + text.len() {
                    pieces.push(TextPiece {
                        rendered: start..start + text.len(),
                        source: fallback.clone(),
                        exact: false,
                    });
                }
            }
        }
        job.wrap.max_width = ui.available_width();
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let label = if self.live {
            // Non-interactive so live input gets the pointer; no built-in
            // selection or context menu. Link clicks are read from the input
            // below while the pointer is over the link.
            egui::Label::new(galley.clone()).selectable(false)
        } else {
            egui::Label::new(galley.clone()).selectable(true)
        };
        let response = ui.add(label);
        if collect {
            self.record_galley(response.rect, galley.clone(), TextMap { pieces, fallback });
        }
        if links.is_empty() {
            return response;
        }
        let link = response.hover_pos().and_then(|pointer| {
            let cursor = galley.cursor_from_pos(pointer - response.rect.min);
            let byte = galley
                .job
                .text
                .char_indices()
                .nth(cursor.index.into())
                .map_or(galley.job.text.len(), |(byte, _)| byte);
            // The cursor sits between characters: the one after it.
            links
                .iter()
                .find(|(range, _)| range.contains(&byte))
                .map(|(_, link)| link.clone())
        });
        if let Some(link) = link {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let clicked = if self.live {
                ui.input(|i| i.pointer.primary_clicked())
            } else {
                response.clicked()
            };
            if clicked {
                *self.clicked = Some(link.clone());
            }
            return response.on_hover_text_at_pointer(link);
        }
        response
    }

    fn format(
        &self,
        ctx: &egui::Context,
        run: &Run,
        font: &egui::FontId,
        color: egui::Color32,
    ) -> egui::TextFormat {
        let style = run.style;
        let italic = style.emphasis || style.image;
        let font_id = if style.code {
            crate::fonts::styled(
                ctx,
                egui::FontId::monospace(font.size),
                style.strong,
                italic,
            )
        } else {
            crate::fonts::styled(ctx, font.clone(), style.strong, italic)
        };
        let mut format = egui::TextFormat {
            font_id,
            color,
            ..Default::default()
        };
        if style.code {
            format.background = self.code_fill;
        }
        if style.strike {
            format.strikethrough = egui::Stroke::new(1.0, color);
        }
        if style.image {
            format.color = self.muted;
        }
        if run.link.is_some() && !style.image {
            format.color = self.accent;
            format.underline = egui::Stroke::new(1.0, self.accent.gamma_multiply(0.5));
        }
        format
    }

    fn code(&mut self, ui: &mut egui::Ui, code: &Code) {
        self.counter += 1;
        let id = ui.id().with(("code", self.counter));
        let mut job = egui::text::LayoutJob::default();
        let plain = |job: &mut egui::text::LayoutJob, text: &str, color| {
            job.append(
                text,
                0.0,
                egui::TextFormat {
                    font_id: self.mono.clone(),
                    color,
                    ..Default::default()
                },
            )
        };
        let mut at = 0;
        for (range, role) in &code.highlights {
            if range.start < at {
                continue;
            }
            plain(&mut job, &code.text[at..range.start], self.text);
            plain(
                &mut job,
                &code.text[range.clone()],
                self.palette.role(*role),
            );
            at = range.end;
        }
        plain(&mut job, &code.text[at..], self.text);
        let collect = self.collect_hit();
        let mut code_map = if collect {
            let fallback = self.source_range.clone().unwrap_or(0..0);
            let mut pieces = Vec::new();
            let code_pieces = code.pieces();
            for (i, (at, source)) in code_pieces.iter().enumerate() {
                let end = code_pieces
                    .get(i + 1)
                    .map_or(code.text.len(), |(next, _)| *next)
                    .min(code.text.len());
                let start = (*at).min(code.text.len());
                if start >= end {
                    continue;
                }
                pieces.push(TextPiece {
                    rendered: start..end,
                    source: source.clone(),
                    exact: code.piece_exact().get(i).copied().unwrap_or(false)
                        && source.len() >= end - start,
                });
            }
            if pieces.is_empty() && !code.text.is_empty() {
                pieces.push(TextPiece {
                    rendered: 0..code.text.len(),
                    source: fallback.clone(),
                    exact: false,
                });
            }
            Some(TextMap { pieces, fallback })
        } else {
            None
        };
        let frame = egui::Frame::NONE
            .fill(self.code_fill)
            .corner_radius(self.rounding)
            .inner_margin(egui::Margin::same(
                (self.body.size * if self.compact { 0.5 } else { 0.8 }) as i8,
            ))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.wrap_blocks {
                    job.wrap.max_width = ui.available_width();
                    job.wrap.break_anywhere = true;
                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                    let response = ui.add(egui::Label::new(galley.clone()).selectable(!self.live));
                    if let Some(map) = code_map.take() {
                        self.record_galley(response.rect, galley, map);
                    }
                } else {
                    let hit_job = if collect {
                        let mut job = job.clone();
                        job.wrap.max_width = f32::INFINITY;
                        Some(job)
                    } else {
                        None
                    };
                    egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
                        let response =
                            ui.add(egui::Label::new(job).extend().selectable(!self.live));
                        if let (Some(map), Some(job)) = (code_map.take(), hit_job) {
                            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                            self.record_galley(response.rect, galley, map);
                        }
                    });
                }
            });
        let rect = frame.response.rect;
        // In a tooltip the language is the file's: no need to say.
        if !code.language.is_empty() && !self.compact {
            ui.painter().text(
                rect.right_top() + egui::vec2(-6.0, 4.0),
                egui::Align2::RIGHT_TOP,
                &code.language,
                egui::FontId::monospace(crate::TextRole::Small.size(ui)),
                self.muted,
            );
        }
        if !self.live {
            frame
                .response
                .interact(egui::Sense::click())
                .context_menu_styled(|ui| {
                    if ui.button("Copy Code").clicked() {
                        ui.ctx().copy_text(code.text.clone());
                    }
                });
        }
    }

    fn quote(&mut self, ui: &mut egui::Ui, kind: Option<Callout>, blocks: &[Block]) {
        let bar = match kind {
            None => self.border,
            Some(kind) => self.callouts[kind as usize],
        };
        let size = self.body.size;
        let response = egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: (size * 1.1) as i8,
                ..Default::default()
            })
            .show(ui, |ui| {
                if let Some(kind) = kind {
                    let title = match kind {
                        Callout::Note => "Note",
                        Callout::Tip => "Tip",
                        Callout::Important => "Important",
                        Callout::Warning => "Warning",
                        Callout::Caution => "Caution",
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(crate::fonts::styled(
                                ui.ctx(),
                                egui::FontId::monospace(size),
                                true,
                                false,
                            ))
                            .color(bar),
                    );
                }
                let text = self.text;
                self.text = self.muted.lerp_to_gamma(text, 0.5);
                self.blocks(ui, blocks);
                self.text = text;
            })
            .response;
        let rect = response.rect;
        ui.painter().vline(
            rect.left() + 1.5,
            rect.y_range(),
            egui::Stroke::new(3.0, bar),
        );
    }

    fn list(&mut self, ui: &mut egui::Ui, start: Option<u64>, items: &[Item]) {
        let size = self.body.size;
        let gutter = match start {
            Some(start) => {
                let widest = (start + items.len() as u64).to_string().len() as f32;
                size * (widest * 0.6 + 1.2)
            }
            None => size * 1.4,
        };
        let spacing = ui.spacing().item_spacing.y;
        for (i, item) in items.iter().enumerate() {
            let top = ui.cursor().min;
            let row = self.body.size * 1.0 + 2.0;
            let center_y = top.y + row * 0.55;
            // Consume task markers in source order (before nested item blocks).
            let marker = if self.hit.is_some() && item.checked.is_some() {
                self.next_task_marker()
            } else {
                None
            };
            let checkbox_rect = item.checked.map(|_| {
                let side = size * 0.8;
                egui::Rect::from_center_size(
                    egui::pos2(top.x + gutter - size * 0.9, center_y),
                    egui::vec2(side, side),
                )
            });
            if self.hit.is_some()
                && let Some(rect) = checkbox_rect
            {
                if let Some(marker) = marker {
                    self.record_region(rect.expand(2.0), Some(marker..marker + 3));
                }
                let id = ui.id().with(("task", self.task_counter));
                self.task_counter += 1;
                let response = ui.interact(rect.expand(2.0), id, egui::Sense::click());
                if response.clicked() {
                    self.task_clicked = true;
                    self.task_marker = marker;
                }
                response.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            ui.scope(|ui| {
                // Tight items sit closer than paragraphs.
                ui.spacing_mut().item_spacing.y = spacing * 0.6;
                ui.spacing_mut().indent = gutter;
                ui.visuals_mut().indent_has_left_vline = false;
                ui.indent(("item", i), |ui| self.blocks(ui, &item.blocks));
            });
            let painter = ui.painter();
            match (item.checked, start) {
                (Some(checked), _) => {
                    let rect = checkbox_rect.expect("checked item has a checkbox");
                    let stroke =
                        egui::Stroke::new(1.2, if checked { self.accent } else { self.muted });
                    painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
                    if checked {
                        painter.add(egui::Shape::line(
                            vec![
                                rect.lerp_inside(egui::vec2(0.22, 0.52)),
                                rect.lerp_inside(egui::vec2(0.42, 0.72)),
                                rect.lerp_inside(egui::vec2(0.78, 0.28)),
                            ],
                            egui::Stroke::new(1.6, self.accent),
                        ));
                    }
                }
                (None, Some(start)) => {
                    painter.text(
                        egui::pos2(top.x + gutter - size * 0.4, top.y),
                        egui::Align2::RIGHT_TOP,
                        format!("{}.", start + i as u64),
                        self.body.clone(),
                        self.muted,
                    );
                }
                (None, None) => {
                    painter.circle_filled(
                        egui::pos2(top.x + gutter - size * 0.8, center_y),
                        size * 0.16,
                        self.muted,
                    );
                }
            }
        }
    }

    fn table(
        &mut self,
        ui: &mut egui::Ui,
        alignments: &[pulldown_cmark::Alignment],
        head: &[Vec<Run>],
        rows: &[Vec<Vec<Run>>],
    ) {
        self.counter += 1;
        let id = ui.id().with(("table", self.counter));
        let bold = crate::fonts::styled(ui.ctx(), self.body.clone(), true, false);
        let body = self.body.clone();
        let wrap = self.wrap_blocks;
        let columns = head
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        let cell_width = if wrap {
            let spacing = self.body.size * 1.2;
            let inner =
                (ui.available_width() - 16.0 - spacing * (columns.saturating_sub(1)) as f32)
                    .max(self.body.size * 4.0);
            (inner / columns as f32).max(self.body.size * 4.0)
        } else {
            self.body.size * 24.0
        };
        let mut draw_table = |ui: &mut egui::Ui| {
            egui::Frame::NONE
                .stroke(egui::Stroke::new(1.0, self.border))
                .corner_radius(self.rounding)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    egui::Grid::new(id.with("grid"))
                        .striped(true)
                        .spacing(egui::vec2(self.body.size * 1.2, self.body.size * 0.4))
                        .show(ui, |ui| {
                            let cell =
                                |draw: &mut Self,
                                 ui: &mut egui::Ui,
                                 column: usize,
                                 runs: &[Run],
                                 font: &egui::FontId| {
                                    let align = match alignments.get(column) {
                                        Some(pulldown_cmark::Alignment::Right) => egui::Align::Max,
                                        Some(pulldown_cmark::Alignment::Center) => {
                                            egui::Align::Center
                                        }
                                        _ => egui::Align::Min,
                                    };
                                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                                        ui.set_max_width(cell_width);
                                        draw.inline(ui, runs, font, draw.text);
                                    });
                                };
                            for (column, runs) in head.iter().enumerate() {
                                cell(self, ui, column, runs, &bold);
                            }
                            ui.end_row();
                            for row in rows {
                                for (column, runs) in row.iter().enumerate() {
                                    cell(self, ui, column, runs, &body);
                                }
                                ui.end_row();
                            }
                        });
                });
        };
        if wrap {
            draw_table(ui);
        } else {
            egui::ScrollArea::horizontal()
                .id_salt(id)
                .show(ui, |ui| draw_table(ui));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_files_are_decoded() {
        assert_eq!(percent_decode("My%20Notes.md"), "My Notes.md");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn sources_are_files_beside_the_markdown() {
        let base = Some(Path::new("/docs"));
        assert_eq!(
            source_path(base, "img/My%20Logo.png?raw=true"),
            Some(PathBuf::from("/docs/img/My Logo.png"))
        );
        assert_eq!(
            source_path(base, "/abs.png"),
            Some(PathBuf::from("/abs.png"))
        );
        assert_eq!(source_path(base, "https://x.org/a.png"), None);
        assert_eq!(source_path(None, "a.png"), None);
    }

    #[test]
    fn plain_text_is_one_paragraph_as_written() {
        let view = MarkdownView::plain("a *b*\n# c");
        let [Block::Paragraph(runs)] = view.markdown().blocks.as_slice() else {
            panic!("{:?}", view.markdown().blocks);
        };
        assert_eq!(runs[0].text, "a *b*\n# c");
    }

    fn draw_in(
        ctx: &egui::Context,
        view: &mut MarkdownView,
        theme: &Theme,
        block: usize,
        events: Vec<egui::Event>,
    ) -> Option<BlockDraw> {
        let mut result = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                result = view.draw_block_themed(ui, theme, 0.0, block);
            },
        );
        output.textures_delta.clear();
        result
    }

    fn click_at(
        ctx: &egui::Context,
        view: &mut MarkdownView,
        theme: &Theme,
        block: usize,
        pos: egui::Pos2,
    ) -> BlockDraw {
        let _ = draw_in(
            ctx,
            view,
            theme,
            block,
            vec![egui::Event::PointerMoved(pos)],
        );
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let _ = draw_in(ctx, view, theme, block, vec![button(true)]);
        draw_in(ctx, view, theme, block, vec![button(false)]).unwrap()
    }

    #[test]
    fn drawing_one_block_hit_tests_text_through_galleys() {
        let source = "Hello *world*\n";
        let mut view = MarkdownView::new_mapped(source);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let draw = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        assert_eq!(draw.rect.left(), 0.0);
        assert!(draw.rect.width() >= 600.0);
        assert_eq!(draw.hit.galleys.len(), 1);
        let galley = &draw.hit.galleys[0];
        assert_eq!(galley.galley.job.text, "Hello world");
        let local = galley
            .galley
            .pos_from_cursor(egui::text::CCursor::new(8))
            .center();
        let pointer = galley.rect.min + local.to_vec2();
        let offset = draw.source_offset(pointer).unwrap();
        assert_eq!(offset, 9, "rendered 'r' maps into *world* in the source");
        assert!(source.is_char_boundary(offset));
        let end_pointer = egui::pos2(galley.rect.right() + 20.0, galley.rect.center().y);
        assert_eq!(draw.source_offset(end_pointer), Some(12));
        let above = egui::pos2(galley.rect.left(), galley.rect.top() - 50.0);
        let offset = draw.source_offset(above).unwrap();
        assert!(source.is_char_boundary(offset));
        assert!(offset <= 6);
    }

    #[test]
    fn drawing_a_block_reports_link_clicks() {
        let source = "[site](https://x.org)\n";
        let mut view = MarkdownView::new_mapped(source);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let first = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        let center = first.hit.galleys[0].rect.center();
        let clicked = click_at(&ctx, &mut view, &theme, 0, center);
        assert_eq!(clicked.link.as_deref(), Some("https://x.org"));
    }

    #[test]
    fn drawing_a_list_reports_checkbox_clicks_with_marker_offset() {
        let source = "- [ ] one\n- [x] two\n";
        let mut view = MarkdownView::new_mapped(source);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let first = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        assert!(!first.task_clicked);
        assert_eq!(first.hit.regions.len(), 2);
        assert_eq!(
            first.source_offset(first.hit.regions[0].0.center()),
            Some(2)
        );
        assert_eq!(
            first.source_offset(first.hit.regions[1].0.center()),
            Some(source.find("[x]").unwrap())
        );
        let center = first.hit.regions[0].0.center();
        let clicked = click_at(&ctx, &mut view, &theme, 0, center);
        assert!(clicked.task_clicked);
        assert_eq!(clicked.task_marker, Some(2));
    }

    #[test]
    fn hit_testing_returns_utf8_source_boundaries() {
        let source = "a 😀 b\n";
        let mut view = MarkdownView::new_mapped(source);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let draw = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        let galley = &draw.hit.galleys[0];
        for index in 0..=galley.galley.job.text.chars().count() {
            let local = galley
                .galley
                .pos_from_cursor(egui::text::CCursor::new(index))
                .center();
            let pointer = galley.rect.min + local.to_vec2();
            let offset = draw.source_offset(pointer).unwrap();
            assert!(source.is_char_boundary(offset), "{index} -> {offset}");
            assert!(offset <= source.len());
        }
    }

    #[test]
    fn drawing_blocks_with_multiple_galleys_maps_each_part() {
        let source = "| a | b |\n|---|---|\n| 1 | 2 |\n\n- one\n- two\n";
        let mut view = MarkdownView::new_mapped(source).wrap_blocks(true);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let table = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        assert_eq!(table.hit.galleys.len(), 4);
        for galley in &table.hit.galleys {
            let offset = table.source_offset(galley.rect.center()).unwrap();
            assert!(source.is_char_boundary(offset));
            assert!(offset < source.find("\n\n- one").unwrap());
        }
        let list = draw_in(&ctx, &mut view, &theme, 1, vec![]).unwrap();
        assert_eq!(list.hit.galleys.len(), 2);
        let first = list.hit.galleys[0].rect.center();
        let second = list.hit.galleys[1].rect.center();
        let first_offset = list.source_offset(first).unwrap();
        let second_offset = list.source_offset(second).unwrap();
        assert!(first_offset < second_offset);
        assert!(second_offset >= source.find("- two").unwrap());
    }

    #[test]
    fn unmapped_views_draw_blocks_without_source_hits() {
        let mut view = MarkdownView::new("Hello\n");
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let draw = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        assert!(draw.source_offset(draw.rect.center()).is_none());
        assert!(!draw.task_clicked);
        assert!(draw_in(&ctx, &mut view, &theme, 1, vec![]).is_none());
    }

    #[test]
    fn code_block_hit_maps_rendered_offsets_into_the_source() {
        let source = "```rust\nfn main() {}\n```\n";
        let mut view = MarkdownView::new_mapped(source).wrap_blocks(true);
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let draw = draw_in(&ctx, &mut view, &theme, 0, vec![]).unwrap();
        let galley = &draw.hit.galleys[0];
        let local = galley
            .galley
            .pos_from_cursor(egui::text::CCursor::new(3))
            .center();
        let pointer = galley.rect.min + local.to_vec2();
        let offset = draw.source_offset(pointer).unwrap();
        assert_eq!(offset, source.find("fn main").unwrap() + 3);
    }

    #[cfg(feature = "syntax")]
    #[test]
    fn code_blocks_are_coloured_as_their_language_or_the_default() {
        let mut view =
            MarkdownView::new("```json\n{\"a\": 1}\n```\n\nText.\n\n```\nfn main() {}\n```\n")
                .code_language("rust");
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while view.colouring() && std::time::Instant::now() < deadline {
            view.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        view.poll(&ctx);
        let mut codes = Vec::new();
        view.markdown
            .visit_code(&mut |code| codes.push(code.highlights.clone()));
        assert!(
            codes[0].contains(&(6..7, SyntaxRole::Number)),
            "{:?}",
            codes[0]
        );
        assert!(
            codes[1].contains(&(0..2, SyntaxRole::Keyword)),
            "{:?}",
            codes[1]
        );
    }
}
