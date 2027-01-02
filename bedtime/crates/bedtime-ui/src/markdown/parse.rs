//! Markdown as blocks to draw: headings, paragraphs, lists, quotes (GitHub's
//! `[!NOTE]` callouts too), tables, code and rules, with inline runs. Code
//! blocks remember where their text is in the source, so an analysis of the
//! source (which colours fenced code by its language) colours them.
use crate::theme::SyntaxRole;
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use std::{collections::HashMap, ops::Range};

#[derive(Debug, Default, PartialEq)]
pub struct Markdown {
    pub blocks: Vec<Block>,
}

/// Where each top-level rendered block lives in the original Markdown, plus
/// source mapping for hit testing inside blocks. Only built by
/// [`parse_mapped`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceMap {
    /// Top-level source segments in order, partitioning the whole source.
    /// Segments with `block: None` are gaps (blank lines, HTML comments, link
    /// definitions) that have no rendered block.
    pub segments: Vec<SourceSegment>,
    block_sources: Vec<BlockSource>,
    runs: Vec<RunSource>,
    tasks: Vec<usize>,
}

/// One top-level piece of the source: a rendered block, or a gap with no
/// rendered block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSegment {
    /// Byte range in the original source, aligned to whole original lines.
    pub range: Range<usize>,
    /// Index into [`Markdown::blocks`], or `None` for a gap.
    pub block: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct BlockSource {
    range: Range<usize>,
    runs: Range<usize>,
    tasks: Range<usize>,
}

/// Source mapping for one rendered run, in pieces because a run can merge
/// adjacent events (and a soft break rewrites the source newline).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RunSource {
    pieces: Vec<RunPiece>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RunPiece {
    /// Byte offset in the rendered run's text.
    pub(crate) at: usize,
    /// Length of this piece in the rendered run's text.
    pub(crate) len: usize,
    /// The source range this piece came from.
    pub(crate) source: Range<usize>,
    /// True when `source` contains exactly this rendered text (so offsets map
    /// one-to-one and land on UTF-8 boundaries).
    pub(crate) exact: bool,
}

impl RunSource {
    pub(crate) fn pieces(&self) -> &[RunPiece] {
        &self.pieces
    }

    /// A source range spanning this run's pieces, for approximate fallback
    /// (image brackets, missing mapping).
    pub(crate) fn fallback_range(&self) -> Option<Range<usize>> {
        let mut pieces = self.pieces.iter();
        let first = pieces.next()?;
        let mut start = first.source.start;
        let mut end = first.source.end;
        for piece in pieces {
            start = start.min(piece.source.start);
            end = end.max(piece.source.end);
        }
        Some(start..end)
    }
}

impl SourceMap {
    /// The source range of rendered top-level block `block`.
    pub fn block_range(&self, block: usize) -> Option<Range<usize>> {
        self.block_sources
            .get(block)
            .map(|source| source.range.clone())
    }

    /// The segment associated with rendered top-level block `block`.
    pub fn block_segment(&self, block: usize) -> Option<&SourceSegment> {
        self.segments
            .iter()
            .find(|segment| segment.block == Some(block))
    }

    /// The segment containing `offset`, if any. At a boundary, the segment
    /// starting at `offset` wins.
    pub fn segment_at(&self, offset: usize) -> Option<&SourceSegment> {
        let index = self
            .segments
            .partition_point(|segment| segment.range.end <= offset);
        self.segments
            .get(index)
            .filter(|segment| segment.range.start <= offset && offset < segment.range.end)
            .or_else(|| {
                self.segments
                    .last()
                    .filter(|segment| segment.range.end == offset)
            })
    }

    pub(crate) fn block_source(
        &self,
        block: usize,
    ) -> Option<(Range<usize>, &[RunSource], &[usize])> {
        let source = self.block_sources.get(block)?;
        let runs = self.runs.get(source.runs.clone()).unwrap_or(&[]);
        let tasks = self.tasks.get(source.tasks.clone()).unwrap_or(&[]);
        Some((source.range.clone(), runs, tasks))
    }
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        text: Vec<Run>,
        /// GitHub's anchor (`#getting-started`), unique in the document.
        anchor: String,
    },
    Paragraph(Vec<Run>),
    Code(Code),
    Quote {
        kind: Option<Callout>,
        blocks: Vec<Block>,
    },
    List {
        /// The first number of an ordered list.
        start: Option<u64>,
        items: Vec<Item>,
    },
    Table {
        alignments: Vec<Alignment>,
        head: Vec<Vec<Run>>,
        rows: Vec<Vec<Vec<Run>>>,
    },
    Rule,
    Html(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callout {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Debug, Default, PartialEq)]
pub struct Item {
    /// A task list item's box.
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Code {
    pub language: String,
    pub text: String,
    /// Where pieces of `text` (from `at`) are in the source.
    pieces: Vec<(usize, Range<usize>)>,
    /// Whether each piece's rendered text is a prefix of its source slice.
    piece_exact: Vec<bool>,
    /// Roles over `text`, once coloured: sorted, disjoint.
    pub highlights: Vec<(Range<usize>, SyntaxRole)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
    /// An image's source; `text` is its description.
    pub image: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    pub image: bool,
}

/// An open container, while its events arrive.
enum Open {
    Quote(Option<Callout>, Vec<Block>),
    List(Option<u64>, Vec<Item>),
    Item(Item),
    Table {
        alignments: Vec<Alignment>,
        head: Vec<Vec<Run>>,
        rows: Vec<Vec<Vec<Run>>>,
        in_head: bool,
    },
}

#[derive(Default)]
struct MapBuilder {
    runs: Vec<RunSource>,
    tasks: Vec<usize>,
    block_ranges: Vec<Option<Range<usize>>>,
    block_runs: Vec<Range<usize>>,
    block_tasks: Vec<Range<usize>>,
    last_run_end: usize,
    last_task_end: usize,
    pending_top: Option<Range<usize>>,
}

impl MapBuilder {
    fn finish(self, source: &str, block_count: usize) -> SourceMap {
        let mut segments = Vec::new();
        let mut block_sources = Vec::with_capacity(block_count);
        let mut last_end = 0;
        for index in 0..block_count {
            let range = match self.block_ranges.get(index).cloned().flatten() {
                Some(raw) => {
                    let start = line_start(source, raw.start)
                        .max(last_end)
                        .min(source.len());
                    let end = line_end(source, raw.end).max(start).min(source.len());
                    let (start, end) = trim_trailing_blank_lines(source, start, end);
                    let start = start.max(last_end).min(source.len());
                    let end = end.max(start).min(source.len());
                    start..end
                }
                None => last_end..last_end,
            };
            if range.start > last_end {
                segments.push(SourceSegment {
                    range: last_end..range.start,
                    block: None,
                });
            }
            segments.push(SourceSegment {
                range: range.clone(),
                block: Some(index),
            });
            last_end = range.end;
            let runs = self.block_runs.get(index).cloned().unwrap_or(0..0);
            let runs_start = runs.start.min(self.runs.len());
            let runs_end = runs.end.max(runs_start).min(self.runs.len());
            let tasks = self.block_tasks.get(index).cloned().unwrap_or(0..0);
            let tasks_start = tasks.start.min(self.tasks.len());
            let tasks_end = tasks.end.max(tasks_start).min(self.tasks.len());
            block_sources.push(BlockSource {
                range,
                runs: runs_start..runs_end,
                tasks: tasks_start..tasks_end,
            });
        }
        if last_end < source.len() {
            segments.push(SourceSegment {
                range: last_end..source.len(),
                block: None,
            });
        }
        SourceMap {
            segments,
            block_sources,
            runs: self.runs,
            tasks: self.tasks,
        }
    }
}

fn line_start(source: &str, offset: usize) -> usize {
    let offset = offset.min(source.len());
    source[..offset].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(source: &str, offset: usize) -> usize {
    let offset = offset.min(source.len());
    if offset == 0 || source.as_bytes().get(offset - 1) == Some(&b'\n') {
        offset
    } else if let Some(newline) = source[offset..].find('\n') {
        offset + newline + 1
    } else {
        source.len()
    }
}

fn trim_trailing_blank_lines(source: &str, start: usize, mut end: usize) -> (usize, usize) {
    while end > start {
        let content_end = if source.as_bytes().get(end - 1) == Some(&b'\n') {
            end - 1
        } else {
            end
        };
        let line = source[..content_end].rfind('\n').map_or(start, |i| i + 1);
        let line = line.max(start);
        if source[line..content_end].trim().is_empty() {
            end = line;
        } else {
            break;
        }
    }
    (start, end)
}

fn push_run_piece(pieces: &mut Vec<RunPiece>, piece: RunPiece) {
    if let Some(last) = pieces.last_mut()
        && last.exact
        && piece.exact
        && last.at + last.len == piece.at
        && last.source.end == piece.source.start
    {
        last.len += piece.len;
        last.source.end = piece.source.end;
        return;
    }
    pieces.push(piece);
}

fn make_run_pieces(at: usize, text: &str, range: &Range<usize>, source: &str) -> Vec<RunPiece> {
    let slice = source.get(range.clone()).unwrap_or("");
    if text.is_empty() {
        return vec![RunPiece {
            at,
            len: 0,
            source: range.clone(),
            exact: true,
        }];
    }
    if slice == text {
        return vec![RunPiece {
            at,
            len: text.len(),
            source: range.clone(),
            exact: true,
        }];
    }
    if let Some(found) = slice.find(text) {
        let start = range.start + found;
        return vec![RunPiece {
            at,
            len: text.len(),
            source: start..start + text.len(),
            exact: true,
        }];
    }
    // Align rendered characters with the source, skipping Markdown syntax,
    // escapes and entity bytes. Contiguous exact characters coalesce.
    let mut pieces = Vec::new();
    let mut si = 0;
    let mut ri = 0;
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().copied().enumerate() {
        let len = ch.len_utf8();
        if let Some(found) = slice[si..].find(ch) {
            let start = range.start + si + found;
            push_run_piece(
                &mut pieces,
                RunPiece {
                    at: at + ri,
                    len,
                    source: start..start + len,
                    exact: true,
                },
            );
            si += found + len;
        } else {
            let mut end = slice.len();
            for next in chars.iter().skip(index + 1) {
                if let Some(found) = slice[si..].find(*next) {
                    end = si + found;
                    break;
                }
            }
            let start = range.start + si;
            let end = (range.start + end).max(start);
            push_run_piece(
                &mut pieces,
                RunPiece {
                    at: at + ri,
                    len,
                    source: start..end,
                    exact: false,
                },
            );
        }
        ri += len;
    }
    pieces
}

#[derive(Default)]
struct Builder<'a> {
    source: Option<&'a str>,
    map: Option<MapBuilder>,
    root: Vec<Block>,
    open: Vec<Open>,
    runs: Vec<Run>,
    style: Style,
    link: Option<String>,
    image: Option<String>,
    code: Option<Code>,
    html: Option<String>,
    heading: Option<u8>,
    anchors: HashMap<String, usize>,
}

impl Builder<'_> {
    fn blocks(&mut self) -> &mut Vec<Block> {
        for open in self.open.iter_mut().rev() {
            match open {
                Open::Quote(_, blocks) | Open::Item(Item { blocks, .. }) => return blocks,
                // Lists and tables hold no blocks of their own.
                Open::List(..) | Open::Table { .. } => {}
            }
        }
        &mut self.root
    }

    /// Whether blocks currently go to the document root (not into a quote or
    /// list item).
    fn at_root(&self) -> bool {
        !self
            .open
            .iter()
            .any(|open| matches!(open, Open::Quote(..) | Open::Item(..)))
    }

    fn begin_top(&mut self, range: &Range<usize>) {
        if self.at_root()
            && let Some(map) = &mut self.map
        {
            map.pending_top = Some(range.clone());
        }
    }

    fn push_block(&mut self, block: Block) {
        if self.at_root()
            && let Some(map) = &mut self.map
        {
            let range = map.pending_top.take();
            map.block_ranges.push(range);
            map.block_runs.push(map.last_run_end..map.runs.len());
            map.block_tasks.push(map.last_task_end..map.tasks.len());
            map.last_run_end = map.runs.len();
            map.last_task_end = map.tasks.len();
        }
        self.blocks().push(block);
    }

    fn push(&mut self, block: Block) {
        self.flush();
        self.push_block(block);
    }

    /// A block made directly by one event (a rule, raw HTML, display math).
    fn push_event(&mut self, block: Block, range: &Range<usize>) {
        self.flush();
        self.begin_top(range);
        self.push_block(block);
    }

    /// Text outside a paragraph (a tight list item's) becomes one.
    fn flush(&mut self) {
        if !self.runs.is_empty() {
            let runs = std::mem::take(&mut self.runs);
            self.push_block(Block::Paragraph(runs));
        }
    }

    fn clear_runs(&mut self) {
        if self.runs.is_empty() {
            return;
        }
        if let Some(map) = &mut self.map {
            let count = self.runs.len();
            let len = map.runs.len().saturating_sub(count);
            map.runs.truncate(len);
        }
        self.runs.clear();
    }

    fn record_run_piece(&mut self, at: usize, text: &str, range: &Range<usize>, new_run: bool) {
        let Some(source) = self.source else {
            return;
        };
        let Some(map) = &mut self.map else {
            return;
        };
        let pieces = make_run_pieces(at, text, range, source);
        if new_run || map.runs.is_empty() {
            map.runs.push(RunSource { pieces });
        } else if let Some(last) = map.runs.last_mut() {
            last.pieces.extend(pieces);
        }
    }

    fn run(&mut self, text: &str, style: Style, range: &Range<usize>) {
        // Neighbours alike in style and link join, so wrapping sees words.
        let merge = self.runs.last().is_some_and(|last| {
            last.style == style && last.link == self.link && last.image == self.image
        });
        if merge {
            let at = {
                let last = self.runs.last_mut().unwrap();
                let at = last.text.len();
                last.text.push_str(text);
                at
            };
            self.record_run_piece(at, text, range, false);
            return;
        }
        self.runs.push(Run {
            text: text.into(),
            style,
            link: self.link.clone(),
            image: self.image.clone(),
        });
        self.record_run_piece(0, text, range, true);
    }

    fn anchor(&mut self, runs: &[Run]) -> String {
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        let base = slug(&text);
        let count = self.anchors.entry(base.clone()).or_insert(0);
        let anchor = match *count {
            0 => base,
            n => format!("{base}-{n}"),
        };
        *count += 1;
        anchor
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        if let Some(code) = &mut self.code {
            match event {
                Event::Text(text) => {
                    let at = code.text.len();
                    if self.map.is_some() {
                        let exact = self.source.is_none_or(|source| {
                            source
                                .get(range.clone())
                                .is_some_and(|slice| slice.starts_with(text.as_ref()))
                        });
                        code.piece_exact.push(exact);
                    }
                    code.pieces.push((at, range));
                    code.text.push_str(&text);
                }
                Event::End(TagEnd::CodeBlock) => {
                    let mut code = self.code.take().unwrap();
                    let trimmed = code.text.trim_end_matches('\n').len();
                    code.text.truncate(trimmed);
                    self.push(Block::Code(code));
                }
                _ => {}
            }
            return;
        }
        if let Some(html) = &mut self.html {
            match event {
                Event::Html(text) | Event::Text(text) => html.push_str(&text),
                Event::End(TagEnd::HtmlBlock) => {
                    let html = self.html.take().unwrap();
                    let html = html.trim_end();
                    // Comments are for whoever edits the file.
                    if html.starts_with("<!--") && html.ends_with("-->") {
                        if self.at_root()
                            && let Some(map) = &mut self.map
                        {
                            map.pending_top = None;
                        }
                    } else {
                        self.push(Block::Html(html.into()));
                    }
                }
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag, &range),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.run(&text, self.style, &range),
            Event::Code(text) | Event::InlineMath(text) => self.run(
                &text,
                Style {
                    code: true,
                    ..self.style
                },
                &range,
            ),
            Event::DisplayMath(text) => self.push_event(
                Block::Code(Code {
                    language: "math".into(),
                    text: text.trim().into(),
                    ..Default::default()
                }),
                &range,
            ),
            Event::InlineHtml(html) => {
                if html.trim_start_matches('<').trim_start().starts_with("br") {
                    self.run("\n", self.style, &range);
                }
            }
            Event::Html(text) => self.push_event(Block::Html(text.trim_end().into()), &range),
            Event::FootnoteReference(name) => self.run(&format!("[{name}]"), self.style, &range),
            Event::SoftBreak => self.run(" ", self.style, &range),
            Event::HardBreak => self.run("\n", self.style, &range),
            Event::Rule => self.push_event(Block::Rule, &range),
            Event::TaskListMarker(checked) => {
                if let Some(Open::Item(item)) = self.open.last_mut() {
                    item.checked = Some(checked);
                    if let Some(map) = &mut self.map {
                        map.tasks.push(range.start);
                    }
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: &Range<usize>) {
        match tag {
            Tag::Paragraph => {
                self.flush();
                self.begin_top(range);
            }
            Tag::Heading { level, .. } => {
                self.flush();
                self.begin_top(range);
                self.heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.begin_top(range);
                let kind = kind.map(|kind| match kind {
                    BlockQuoteKind::Note => Callout::Note,
                    BlockQuoteKind::Tip => Callout::Tip,
                    BlockQuoteKind::Important => Callout::Important,
                    BlockQuoteKind::Warning => Callout::Warning,
                    BlockQuoteKind::Caution => Callout::Caution,
                });
                self.open.push(Open::Quote(kind, Vec::new()));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.begin_top(range);
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split([' ', ',', '{']).next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some(Code {
                    language,
                    ..Default::default()
                });
            }
            Tag::HtmlBlock => {
                self.flush();
                self.begin_top(range);
                self.html = Some(String::new());
            }
            Tag::List(start) => {
                self.flush();
                self.begin_top(range);
                self.open.push(Open::List(start, Vec::new()));
            }
            Tag::Item => self.open.push(Open::Item(Item::default())),
            Tag::Table(alignments) => {
                self.flush();
                self.begin_top(range);
                self.open.push(Open::Table {
                    alignments,
                    head: Vec::new(),
                    rows: Vec::new(),
                    in_head: false,
                });
            }
            Tag::TableHead => {
                if let Some(Open::Table { in_head, .. }) = self.open.last_mut() {
                    *in_head = true;
                }
            }
            Tag::TableRow => {
                if let Some(Open::Table { rows, .. }) = self.open.last_mut() {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => self.clear_runs(),
            Tag::Emphasis => self.style.emphasis = true,
            Tag::Strong => self.style.strong = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => self.link = Some(dest_url.into_string()),
            Tag::Image { dest_url, .. } => {
                self.style.image = true;
                self.image = Some(dest_url.into_string());
                // An image with no description still shows.
                self.run("", self.style, range);
            }
            Tag::FootnoteDefinition(name) => {
                self.flush();
                self.begin_top(range);
                self.run(&format!("[{name}] "), self.style, range);
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::FootnoteDefinition => self.flush(),
            TagEnd::Heading(_) => {
                let text = std::mem::take(&mut self.runs);
                let anchor = self.anchor(&text);
                let level = self.heading.take().unwrap_or(1);
                self.push(Block::Heading {
                    level,
                    text,
                    anchor,
                });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some(Open::Quote(kind, blocks)) = self.open.pop() {
                    self.push(Block::Quote { kind, blocks });
                }
            }
            TagEnd::Item => {
                self.flush();
                let item = match self.open.pop() {
                    Some(Open::Item(item)) => item,
                    _ => return,
                };
                if let Some(Open::List(_, items)) = self.open.last_mut() {
                    items.push(item);
                }
            }
            TagEnd::List(_) => {
                if let Some(Open::List(start, items)) = self.open.pop() {
                    self.push(Block::List { start, items });
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.runs);
                if let Some(Open::Table {
                    head,
                    rows,
                    in_head,
                    ..
                }) = self.open.last_mut()
                {
                    if *in_head {
                        head.push(cell);
                    } else if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::TableHead => {
                if let Some(Open::Table { in_head, .. }) = self.open.last_mut() {
                    *in_head = false;
                }
            }
            TagEnd::Table => {
                if let Some(Open::Table {
                    alignments,
                    head,
                    rows,
                    ..
                }) = self.open.pop()
                {
                    self.push(Block::Table {
                        alignments,
                        head,
                        rows,
                    });
                }
            }
            TagEnd::Emphasis => self.style.emphasis = false,
            TagEnd::Strong => self.style.strong = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => self.link = None,
            TagEnd::Image => {
                self.style.image = false;
                self.image = None;
            }
            _ => {}
        }
    }
}

/// GitHub's heading anchors: lowercase, spaces to hyphens, most punctuation
/// gone.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

pub fn parse(text: &str) -> Markdown {
    parse_with(text, false).0
}

/// Parse Markdown and record a [`SourceMap`] of where each top-level block and
/// its text came from in `text`. Opt-in: [`parse`] does not build it.
pub fn parse_mapped(text: &str) -> (Markdown, SourceMap) {
    parse_with(text, true)
}

fn parse_with(text: &str, mapped: bool) -> (Markdown, SourceMap) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH;
    let mut builder = Builder {
        source: mapped.then_some(text),
        map: mapped.then(MapBuilder::default),
        ..Default::default()
    };
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        builder.event(event, range);
    }
    // An unclosed container (there shouldn't be one) keeps its text.
    builder.flush();
    let block_count = builder.root.len();
    let Builder {
        root: blocks, map, ..
    } = builder;
    let source_map = map
        .map(|map| map.finish(text, block_count))
        .unwrap_or_default();
    (Markdown { blocks }, source_map)
}

impl Markdown {
    /// Colour code blocks from `spans` over the source they came from
    /// (sorted, disjoint byte ranges, as an analysis of the source gives).
    pub fn colour(&mut self, spans: &[(Range<usize>, SyntaxRole)]) {
        self.visit_code(&mut |code| code.colour(spans));
    }

    /// Each code block, in order.
    pub fn visit_code(&mut self, visit: &mut impl FnMut(&mut Code)) {
        fn walk(blocks: &mut [Block], visit: &mut impl FnMut(&mut Code)) {
            for block in blocks {
                match block {
                    Block::Code(code) => visit(code),
                    Block::Quote { blocks, .. } => walk(blocks, visit),
                    Block::List { items, .. } => {
                        for item in items {
                            walk(&mut item.blocks, visit);
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(&mut self.blocks, visit);
    }
}

impl Code {
    /// Where pieces of `text` came from in the Markdown source.
    pub(crate) fn pieces(&self) -> &[(usize, Range<usize>)] {
        &self.pieces
    }

    /// Whether each piece's rendered text is a prefix of its source slice.
    pub(crate) fn piece_exact(&self) -> &[bool] {
        &self.piece_exact
    }

    /// Colour it from `spans` over the source it came from.
    pub fn colour(&mut self, spans: &[(Range<usize>, SyntaxRole)]) {
        self.highlights.clear();
        for (i, (at, source)) in self.pieces.iter().enumerate() {
            let end = self
                .pieces
                .get(i + 1)
                .map_or(self.text.len(), |(next, _)| *next)
                .min(self.text.len());
            // A piece the parser rewrote (tabs, say) can't be mapped.
            if end.saturating_sub(*at) > source.len() || *at >= end {
                continue;
            }
            let first = spans.partition_point(|(range, _)| range.end <= source.start);
            for (range, role) in spans[first..]
                .iter()
                .take_while(|(range, _)| range.start < source.end)
            {
                let start = range.start.max(source.start) - source.start + at;
                let stop = (range.end.min(source.end) - source.start + at).min(end);
                if start < stop
                    && self.text.is_char_boundary(start)
                    && self.text.is_char_boundary(stop)
                {
                    self.highlights.push((start..stop, *role));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(runs: &[Run]) -> String {
        runs.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn blocks_nest_as_written() {
        let markdown = parse(
            "# Title\n\nSome *very* **bold** `code` and [a link](https://x.org).\n\n\
             - one\n- [x] done\n  - nested\n\n1. first\n2. second\n\n\
             > [!NOTE]\n> Careful.\n\n---\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n",
        );
        let blocks = &markdown.blocks;
        assert!(matches!(&blocks[0], Block::Heading { level: 1, anchor, .. } if anchor == "title"));
        let Block::Paragraph(runs) = &blocks[1] else {
            panic!("{:?}", blocks[1])
        };
        assert_eq!(text(runs), "Some very bold code and a link.");
        assert!(runs.iter().any(|r| r.style.emphasis && r.text == "very"));
        assert!(runs.iter().any(|r| r.style.code && r.text == "code"));
        assert!(
            runs.iter()
                .any(|r| r.link.as_deref() == Some("https://x.org"))
        );
        let Block::List { start: None, items } = &blocks[2] else {
            panic!("{:?}", blocks[2])
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].checked, Some(true));
        assert!(matches!(&items[1].blocks[0], Block::Paragraph(r) if text(r) == "done"));
        assert!(matches!(&items[1].blocks[1], Block::List { .. }));
        assert!(matches!(&blocks[3], Block::List { start: Some(1), items } if items.len() == 2));
        assert!(
            matches!(&blocks[4], Block::Quote { kind: Some(Callout::Note), blocks } if blocks.len() == 1)
        );
        assert_eq!(blocks[5], Block::Rule);
        let Block::Table {
            alignments,
            head,
            rows,
        } = &blocks[6]
        else {
            panic!("{:?}", blocks[6])
        };
        assert_eq!(alignments, &[Alignment::None, Alignment::Right]);
        assert_eq!(text(&head[1]), "b");
        assert_eq!(text(&rows[0][1]), "2");
    }

    #[test]
    fn images_keep_their_source_and_link() {
        let markdown =
            parse("See ![a *logo*](img/logo.png) and [![](badge.svg)](https://ci.org).\n");
        let Block::Paragraph(runs) = &markdown.blocks[0] else {
            panic!("{:?}", markdown.blocks[0])
        };
        let images: Vec<_> = runs.iter().filter(|run| run.image.is_some()).collect();
        assert_eq!(images.len(), 3, "{runs:?}");
        assert_eq!(images[0].image.as_deref(), Some("img/logo.png"));
        assert_eq!(images[0].text, "a ");
        assert!(images[1].style.emphasis && images[1].text == "logo");
        assert_eq!(images[2].image.as_deref(), Some("badge.svg"));
        assert_eq!(images[2].text, "");
        assert_eq!(images[2].link.as_deref(), Some("https://ci.org"));
    }

    #[test]
    fn code_knows_where_it_came_from() {
        let source = "Intro\n\n> ```rust\n> fn main() {}\n> let x = 1;\n> ```\n";
        let markdown = parse(source);
        let Block::Quote { blocks, .. } = &markdown.blocks[1] else {
            panic!()
        };
        let Block::Code(code) = &blocks[0] else {
            panic!()
        };
        assert_eq!(code.language, "rust");
        assert_eq!(code.text, "fn main() {}\nlet x = 1;");
        for (at, range) in &code.pieces {
            let piece = &source[range.clone()];
            assert!(
                code.text[*at..].starts_with(piece.trim_end_matches('\n')),
                "{piece:?}"
            );
        }
    }

    #[test]
    fn anchors_are_githubs_and_unique() {
        let markdown = parse("## Getting Started!\n\n## Getting started\n");
        let anchors: Vec<_> = markdown
            .blocks
            .iter()
            .map(|b| match b {
                Block::Heading { anchor, .. } => anchor.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(anchors, ["getting-started", "getting-started-1"]);
    }

    #[test]
    fn comments_are_hidden_and_html_kept() {
        let markdown = parse("<!-- note -->\n\n<div>hi</div>\n");
        assert_eq!(markdown.blocks, [Block::Html("<div>hi</div>".into())]);
    }

    fn collect_runs<'a>(blocks: &'a [Block], out: &mut Vec<&'a Run>) {
        for block in blocks {
            match block {
                Block::Heading { text, .. } => out.extend(text.iter()),
                Block::Paragraph(text) => out.extend(text.iter()),
                Block::Quote { blocks, .. } => collect_runs(blocks, out),
                Block::List { items, .. } => {
                    for item in items {
                        collect_runs(&item.blocks, out);
                    }
                }
                Block::Table { head, rows, .. } => {
                    for cell in head {
                        out.extend(cell.iter());
                    }
                    for row in rows {
                        for cell in row {
                            out.extend(cell.iter());
                        }
                    }
                }
                Block::Code(_) | Block::Rule | Block::Html(_) => {}
            }
        }
    }

    #[test]
    fn mapping_partitions_source_with_gaps_and_original_lines() {
        let source = "# Title\n\nSome *very* [link](u) text.\n\n- [x] done\n  - nested\n- two\n\n> quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n<!-- note -->\n\n<div>hi</div>\n\n```rust\nfn main() {}\n```\n\n    indented\n\nSetext\n======\n\n[ref]: https://x.org\n\nParagraph with\nline two\n";
        let (markdown, map) = parse_mapped(source);
        let map = &map;
        let mut cursor = 0;
        for segment in &map.segments {
            assert_eq!(segment.range.start, cursor, "{segment:?}");
            assert!(segment.range.start <= segment.range.end, "{segment:?}");
            if let Some(block) = segment.block {
                assert!(block < markdown.blocks.len());
                assert_eq!(map.block_range(block), Some(segment.range.clone()));
                assert_eq!(map.block_segment(block), Some(segment));
            }
            cursor = segment.range.end;
        }
        assert_eq!(cursor, source.len());
        assert_eq!(
            markdown.blocks.len(),
            map.segments
                .iter()
                .filter(|segment| segment.block.is_some())
                .count()
        );
        assert_eq!(map.segment_at(0).unwrap().block, Some(0));

        let block_slice = |prefix: &str| {
            let segment = map
                .segments
                .iter()
                .find(|segment| {
                    segment.block.is_some() && source[segment.range.clone()].starts_with(prefix)
                })
                .unwrap_or_else(|| panic!("no block starting with {prefix:?}"));
            &source[segment.range.clone()]
        };
        assert_eq!(block_slice("# Title"), "# Title\n");
        assert_eq!(block_slice("- [x] done"), "- [x] done\n  - nested\n- two\n");
        assert_eq!(block_slice("> quote"), "> quote\n");
        assert_eq!(
            block_slice("| a | b |"),
            "| a | b |\n|---|---|\n| 1 | 2 |\n"
        );
        assert_eq!(block_slice("---"), "---\n");
        assert_eq!(block_slice("```rust"), "```rust\nfn main() {}\n```\n");
        assert_eq!(block_slice("    indented"), "    indented\n");
        assert_eq!(block_slice("Setext"), "Setext\n======\n");

        // Blank lines, comments and link definitions stay in the sequence as
        // gaps instead of being hidden.
        let gaps: Vec<_> = map
            .segments
            .iter()
            .filter(|segment| segment.block.is_none())
            .map(|segment| &source[segment.range.clone()])
            .collect();
        assert!(
            gaps.iter().any(|gap| gap.contains("<!-- note -->")),
            "{gaps:?}"
        );
        assert!(gaps.iter().any(|gap| gap.contains("[ref]:")), "{gaps:?}");
        assert!(gaps.iter().any(|gap| *gap == "\n"), "{gaps:?}");
        // The list does not swallow the blank line after it.
        assert!(
            map.segments
                .iter()
                .any(|segment| segment.block.is_none() && &source[segment.range.clone()] == "\n")
        );

        // Run source ranges align with the final runs, in traversal order.
        let mut runs = Vec::new();
        collect_runs(&markdown.blocks, &mut runs);
        assert_eq!(runs.len(), map.runs.len());
        for (run, run_source) in runs.iter().zip(&map.runs) {
            let mut last_end = 0;
            for piece in run_source.pieces() {
                assert!(piece.at + piece.len <= run.text.len(), "{run:?} {piece:?}");
                assert!(piece.at >= last_end || piece.len == 0, "{run:?} {piece:?}");
                last_end = piece.at + piece.len;
                if piece.exact {
                    assert_eq!(
                        &source[piece.source.clone()],
                        &run.text[piece.at..piece.at + piece.len],
                        "{run:?} {piece:?}"
                    );
                }
            }
        }
        let mut run_cursor = 0;
        for (index, block) in map.block_sources.iter().enumerate() {
            assert_eq!(block.runs.start, run_cursor, "block {index}");
            run_cursor = block.runs.end;
        }
        assert_eq!(run_cursor, map.runs.len());
        assert_eq!(map.tasks, vec![source.find("[x]").unwrap()]);
    }

    #[test]
    fn mapping_keeps_inline_pieces_and_task_markers() {
        let source = "See *a* `code` and ![logo](img.png).\n\n- [ ] one\n  - [x] two\n";
        let (markdown, map) = parse_mapped(source);
        let map = &map;
        assert_eq!(
            map.tasks,
            vec![source.find("[ ]").unwrap(), source.find("[x]").unwrap()]
        );
        let mut runs = Vec::new();
        collect_runs(&markdown.blocks, &mut runs);
        assert_eq!(runs.len(), map.runs.len());
        let source_of = |run: &Run| {
            let index = runs
                .iter()
                .position(|other| std::ptr::eq(*other, run))
                .unwrap();
            &map.runs[index]
        };
        let emphasis = runs.iter().find(|run| run.style.emphasis).unwrap();
        let piece = &source_of(emphasis).pieces()[0];
        assert!(piece.exact);
        assert_eq!(&source[piece.source.clone()], "a");
        let code = runs.iter().find(|run| run.style.code).unwrap();
        let piece = &source_of(code).pieces()[0];
        assert!(piece.exact);
        assert_eq!(&source[piece.source.clone()], "code");
        let image = runs.iter().find(|run| run.image.is_some()).unwrap();
        let range = source_of(image).fallback_range().unwrap();
        assert_eq!(&source[range], "![logo](img.png)");
        // A soft break maps its rendered space back to the newline.
        let (soft, map) = parse_mapped("one\ntwo\n");
        let map = &map;
        let mut runs = Vec::new();
        collect_runs(&soft.blocks, &mut runs);
        assert_eq!(runs.len(), map.runs.len());
        let pieces: Vec<_> = map.runs[0]
            .pieces()
            .iter()
            .map(|piece| (piece.at, piece.source.clone(), piece.exact))
            .collect();
        assert_eq!(pieces[0], (0, 0..3, true));
        assert_eq!(pieces[1], (3, 3..4, false));
        assert_eq!(pieces[2], (4, 4..7, true));
    }

    #[test]
    fn mapped_empty_source_has_no_segments() {
        let (markdown, map) = parse_mapped("");
        assert!(markdown.blocks.is_empty());
        assert!(map.segments.is_empty());
    }

    #[test]
    fn mapping_handles_math_footnotes_breaks_and_transforms() {
        let source =
            "A &amp; B \\* C  \nnext\n\n$$\nx = 1\n$$\n\nFootnote[^1].\n\n[^1]: Note *one*.\n";
        let (markdown, map) = parse_mapped(source);
        let map = &map;
        let mut cursor = 0;
        for segment in &map.segments {
            assert_eq!(segment.range.start, cursor, "{segment:?}");
            cursor = segment.range.end;
        }
        assert_eq!(cursor, source.len());
        let mut runs = Vec::new();
        collect_runs(&markdown.blocks, &mut runs);
        assert_eq!(runs.len(), map.runs.len());
        for (run, source_run) in runs.iter().zip(&map.runs) {
            for piece in source_run.pieces() {
                assert!(piece.at + piece.len <= run.text.len(), "{run:?} {piece:?}");
                assert!(source.is_char_boundary(piece.source.start));
                assert!(source.is_char_boundary(piece.source.end));
                if piece.exact {
                    assert_eq!(
                        &source[piece.source.clone()],
                        &run.text[piece.at..piece.at + piece.len],
                        "{run:?} {piece:?}"
                    );
                }
            }
        }
        let (run, run_source) = runs
            .iter()
            .zip(&map.runs)
            .find(|(run, _)| run.text.contains('B'))
            .unwrap();
        let byte = run.text.find('B').unwrap();
        let piece = run_source
            .pieces()
            .iter()
            .find(|piece| piece.at <= byte && byte < piece.at + piece.len)
            .unwrap();
        assert!(piece.exact);
        assert_eq!(
            source.as_bytes()[piece.source.start + (byte - piece.at)],
            b'B'
        );
        let math = map
            .segments
            .iter()
            .find(|segment| {
                segment.block.is_some() && source[segment.range.clone()].starts_with("$$")
            })
            .unwrap();
        assert_eq!(&source[math.range.clone()], "$$\nx = 1\n$$\n");
        let footnote = map
            .segments
            .iter()
            .find(|segment| {
                segment.block.is_some() && source[segment.range.clone()].starts_with("[^1]:")
            })
            .unwrap();
        assert_eq!(&source[footnote.range.clone()], "[^1]: Note *one*.\n");
    }
}
