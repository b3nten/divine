//! Pure Markdown editing commands for a live Markdown editor on a shared
//! `TextBuffer`.
//!
//! [`apply`] takes the current source and the selection (`anchor`/`head`, UTF-8
//! byte offsets; either end may be the active one) and returns the single
//! replacement [`Change`] to make, with the selection in post-change offsets.
//! It returns `None` when the command does not apply or changes nothing;
//! ordinary Enter and Backspace return `None` so the text input handles them.
//!
//! Line endings (`\n`, `\r\n`, `\r`) and existing indentation, blockquote
//! prefixes and list marker separators are preserved. Inline formatting
//! toggles off when the selection/caret is already in a span, and inserts
//! markers otherwise; caret-only toggles format the token at the caret or
//! insert an empty marker pair. Block commands apply to every selected line.

use std::ops::Range;

#[path = "commands/table.rs"]
mod table;
pub(crate) use table::grid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Bold,
    Italic,
    Strike,
    InlineCode,
    /// ATX heading level 1–6; 0 removes a heading (paragraph).
    Heading(u8),
    Bullet,
    Ordered,
    Task,
    Quote,
    Fence,
    Link,
    Image,
    Rule,
    Table,
    ToggleTask,
    AddRow,
    RemoveRow,
    AddColumn,
    RemoveColumn,
    AlignLeft,
    AlignRight,
    AlignCenter,
    NextCell,
    PreviousCell,
    Enter,
    HardBreak,
    Indent,
    Outdent,
    Backspace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub anchor: usize,
    pub head: usize,
}

const INDENT_UNIT: &str = "  ";

pub(crate) fn apply(source: &str, anchor: usize, head: usize, command: Command) -> Option<Change> {
    let anchor = clamp_boundary(source, anchor);
    let head = clamp_boundary(source, head);
    match command {
        Command::Bold => inline_marker(source, anchor, head, MarkerKind::Bold),
        Command::Italic => inline_marker(source, anchor, head, MarkerKind::Italic),
        Command::Strike => inline_marker(source, anchor, head, MarkerKind::Strike),
        Command::InlineCode => inline_code(source, anchor, head),
        Command::Heading(level) => heading(source, anchor, head, level),
        Command::Bullet => list_bullet(source, anchor, head),
        Command::Ordered => list_ordered(source, anchor, head),
        Command::Task => list_task(source, anchor, head),
        Command::Quote => quote(source, anchor, head),
        Command::Fence => fence(source, anchor, head),
        Command::Link => link(source, anchor, head, false),
        Command::Image => link(source, anchor, head, true),
        Command::Rule => rule(source, anchor, head),
        Command::Table => table::table(source, anchor, head),
        Command::ToggleTask => toggle_task(source, anchor, head),
        Command::AddRow => table::add_row(source, anchor, head),
        Command::RemoveRow => table::remove_row(source, anchor, head),
        Command::AddColumn => table::add_column(source, anchor, head),
        Command::RemoveColumn => table::remove_column(source, anchor, head),
        Command::AlignLeft => table::align_left(source, anchor, head),
        Command::AlignRight => table::align_right(source, anchor, head),
        Command::AlignCenter => table::align_center(source, anchor, head),
        Command::NextCell => table::next_cell(source, anchor, head),
        Command::PreviousCell => table::prev_cell(source, anchor, head),
        Command::Enter => enter(source, anchor, head),
        Command::HardBreak => hard_break(source, anchor, head),
        Command::Indent => indent(source, anchor, head, false),
        Command::Outdent => indent(source, anchor, head, true),
        Command::Backspace => backspace(source, anchor, head),
    }
}

fn clamp_boundary(source: &str, pos: usize) -> usize {
    let mut pos = pos.min(source.len());
    while pos > 0 && !source.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn normalize(anchor: usize, head: usize) -> (usize, usize, bool) {
    (anchor.min(head), anchor.max(head), anchor <= head)
}

fn selection(start: usize, end: usize, forward: bool) -> (usize, usize) {
    if forward { (start, end) } else { (end, start) }
}

fn shift(pos: usize, delta: isize) -> usize {
    (pos as isize + delta) as usize
}

// ---------------------------------------------------------------------------
// Lines and prefixes

#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    content_end: usize,
    end: usize,
}

fn lines(source: &str) -> Vec<Line> {
    let bytes = source.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                let content_end = i;
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                lines.push(Line {
                    start,
                    content_end,
                    end: i,
                });
                start = i;
            }
            b'\n' => {
                let content_end = i;
                i += 1;
                lines.push(Line {
                    start,
                    content_end,
                    end: i,
                });
                start = i;
            }
            _ => i += 1,
        }
    }
    lines.push(Line {
        start,
        content_end: bytes.len(),
        end: bytes.len(),
    });
    lines
}

fn line_of(lines: &[Line], pos: usize) -> usize {
    let mut lo = 0;
    let mut hi = lines.len();
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if lines[mid].start <= pos {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

fn selected_line_range(lines: &[Line], anchor: usize, head: usize) -> (usize, usize) {
    let (start, end, _) = normalize(anchor, head);
    let first = line_of(lines, start);
    let mut last = line_of(lines, end);
    if end > start && lines[last].start == end && last > first {
        last -= 1;
    }
    (first, last)
}

fn preferred_eol<'a>(source: &'a str, lines: &[Line], line_idx: usize) -> &'a str {
    let line = lines[line_idx];
    if line.end > line.content_end {
        return &source[line.content_end..line.end];
    }
    for line in lines {
        if line.end > line.content_end {
            return &source[line.content_end..line.end];
        }
    }
    "\n"
}

fn line_content(source: &str, line: Line) -> &str {
    &source[line.start..line.content_end]
}

/// Split a line into whitespace before a blockquote, quote markers, indentation
/// and the rest. For an unquoted line, leading whitespace is `indent`.
struct Prefix<'a> {
    lead: &'a str,
    quote: &'a str,
    indent: &'a str,
    rest: &'a str,
    quote_levels: usize,
}

fn split_prefix(line: &str) -> Prefix<'_> {
    let bytes = line.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    let leading = &line[..pos];
    if pos < bytes.len() && bytes[pos] == b'>' {
        let mut qpos = pos;
        let mut levels = 0;
        while qpos < bytes.len() && bytes[qpos] == b'>' {
            qpos += 1;
            levels += 1;
            if qpos < bytes.len() && matches!(bytes[qpos], b' ' | b'\t') {
                qpos += 1;
            }
        }
        let quote = &line[pos..qpos];
        let mut ipos = qpos;
        while ipos < bytes.len() && matches!(bytes[ipos], b' ' | b'\t') {
            ipos += 1;
        }
        Prefix {
            lead: leading,
            quote,
            indent: &line[qpos..ipos],
            rest: &line[ipos..],
            quote_levels: levels,
        }
    } else {
        Prefix {
            lead: "",
            quote: "",
            indent: leading,
            rest: &line[pos..],
            quote_levels: 0,
        }
    }
}

fn strip_quote_level(quote: &str) -> &str {
    let Some(rest) = quote.strip_prefix('>') else {
        return quote;
    };
    if let Some(rest) = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('\t')) {
        rest
    } else {
        rest
    }
}

fn remove_indent_unit(indent: &str) -> &str {
    if let Some(rest) = indent.strip_prefix('\t') {
        return rest;
    }
    let spaces = indent.bytes().take_while(|&b| b == b' ').count();
    if spaces == 0 {
        indent
    } else {
        &indent[spaces.min(INDENT_UNIT.len())..]
    }
}

fn common_affixes(old: &str, new: &str) -> (usize, usize) {
    let mut prefix = 0;
    for (a, b) in old.chars().zip(new.chars()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    let old_tail = &old[prefix..];
    let new_tail = &new[prefix..];
    let mut old_end = old_tail.len();
    let mut new_end = new_tail.len();
    let mut suffix = 0;
    while old_end > 0 && new_end > 0 {
        let Some(a) = old_tail[..old_end].chars().next_back() else {
            break;
        };
        let Some(b) = new_tail[..new_end].chars().next_back() else {
            break;
        };
        if a != b {
            break;
        }
        old_end -= a.len_utf8();
        new_end -= b.len_utf8();
        suffix += a.len_utf8();
    }
    (prefix, suffix)
}

/// Replace the content (not the final line ending) of lines `first..=last`,
/// preserving each line's own terminator between them, and map the selection
/// through each line's diff.
fn build_line_replacement(
    source: &str,
    lines: &[Line],
    first: usize,
    last: usize,
    new_contents: &[String],
) -> (Range<usize>, String, Vec<usize>) {
    let range = lines[first].start..lines[last].content_end;
    let mut text = String::new();
    let mut starts = Vec::with_capacity(new_contents.len());
    for (idx, new_content) in new_contents.iter().enumerate() {
        starts.push(text.len());
        text.push_str(new_content);
        if idx + 1 < new_contents.len() {
            let old_idx = first + idx;
            if old_idx <= last {
                let line = lines[old_idx];
                if line.end > line.content_end {
                    text.push_str(&source[line.content_end..line.end]);
                } else {
                    text.push_str(preferred_eol(source, lines, old_idx));
                }
            } else {
                text.push_str(preferred_eol(source, lines, last));
            }
        }
    }
    (range, text, starts)
}

fn replace_lines(
    source: &str,
    lines: &[Line],
    first: usize,
    last: usize,
    new_contents: &[String],
    anchor: usize,
    head: usize,
) -> Option<Change> {
    let (range, text, starts) = build_line_replacement(source, lines, first, last, new_contents);
    if source[range.clone()] == text {
        return None;
    }
    let delta = text.len() as isize - range.len() as isize;
    let map = |pos: usize| -> usize {
        if pos < range.start {
            return pos;
        }
        if pos > range.end {
            return shift(pos, delta);
        }
        if pos == range.end {
            return range.start + text.len();
        }
        let mut lo = first;
        let mut hi = last + 1;
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if lines[mid].start <= pos {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let line = lines[lo];
        let new_start = range.start + starts[lo - first];
        let new_content = &new_contents[lo - first];
        if pos <= line.content_end {
            let old_content = line_content(source, line);
            let (cp, cs) = common_affixes(old_content, new_content);
            let old_len = old_content.len();
            let new_len = new_content.len();
            let offset = pos - line.start;
            let mapped = if offset < cp {
                offset
            } else if offset >= old_len - cs {
                shift(offset, new_len as isize - old_len as isize)
            } else {
                cp
            };
            new_start + mapped.min(new_len)
        } else {
            new_start + new_content.len() + (pos - line.content_end)
        }
    };
    let new_anchor = map(anchor);
    let new_head = map(head);
    Some(Change {
        range,
        text,
        anchor: new_anchor,
        head: new_head,
    })
}

// ---------------------------------------------------------------------------
// Inline formatting

fn run_before(source: &str, pos: usize, ch: u8) -> usize {
    let bytes = source.as_bytes();
    let mut i = pos;
    while i > 0 && bytes[i - 1] == ch {
        i -= 1;
    }
    pos - i
}

fn run_after(source: &str, pos: usize, ch: u8) -> usize {
    let bytes = source.as_bytes();
    let mut i = pos;
    while i < bytes.len() && bytes[i] == ch {
        i += 1;
    }
    i - pos
}

fn is_token_char(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c,
            '*' | '~' | '`' | '[' | ']' | '(' | ')' | '!' | '|' | '<' | '>'
        )
}

fn token_at(source: &str, pos: usize) -> Option<(usize, usize)> {
    let mut start = pos;
    while let Some(c) = source[..start].chars().next_back() {
        if is_token_char(c) {
            start -= c.len_utf8();
        } else {
            break;
        }
    }
    let mut end = pos;
    while let Some(c) = source[end..].chars().next() {
        if is_token_char(c) {
            end += c.len_utf8();
        } else {
            break;
        }
    }
    if start == end {
        None
    } else {
        Some((start, end))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkerKind {
    Bold,
    Italic,
    Strike,
}

impl MarkerKind {
    fn marker(self) -> &'static str {
        match self {
            MarkerKind::Bold => "**",
            MarkerKind::Italic => "*",
            MarkerKind::Strike => "~~",
        }
    }

    fn char(self) -> u8 {
        match self {
            MarkerKind::Strike => b'~',
            MarkerKind::Bold | MarkerKind::Italic => b'*',
        }
    }

    fn len(self) -> usize {
        match self {
            MarkerKind::Italic => 1,
            MarkerKind::Bold | MarkerKind::Strike => 2,
        }
    }

    fn eligible(self, run: usize) -> bool {
        match self {
            MarkerKind::Italic => run % 2 == 1,
            MarkerKind::Bold | MarkerKind::Strike => run >= 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct MarkerSpan {
    open_start: usize,
    open_end: usize,
    content_start: usize,
    content_end: usize,
    close_start: usize,
    close_end: usize,
}

#[derive(Clone, Copy, Debug)]
struct CodeSpan {
    open_start: usize,
    close_end: usize,
    inner_start: usize,
    inner_end: usize,
}

fn code_spans(line: &str, line_start: usize) -> Vec<CodeSpan> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let run = i - start;
            let content_start_rel = i;
            let mut j = i;
            let mut found = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let cs = j;
                    while j < bytes.len() && bytes[j] == b'`' {
                        j += 1;
                    }
                    if j - cs == run {
                        found = Some((cs, j));
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            if let Some((cs, ce)) = found {
                let raw = &line[content_start_rel..cs];
                let (mut inner_start_rel, mut inner_end_rel) = (content_start_rel, cs);
                if raw.len() >= 2
                    && raw.starts_with(' ')
                    && raw.ends_with(' ')
                    && raw.chars().any(|c| c != ' ')
                {
                    inner_start_rel += 1;
                    inner_end_rel -= 1;
                }
                spans.push(CodeSpan {
                    open_start: line_start + start,
                    close_end: line_start + ce,
                    inner_start: line_start + inner_start_rel,
                    inner_end: line_start + inner_end_rel,
                });
                i = ce;
            }
        } else {
            i += 1;
        }
    }
    spans
}

fn marker_spans(line: &str, line_start: usize, kind: MarkerKind) -> Vec<MarkerSpan> {
    let ch = kind.char();
    let bytes = line.as_bytes();
    let code = code_spans(line, line_start);
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == ch {
            let start = i;
            while i < bytes.len() && bytes[i] == ch {
                i += 1;
            }
            let abs_start = line_start + start;
            let abs_end = line_start + i;
            let in_code = code
                .iter()
                .any(|s| abs_start >= s.open_start && abs_end <= s.close_end);
            if !in_code && kind.eligible(i - start) {
                runs.push((abs_start, abs_end));
            }
        } else {
            i += 1;
        }
    }
    let mut spans = Vec::new();
    let mut idx = 0;
    while idx + 1 < runs.len() {
        let (open_start, open_end) = runs[idx];
        let (close_start, close_end) = runs[idx + 1];
        spans.push(MarkerSpan {
            open_start,
            open_end,
            content_start: open_end,
            content_end: close_start,
            close_start,
            close_end,
        });
        idx += 2;
    }
    spans
}

fn unwrap_marker_span(
    source: &str,
    span: &MarkerSpan,
    marker_len: usize,
    anchor: usize,
    head: usize,
) -> Change {
    let open_extra = span.open_end - span.open_start - marker_len;
    let close_extra = span.close_end - span.close_start - marker_len;
    let content = &source[span.content_start..span.content_end];
    let mut text = String::new();
    text.push_str(&source[span.open_start..span.open_start + open_extra]);
    text.push_str(content);
    text.push_str(&source[span.close_start + marker_len..span.close_end]);
    let range = span.open_start..span.close_end;
    let old_len = range.len();
    let new_len = text.len();
    let content_new_start = span.open_start + open_extra;
    let content_new_end = content_new_start + content.len();
    let map = |pos: usize| -> usize {
        if pos < span.open_start {
            pos
        } else if pos > span.close_end {
            shift(pos, new_len as isize - old_len as isize)
        } else if pos <= span.content_start {
            span.open_start + (pos - span.open_start).min(open_extra)
        } else if pos <= span.content_end {
            content_new_start + (pos - span.content_start)
        } else {
            content_new_end + (pos - span.content_end).min(close_extra)
        }
    };
    Change {
        range,
        text,
        anchor: map(anchor),
        head: map(head),
    }
}

fn inline_marker(source: &str, anchor: usize, head: usize, kind: MarkerKind) -> Option<Change> {
    let (start, end, forward) = normalize(anchor, head);
    let marker = kind.marker();
    let marker_len = kind.len();
    let ch = kind.char();
    let all_lines = lines(source);
    let same_line = line_of(&all_lines, start) == line_of(&all_lines, end);
    if same_line {
        let li = line_of(&all_lines, start);
        let line = all_lines[li];
        let text = line_content(source, line);
        let spans = marker_spans(text, line.start, kind);
        if start == end {
            if let Some(span) = spans
                .iter()
                .find(|span| start >= span.open_start && start <= span.close_end)
            {
                return Some(unwrap_marker_span(source, span, marker_len, anchor, head));
            }
            let before = run_before(source, start, ch);
            let after = run_after(source, start, ch);
            if before > 0 && before == after && kind.eligible(before) {
                let caret = start - marker_len;
                return Some(Change {
                    range: caret..start + marker_len,
                    text: String::new(),
                    anchor: caret,
                    head: caret,
                });
            }
        } else if let Some(span) = spans
            .iter()
            .find(|span| start >= span.open_start && end <= span.close_end)
        {
            return Some(unwrap_marker_span(source, span, marker_len, anchor, head));
        }
    }
    if start == end {
        if let Some((token_start, token_end)) = token_at(source, start) {
            let token = &source[token_start..token_end];
            let text = format!("{marker}{token}{marker}");
            let caret = start + marker_len;
            return Some(Change {
                range: token_start..token_end,
                text,
                anchor: caret,
                head: caret,
            });
        }
        return Some(Change {
            range: start..start,
            text: format!("{marker}{marker}"),
            anchor: start + marker_len,
            head: start + marker_len,
        });
    }
    let before = run_before(source, start, ch);
    let after = run_after(source, end, ch);
    if kind.eligible(before) && kind.eligible(after) {
        let range = start - marker_len..end + marker_len;
        let text = source[start..end].to_string();
        let (new_anchor, new_head) = selection(start - marker_len, end - marker_len, forward);
        return Some(Change {
            range,
            text,
            anchor: new_anchor,
            head: new_head,
        });
    }
    let open_run = run_after(source, start, ch).min(end - start);
    let close_run = run_before(source, end, ch).min(end - start);
    if kind.eligible(open_run) && kind.eligible(close_run) && end - start >= 2 * marker_len {
        let range = start..end;
        let text = source[start + marker_len..end - marker_len].to_string();
        let new_end = end - 2 * marker_len;
        let (new_anchor, new_head) = selection(start, new_end, forward);
        return Some(Change {
            range,
            text,
            anchor: new_anchor,
            head: new_head,
        });
    }
    let range = start..end;
    let text = format!("{marker}{}{marker}", &source[start..end]);
    let (new_anchor, new_head) = selection(start + marker_len, end + marker_len, forward);
    Some(Change {
        range,
        text,
        anchor: new_anchor,
        head: new_head,
    })
}

fn code_fence_for(content: &str) -> (usize, bool) {
    let mut max_run = 0;
    let mut run = 0;
    for byte in content.bytes() {
        if byte == b'`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let fence = (max_run + 1).max(1);
    let pad = !content.is_empty()
        && (content.starts_with('`')
            || content.ends_with('`')
            || (content.starts_with(' ')
                && content.ends_with(' ')
                && content.chars().any(|c| c != ' ')));
    (fence, pad)
}

fn code_prefix(fence: usize, pad: bool) -> String {
    let mut prefix = "`".repeat(fence);
    if pad {
        prefix.push(' ');
    }
    prefix
}

fn code_suffix(fence: usize, pad: bool) -> String {
    let mut suffix = String::new();
    if pad {
        suffix.push(' ');
    }
    suffix.push_str(&"`".repeat(fence));
    suffix
}

fn unwrap_code_span(source: &str, span: &CodeSpan, anchor: usize, head: usize) -> Change {
    let content = &source[span.inner_start..span.inner_end];
    let range = span.open_start..span.close_end;
    let old_len = range.len();
    let new_len = content.len();
    let map = |pos: usize| -> usize {
        if pos < span.open_start {
            pos
        } else if pos > span.close_end {
            shift(pos, new_len as isize - old_len as isize)
        } else if pos <= span.inner_start {
            span.open_start
        } else if pos <= span.inner_end {
            span.open_start + (pos - span.inner_start)
        } else {
            span.open_start + new_len
        }
    };
    Change {
        range,
        text: content.to_string(),
        anchor: map(anchor),
        head: map(head),
    }
}

fn inline_code(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let (start, end, forward) = normalize(anchor, head);
    let all_lines = lines(source);
    let same_line = line_of(&all_lines, start) == line_of(&all_lines, end);
    if same_line {
        let li = line_of(&all_lines, start);
        let line = all_lines[li];
        let text = line_content(source, line);
        let spans = code_spans(text, line.start);
        if start == end {
            if let Some(span) = spans
                .iter()
                .find(|span| start >= span.open_start && start <= span.close_end)
            {
                return Some(unwrap_code_span(source, span, anchor, head));
            }
        } else if let Some(span) = spans
            .iter()
            .find(|span| start >= span.open_start && end <= span.close_end)
        {
            return Some(unwrap_code_span(source, span, anchor, head));
        }
    }
    if start == end {
        let before = run_before(source, start, b'`');
        let after = run_after(source, start, b'`');
        if before > 0 && before == after {
            let caret = start - before;
            return Some(Change {
                range: caret..start + after,
                text: String::new(),
                anchor: caret,
                head: caret,
            });
        }
        if let Some((token_start, token_end)) = token_at(source, start) {
            let content = &source[token_start..token_end];
            let (fence, pad) = code_fence_for(content);
            let prefix = code_prefix(fence, pad);
            let suffix = code_suffix(fence, pad);
            let mut text = String::new();
            text.push_str(&prefix);
            text.push_str(content);
            text.push_str(&suffix);
            let caret = start + prefix.len();
            return Some(Change {
                range: token_start..token_end,
                text,
                anchor: caret,
                head: caret,
            });
        }
        let caret = start + 1;
        return Some(Change {
            range: start..start,
            text: "``".to_string(),
            anchor: caret,
            head: caret,
        });
    }
    let content = &source[start..end];
    let (fence, pad) = code_fence_for(content);
    let prefix = code_prefix(fence, pad);
    let suffix = code_suffix(fence, pad);
    let mut text = String::new();
    text.push_str(&prefix);
    text.push_str(content);
    text.push_str(&suffix);
    let (new_anchor, new_head) = selection(start + prefix.len(), end + prefix.len(), forward);
    Some(Change {
        range: start..end,
        text,
        anchor: new_anchor,
        head: new_head,
    })
}

// ---------------------------------------------------------------------------
// Links and images

pub(crate) struct LinkParts {
    pub text: Range<usize>,
}

pub(crate) fn parse_exact_link(s: &str, image: bool) -> Option<LinkParts> {
    let prefix = if image { "![" } else { "[" };
    if !s.starts_with(prefix) {
        return None;
    }
    let bytes = s.as_bytes();
    let text_start = prefix.len();
    let mut i = text_start;
    let mut bracket_depth = 1usize;
    let mut text_end = None;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'[' => bracket_depth += 1,
            b']' => {
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    text_end = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let text_end = text_end?;
    if bytes.get(text_end + 1) != Some(&b'(') {
        return None;
    }
    let mut j = text_end + 2;
    let mut paren_depth = 1usize;
    let mut url_end = None;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => {
                j += 2;
                continue;
            }
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    url_end = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let url_end = url_end?;
    if url_end + 1 != s.len() {
        return None;
    }
    Some(LinkParts {
        text: text_start..text_end,
    })
}

fn looks_like_url(s: &str) -> bool {
    !s.is_empty()
        && !s.chars().any(|c| c.is_whitespace())
        && (s.starts_with("http://")
            || s.starts_with("https://")
            || s.starts_with("mailto:")
            || s.starts_with("ftp://")
            || s.starts_with("www."))
}

fn link(source: &str, anchor: usize, head: usize, image: bool) -> Option<Change> {
    let (start, end, forward) = normalize(anchor, head);
    if start != end {
        let selected = &source[start..end];
        if let Some(parts) = parse_exact_link(selected, image) {
            let inner = &selected[parts.text.clone()];
            let text = inner.to_string();
            let (new_anchor, new_head) = selection(start, start + text.len(), forward);
            return Some(Change {
                range: start..end,
                text,
                anchor: new_anchor,
                head: new_head,
            });
        }
        if image {
            if let Some(_parts) = parse_exact_link(selected, false) {
                let mut text = String::from("!");
                text.push_str(selected);
                let (new_anchor, new_head) = selection(start, end + 1, forward);
                return Some(Change {
                    range: start..end,
                    text,
                    anchor: new_anchor,
                    head: new_head,
                });
            }
        } else if let Some(_parts) = parse_exact_link(selected, true) {
            let text = selected[1..].to_string();
            let (new_anchor, new_head) = selection(start, end - 1, forward);
            return Some(Change {
                range: start..end,
                text,
                anchor: new_anchor,
                head: new_head,
            });
        }
        if looks_like_url(selected) {
            if image {
                let text = format!("![]({selected})");
                let url_start = start + 4;
                return Some(Change {
                    range: start..end,
                    text,
                    anchor: url_start,
                    head: url_start + selected.len(),
                });
            }
            let text = format!("[{selected}]({selected})");
            let url_start = start + 1 + selected.len() + 2;
            return Some(Change {
                range: start..end,
                text,
                anchor: url_start,
                head: url_start + selected.len(),
            });
        }
        let prefix = if image { "![" } else { "[" };
        let text = format!("{prefix}{selected}](url)");
        let url_start = start + prefix.len() + selected.len() + 2;
        return Some(Change {
            range: start..end,
            text,
            anchor: url_start,
            head: url_start + 3,
        });
    }
    if let Some((token_start, token_end)) = token_at(source, start) {
        let token = &source[token_start..token_end];
        if looks_like_url(token) {
            if image {
                let text = format!("![]({token})");
                let url_start = token_start + 4;
                return Some(Change {
                    range: token_start..token_end,
                    text,
                    anchor: url_start,
                    head: url_start + token.len(),
                });
            }
            let text = format!("[{token}]({token})");
            let url_start = token_start + 1 + token.len() + 2;
            return Some(Change {
                range: token_start..token_end,
                text,
                anchor: url_start,
                head: url_start + token.len(),
            });
        }
        let prefix = if image { "![" } else { "[" };
        let text = format!("{prefix}{token}](url)");
        let url_start = token_start + prefix.len() + token.len() + 2;
        return Some(Change {
            range: token_start..token_end,
            text,
            anchor: url_start,
            head: url_start + 3,
        });
    }
    let (text, text_start, text_len) = if image {
        ("![alt](url)".to_string(), 2usize, 3usize)
    } else {
        ("[text](url)".to_string(), 1usize, 4usize)
    };
    Some(Change {
        range: start..start,
        text,
        anchor: start + text_start,
        head: start + text_start + text_len,
    })
}

// ---------------------------------------------------------------------------
// Headings

struct HeadingInfo<'a> {
    level: u8,
    marker_len: usize,
    sep: &'a str,
    content: &'a str,
}

fn parse_heading(s: &str) -> Option<HeadingInfo<'_>> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] == b'#' {
        i += 1;
    }
    if i == 0 || i > 6 {
        return None;
    }
    if i < bytes.len() && !matches!(bytes[i], b' ' | b'\t') {
        return None;
    }
    let sep = if i < bytes.len() { &s[i..i + 1] } else { "" };
    let content_start = i + sep.len();
    Some(HeadingInfo {
        level: i as u8,
        marker_len: content_start,
        sep,
        content: &s[content_start..],
    })
}

struct HeadingPart<'a> {
    before: &'a str,
    target: &'a str,
    heading: Option<HeadingInfo<'a>>,
}

fn heading(source: &str, anchor: usize, head: usize, level: u8) -> Option<Change> {
    let level = level.min(6);
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let mut parts = Vec::new();
    let mut all_target = true;
    for &line in &all_lines[first..=last] {
        let content = line_content(source, line);
        let prefix = split_prefix(content);
        let base_len = content.len() - prefix.rest.len();
        let (before, target) = match parse_list_item(prefix.rest) {
            Some(item) => {
                let item_prefix_len = prefix.rest.len() - item.content.len();
                (&content[..base_len + item_prefix_len], item.content)
            }
            None => (&content[..base_len], prefix.rest),
        };
        let heading = parse_heading(target);
        if level > 0 && heading.as_ref().map(|h| h.level) != Some(level) {
            all_target = false;
        }
        parts.push(HeadingPart {
            before,
            target,
            heading,
        });
    }
    let target_level = if level > 0 && all_target { 0 } else { level };
    let mut changed = false;
    let mut new_contents = Vec::new();
    for part in parts {
        let new_target = match (target_level, part.heading) {
            (0, Some(h)) => h.content.to_string(),
            (0, None) => part.target.to_string(),
            (lvl, Some(h)) => {
                let hashes = "#".repeat(lvl as usize);
                let sep = if h.content.is_empty() {
                    h.sep
                } else if h.sep.is_empty() {
                    " "
                } else {
                    h.sep
                };
                format!("{hashes}{sep}{}", h.content)
            }
            (lvl, None) => {
                let hashes = "#".repeat(lvl as usize);
                format!("{hashes} {}", part.target)
            }
        };
        if new_target != part.target {
            changed = true;
        }
        new_contents.push(format!("{}{}", part.before, new_target));
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

// ---------------------------------------------------------------------------
// Lists

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListKind {
    Bullet(char),
    Ordered { number: u32, delim: char },
}

struct ParsedItem<'a> {
    list: ListKind,
    list_marker: &'a str,
    list_sep: &'a str,
    task: Option<(bool, &'a str)>,
    content: &'a str,
}

fn parse_list_item(s: &str) -> Option<ParsedItem<'_>> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let (list, marker_len) = if matches!(bytes[0], b'-' | b'*' | b'+') {
        (ListKind::Bullet(bytes[0] as char), 1usize)
    } else {
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 || i > 9 || i >= bytes.len() {
            return None;
        }
        let delim = bytes[i];
        if delim != b'.' && delim != b')' {
            return None;
        }
        let number: u32 = s[..i].parse().ok()?;
        (
            ListKind::Ordered {
                number,
                delim: delim as char,
            },
            i + 1,
        )
    };
    if marker_len < bytes.len() && !matches!(bytes[marker_len], b' ' | b'\t') {
        return None;
    }
    let marker = &s[..marker_len];
    let mut sep_end = marker_len;
    while sep_end < bytes.len() && matches!(bytes[sep_end], b' ' | b'\t') {
        sep_end += 1;
    }
    let sep = &s[marker_len..sep_end];
    let rest = &s[sep_end..];
    let rb = rest.as_bytes();
    if rb.len() >= 3
        && rb[0] == b'['
        && rb[2] == b']'
        && matches!(rb[1], b' ' | b'x' | b'X')
        && (rb.len() == 3 || matches!(rb[3], b' ' | b'\t'))
    {
        let checked = rb[1] != b' ';
        let mut checkbox_end = 3;
        while checkbox_end < rb.len() && matches!(rb[checkbox_end], b' ' | b'\t') {
            checkbox_end += 1;
        }
        let checkbox_sep = &rest[3..checkbox_end];
        let content = &rest[checkbox_end..];
        return Some(ParsedItem {
            list,
            list_marker: marker,
            list_sep: sep,
            task: Some((checked, checkbox_sep)),
            content,
        });
    }
    Some(ParsedItem {
        list,
        list_marker: marker,
        list_sep: sep,
        task: None,
        content: rest,
    })
}

fn sep_or_space(sep: &str) -> &str {
    if sep.is_empty() { " " } else { sep }
}

fn item_prefix(item: &ParsedItem<'_>) -> String {
    let mut prefix = String::new();
    prefix.push_str(item.list_marker);
    prefix.push_str(sep_or_space(item.list_sep));
    if let Some((checked, checkbox_sep)) = item.task {
        prefix.push_str(if checked { "[x]" } else { "[ ]" });
        prefix.push_str(sep_or_space(checkbox_sep));
    }
    prefix
}

struct LinePart<'a> {
    line: Line,
    prefix: Prefix<'a>,
    item: Option<ParsedItem<'a>>,
}

fn line_parts<'a>(
    source: &'a str,
    all_lines: &[Line],
    first: usize,
    last: usize,
) -> Vec<LinePart<'a>> {
    (first..=last)
        .map(|i| {
            let line = all_lines[i];
            let content = line_content(source, line);
            let prefix = split_prefix(content);
            let item = parse_list_item(prefix.rest);
            LinePart { line, prefix, item }
        })
        .collect()
}

fn active_indices(parts: &[LinePart<'_>]) -> Vec<usize> {
    let any_content = parts
        .iter()
        .any(|part| part.item.is_some() || !part.prefix.rest.trim().is_empty());
    parts
        .iter()
        .enumerate()
        .filter(|(_, part)| {
            if any_content {
                part.item.is_some() || !part.prefix.rest.trim().is_empty()
            } else {
                true
            }
        })
        .map(|(i, _)| i)
        .collect()
}

fn list_bullet(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let parts = line_parts(source, &all_lines, first, last);
    let active = active_indices(&parts);
    let all_bullets = active.iter().all(|&i| {
        parts[i]
            .item
            .as_ref()
            .is_some_and(|item| item.task.is_none() && matches!(item.list, ListKind::Bullet(_)))
    });
    let mut new_contents = Vec::new();
    let mut changed = false;
    for (index, part) in parts.iter().enumerate() {
        let is_active = active.contains(&index);
        let new_rest = if !is_active {
            part.prefix.rest.to_string()
        } else if all_bullets {
            let item = part.item.as_ref().unwrap();
            item.content.to_string()
        } else {
            match &part.item {
                Some(item) if item.task.is_none() && matches!(item.list, ListKind::Bullet(_)) => {
                    part.prefix.rest.to_string()
                }
                Some(item) => {
                    let marker = match item.list {
                        ListKind::Bullet(c) => c,
                        ListKind::Ordered { .. } => '-',
                    };
                    let content = item.content;
                    format!("{marker}{}{content}", sep_or_space(item.list_sep))
                }
                None => format!("- {}", part.prefix.rest),
            }
        };
        if new_rest != part.prefix.rest {
            changed = true;
        }
        new_contents.push(format!(
            "{}{}{}{}",
            part.prefix.lead, part.prefix.quote, part.prefix.indent, new_rest
        ));
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

fn list_ordered(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let parts = line_parts(source, &all_lines, first, last);
    let active = active_indices(&parts);
    let all_ordered = active.iter().all(|&i| {
        parts[i].item.as_ref().is_some_and(|item| {
            item.task.is_none() && matches!(item.list, ListKind::Ordered { .. })
        })
    });
    let mut new_contents = Vec::new();
    let mut changed = false;
    let mut counters: Vec<(usize, u32)> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let is_active = active.contains(&index);
        let new_rest = if !is_active {
            part.prefix.rest.to_string()
        } else if all_ordered {
            part.item.as_ref().unwrap().content.to_string()
        } else {
            let indent_len = part.prefix.indent.len();
            while counters.last().is_some_and(|(len, _)| *len > indent_len) {
                counters.pop();
            }
            let number = if let Some((len, next)) = counters.last_mut() {
                if *len == indent_len {
                    let number = *next;
                    *next = next.saturating_add(1);
                    number
                } else {
                    counters.push((indent_len, 2));
                    1
                }
            } else {
                counters.push((indent_len, 2));
                1
            };
            let (delim, sep, content) = match &part.item {
                Some(item) => {
                    let delim = match item.list {
                        ListKind::Ordered { delim, .. } => delim,
                        ListKind::Bullet(_) => '.',
                    };
                    (delim, sep_or_space(item.list_sep), item.content)
                }
                None => ('.', " ", part.prefix.rest),
            };
            format!("{number}{delim}{sep}{content}")
        };
        if new_rest != part.prefix.rest {
            changed = true;
        }
        new_contents.push(format!(
            "{}{}{}{}",
            part.prefix.lead, part.prefix.quote, part.prefix.indent, new_rest
        ));
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

fn list_task(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let parts = line_parts(source, &all_lines, first, last);
    let active = active_indices(&parts);
    let all_tasks = active.iter().all(|&i| {
        parts[i]
            .item
            .as_ref()
            .is_some_and(|item| item.task.is_some())
    });
    let mut new_contents = Vec::new();
    let mut changed = false;
    for (index, part) in parts.iter().enumerate() {
        let is_active = active.contains(&index);
        let new_rest = if !is_active {
            part.prefix.rest.to_string()
        } else if all_tasks {
            let item = part.item.as_ref().unwrap();
            format!(
                "{}{}{}",
                item.list_marker,
                sep_or_space(item.list_sep),
                item.content
            )
        } else {
            match &part.item {
                Some(item) if item.task.is_some() => part.prefix.rest.to_string(),
                Some(item) => {
                    format!("{}[ ] {}", item_prefix(item), item.content)
                }
                None => format!("- [ ] {}", part.prefix.rest),
            }
        };
        if new_rest != part.prefix.rest {
            changed = true;
        }
        new_contents.push(format!(
            "{}{}{}{}",
            part.prefix.lead, part.prefix.quote, part.prefix.indent, new_rest
        ));
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

fn toggle_task(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let parts = line_parts(source, &all_lines, first, last);
    let mut new_contents = Vec::new();
    let mut changed = false;
    for part in &parts {
        let new_rest = match &part.item {
            Some(item) if item.task.is_some() => {
                let (checked, checkbox_sep) = item.task.unwrap();
                let checkbox = if checked { "[ ]" } else { "[x]" };
                changed = true;
                format!(
                    "{}{}{}{}{}",
                    item.list_marker, item.list_sep, checkbox, checkbox_sep, item.content
                )
            }
            _ => part.prefix.rest.to_string(),
        };
        new_contents.push(format!(
            "{}{}{}{}",
            part.prefix.lead, part.prefix.quote, part.prefix.indent, new_rest
        ));
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

// ---------------------------------------------------------------------------
// Quote, fence, rule, table

fn quote(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let parts = line_parts(source, &all_lines, first, last);
    let all_quoted = parts.iter().all(|part| part.prefix.quote_levels > 0);
    let mut new_contents = Vec::new();
    let mut changed = false;
    for part in &parts {
        let prefix = &part.prefix;
        let new_line = if all_quoted {
            format!(
                "{}{}{}{}",
                prefix.lead,
                strip_quote_level(prefix.quote),
                prefix.indent,
                prefix.rest
            )
        } else if prefix.quote_levels > 0 {
            format!(
                "{}{}{}{}",
                prefix.lead, prefix.quote, prefix.indent, prefix.rest
            )
        } else {
            let marker = if prefix.indent.is_empty() && prefix.rest.is_empty() {
                ">"
            } else {
                "> "
            };
            format!("{}{}{}{}", prefix.lead, marker, prefix.indent, prefix.rest)
        };
        if new_line != line_content(source, part.line) {
            changed = true;
        }
        new_contents.push(new_line);
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

struct FenceBlock {
    open_line: usize,
    close_line: Option<usize>,
}

fn fence_open(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let bytes = trimmed.as_bytes();
    let &ch = bytes.first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let mut i = 0;
    while i < bytes.len() && bytes[i] == ch {
        i += 1;
    }
    if i < 3 {
        return None;
    }
    Some((ch, i))
}

fn fence_close(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let (ch, len) = fence_open(trimmed)?;
    if trimmed[len..].chars().all(|c| matches!(c, ' ' | '\t')) {
        Some((ch, len))
    } else {
        None
    }
}

fn fence_blocks(source: &str, all_lines: &[Line]) -> Vec<FenceBlock> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < all_lines.len() {
        let content = line_content(source, all_lines[i]);
        if let Some((ch, len)) = fence_open(content) {
            let mut close = None;
            let mut j = i + 1;
            while j < all_lines.len() {
                let next = line_content(source, all_lines[j]);
                if let Some((close_ch, close_len)) = fence_close(next)
                    && close_ch == ch
                    && close_len >= len
                {
                    close = Some(j);
                    break;
                }
                j += 1;
            }
            blocks.push(FenceBlock {
                open_line: i,
                close_line: close,
            });
            i = match close {
                Some(c) => c + 1,
                None => all_lines.len(),
            };
        } else {
            i += 1;
        }
    }
    blocks
}

fn fence_block_at(source: &str, all_lines: &[Line], line_idx: usize) -> Option<FenceBlock> {
    fence_blocks(source, all_lines).into_iter().find(|block| {
        line_idx >= block.open_line
            && match block.close_line {
                Some(close) => line_idx <= close,
                None => true,
            }
    })
}

fn max_backtick_run(s: &str) -> usize {
    let mut max = 0;
    let mut run = 0;
    for byte in s.bytes() {
        if byte == b'`' {
            run += 1;
            max = max.max(run);
        } else {
            run = 0;
        }
    }
    max
}

fn fence(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let blocks = fence_blocks(source, &all_lines);
    if let Some(block) = blocks.iter().find(|block| {
        first >= block.open_line
            && match block.close_line {
                Some(close) => last <= close,
                None => true,
            }
    }) {
        let open = all_lines[block.open_line];
        if let Some(close_idx) = block.close_line {
            let close = all_lines[close_idx];
            let inner_start = all_lines[block.open_line + 1].start;
            let inner_end = close.start;
            let text = source[inner_start..inner_end].to_string();
            let range = open.start..close.end;
            let delta = text.len() as isize - range.len() as isize;
            let map = |pos: usize| -> usize {
                if pos < range.start {
                    pos
                } else if pos > range.end {
                    shift(pos, delta)
                } else {
                    let offset = pos.clamp(inner_start, inner_end) - inner_start;
                    open.start + offset
                }
            };
            let new_anchor = map(anchor);
            let new_head = map(head);
            return Some(Change {
                range,
                text,
                anchor: new_anchor,
                head: new_head,
            });
        }
        let range = open.start..open.end;
        let map = |pos: usize| -> usize {
            if pos < range.start {
                pos
            } else if pos >= range.end {
                shift(pos, -(range.len() as isize))
            } else {
                range.start
            }
        };
        let new_anchor = map(anchor);
        let new_head = map(head);
        return Some(Change {
            range,
            text: String::new(),
            anchor: new_anchor,
            head: new_head,
        });
    }
    let range = all_lines[first].start..all_lines[last].content_end;
    let content = &source[range.clone()];
    let fence_len = (max_backtick_run(content) + 1).max(3);
    let fence = "`".repeat(fence_len);
    let eol = preferred_eol(source, &all_lines, first);
    let prefix = format!("{fence}{eol}");
    let mut text = String::new();
    text.push_str(&prefix);
    text.push_str(content);
    text.push_str(eol);
    text.push_str(&fence);
    let prefix_len = prefix.len();
    let delta = text.len() as isize - range.len() as isize;
    let map = |pos: usize| -> usize {
        if pos < range.start {
            pos
        } else if pos <= range.end {
            pos + prefix_len
        } else {
            shift(pos, delta)
        }
    };
    let new_anchor = map(anchor);
    let new_head = map(head);
    Some(Change {
        range,
        text,
        anchor: new_anchor,
        head: new_head,
    })
}

fn rule(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (start, end, _) = normalize(anchor, head);
    if start == end {
        let li = line_of(&all_lines, start);
        let line = all_lines[li];
        let content = line_content(source, line);
        if content.trim().is_empty() {
            let eol = preferred_eol(source, &all_lines, li);
            let text = format!("---{eol}");
            let caret = line.start + text.len();
            return Some(Change {
                range: line.start..line.start,
                text,
                anchor: caret,
                head: caret,
            });
        }
    }
    let (_, last) = selected_line_range(&all_lines, anchor, head);
    let line = all_lines[last];
    let eol = preferred_eol(source, &all_lines, last);
    let (text, caret) = if line.end > line.content_end {
        let text = format!("---{eol}");
        let caret = line.end + text.len();
        (text, caret)
    } else {
        let text = format!("{eol}---{eol}");
        let caret = line.end + text.len();
        (text, caret)
    };
    Some(Change {
        range: line.end..line.end,
        text,
        anchor: caret,
        head: caret,
    })
}

// ---------------------------------------------------------------------------
// Enter, HardBreak, Indent/Outdent, Backspace

fn enter(source: &str, anchor: usize, head: usize) -> Option<Change> {
    if anchor != head {
        return None;
    }
    let caret = anchor;
    let all_lines = lines(source);
    let li = line_of(&all_lines, caret);
    let line = all_lines[li];
    let content = line_content(source, line);
    let eol = preferred_eol(source, &all_lines, li);
    if caret == line.content_end
        && let Some((ch, len)) = fence_open(content)
        && fence_blocks(source, &all_lines)
            .iter()
            .any(|block| block.open_line == li && block.close_line.is_none())
    {
        let fence = (ch as char).to_string().repeat(len);
        let text = format!("{eol}{eol}{fence}");
        let new_caret = caret + eol.len();
        return Some(Change {
            range: caret..caret,
            text,
            anchor: new_caret,
            head: new_caret,
        });
    }
    if fence_block_at(source, &all_lines, li).is_some() {
        return None;
    }
    let prefix = split_prefix(content);
    let rest_offset = line.start + (content.len() - prefix.rest.len());
    if let Some(item) = parse_list_item(prefix.rest) {
        let content_start = rest_offset + (prefix.rest.len() - item.content.len());
        if caret < content_start {
            return None;
        }
        if item.content.is_empty() {
            let new_indent = remove_indent_unit(prefix.indent);
            let new_line = format!("{}{}{}", prefix.lead, prefix.quote, new_indent);
            return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
        }
        let next_marker = match item.list {
            ListKind::Bullet(c) => c.to_string(),
            ListKind::Ordered { number, delim } => {
                format!("{}{}", number.saturating_add(1), delim)
            }
        };
        let sep = sep_or_space(item.list_sep);
        let task = if let Some((_, checkbox_sep)) = item.task {
            format!("[ ]{}", sep_or_space(checkbox_sep))
        } else {
            String::new()
        };
        let continuation = format!(
            "{}{}{}{}{}{}",
            prefix.lead, prefix.quote, prefix.indent, next_marker, sep, task
        );
        if let ListKind::Ordered { number, delim } = item.list {
            let mut expected = number.saturating_add(1);
            let mut renumber = Vec::new();
            for (idx, &next_line) in all_lines.iter().enumerate().skip(li + 1) {
                let next_content = line_content(source, next_line);
                let next_prefix = split_prefix(next_content);
                if next_prefix.lead != prefix.lead
                    || next_prefix.quote != prefix.quote
                    || next_prefix.indent != prefix.indent
                {
                    break;
                }
                let Some(next_item) = parse_list_item(next_prefix.rest) else {
                    break;
                };
                let ListKind::Ordered {
                    number: next_number,
                    delim: next_delim,
                } = next_item.list
                else {
                    break;
                };
                if next_delim != delim || next_number != expected {
                    break;
                }
                renumber.push((idx, next_number.saturating_add(1)));
                expected = expected.saturating_add(1);
            }
            if !renumber.is_empty() {
                let last = renumber.last().unwrap().0;
                let mut text = format!("{eol}{continuation}");
                text.push_str(&source[caret..line.content_end]);
                text.push_str(&source[line.content_end..line.end]);
                for (pos, &(idx, new_number)) in renumber.iter().enumerate() {
                    let next_line = all_lines[idx];
                    let next_content = line_content(source, next_line);
                    let next_prefix = split_prefix(next_content);
                    let next_item = parse_list_item(next_prefix.rest).unwrap();
                    let rest_start =
                        next_line.start + (next_content.len() - next_prefix.rest.len());
                    let marker_len = next_item.list_marker.len();
                    let new_marker = format!("{new_number}{delim}");
                    text.push_str(&source[next_line.start..rest_start]);
                    text.push_str(&new_marker);
                    text.push_str(&source[rest_start + marker_len..next_line.content_end]);
                    if pos + 1 < renumber.len() {
                        text.push_str(&source[next_line.content_end..next_line.end]);
                    }
                }
                let new_caret = caret + eol.len() + continuation.len();
                return Some(Change {
                    range: caret..all_lines[last].content_end,
                    text,
                    anchor: new_caret,
                    head: new_caret,
                });
            }
        }
        let text = format!("{eol}{continuation}");
        let new_caret = caret + text.len();
        return Some(Change {
            range: caret..caret,
            text,
            anchor: new_caret,
            head: new_caret,
        });
    }
    if prefix.quote_levels > 0 {
        if caret < rest_offset {
            return None;
        }
        if prefix.rest.is_empty() {
            let new_quote = strip_quote_level(prefix.quote);
            let new_line = format!(
                "{}{}{}{}",
                prefix.lead, new_quote, prefix.indent, prefix.rest
            );
            return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
        }
        let continuation = format!("{}{}{}", prefix.lead, prefix.quote, prefix.indent);
        let text = format!("{eol}{continuation}");
        let new_caret = caret + text.len();
        return Some(Change {
            range: caret..caret,
            text,
            anchor: new_caret,
            head: new_caret,
        });
    }
    None
}

fn hard_break(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let (start, end, _) = normalize(anchor, head);
    let all_lines = lines(source);
    let li = line_of(&all_lines, start);
    let eol = preferred_eol(source, &all_lines, li);
    let text = format!("  {eol}");
    let caret = start + text.len();
    Some(Change {
        range: start..end,
        text,
        anchor: caret,
        head: caret,
    })
}

fn indent(source: &str, anchor: usize, head: usize, outdent: bool) -> Option<Change> {
    let all_lines = lines(source);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    let single = first == last;
    let mut new_contents = Vec::new();
    let mut changed = false;
    for &line in &all_lines[first..=last] {
        let content = line_content(source, line);
        let prefix = split_prefix(content);
        let blank = prefix.rest.trim().is_empty();
        let new_content = if outdent {
            let new_indent = remove_indent_unit(prefix.indent);
            if new_indent.len() == prefix.indent.len() {
                content.to_string()
            } else {
                changed = true;
                format!(
                    "{}{}{}{}",
                    prefix.lead, prefix.quote, new_indent, prefix.rest
                )
            }
        } else if blank && !single {
            content.to_string()
        } else {
            changed = true;
            format!(
                "{}{}{}{}{}",
                prefix.lead, prefix.quote, INDENT_UNIT, prefix.indent, prefix.rest
            )
        };
        new_contents.push(new_content);
    }
    if !changed {
        return None;
    }
    replace_lines(source, &all_lines, first, last, &new_contents, anchor, head)
}

fn backspace(source: &str, anchor: usize, head: usize) -> Option<Change> {
    if anchor != head {
        return None;
    }
    let caret = anchor;
    let all_lines = lines(source);
    let li = line_of(&all_lines, caret);
    if fence_block_at(source, &all_lines, li).is_some() {
        return None;
    }
    let line = all_lines[li];
    let content = line_content(source, line);
    let prefix = split_prefix(content);
    let rest_offset = line.start + (content.len() - prefix.rest.len());
    if let Some(item) = parse_list_item(prefix.rest) {
        let content_start = rest_offset + (prefix.rest.len() - item.content.len());
        if caret == content_start {
            if !prefix.indent.is_empty() {
                let new_indent = remove_indent_unit(prefix.indent);
                let new_line = format!(
                    "{}{}{}{}",
                    prefix.lead, prefix.quote, new_indent, prefix.rest
                );
                return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
            }
            if item.task.is_some() {
                let new_rest = format!(
                    "{}{}{}",
                    item.list_marker,
                    sep_or_space(item.list_sep),
                    item.content
                );
                let new_line = format!(
                    "{}{}{}{}",
                    prefix.lead, prefix.quote, prefix.indent, new_rest
                );
                return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
            }
            let new_line = format!(
                "{}{}{}{}",
                prefix.lead, prefix.quote, prefix.indent, item.content
            );
            return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
        }
        if caret > content_start
            && let Some(heading) = parse_heading(item.content)
        {
            let heading_start = content_start + heading.marker_len;
            if caret == heading_start {
                let new_rest = format!("{}{}", item_prefix(&item), heading.content);
                let new_line = format!(
                    "{}{}{}{}",
                    prefix.lead, prefix.quote, prefix.indent, new_rest
                );
                return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
            }
        }
        return None;
    }
    if let Some(heading) = parse_heading(prefix.rest) {
        let heading_start = rest_offset + heading.marker_len;
        if caret == heading_start {
            if !prefix.indent.is_empty() {
                let new_indent = remove_indent_unit(prefix.indent);
                let new_line = format!(
                    "{}{}{}{}",
                    prefix.lead, prefix.quote, new_indent, prefix.rest
                );
                return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
            }
            let new_line = format!(
                "{}{}{}{}",
                prefix.lead, prefix.quote, prefix.indent, heading.content
            );
            return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
        }
        return None;
    }
    if prefix.quote_levels > 0 && caret == rest_offset {
        if !prefix.indent.is_empty() {
            let new_indent = remove_indent_unit(prefix.indent);
            let new_line = format!(
                "{}{}{}{}",
                prefix.lead, prefix.quote, new_indent, prefix.rest
            );
            return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
        }
        let new_quote = strip_quote_level(prefix.quote);
        let new_line = format!(
            "{}{}{}{}",
            prefix.lead, new_quote, prefix.indent, prefix.rest
        );
        return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
    }
    if !prefix.indent.is_empty() && caret == rest_offset {
        let new_indent = remove_indent_unit(prefix.indent);
        let new_line = format!(
            "{}{}{}{}",
            prefix.lead, prefix.quote, new_indent, prefix.rest
        );
        return replace_lines(source, &all_lines, li, li, &[new_line], anchor, head);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish(source: &str, change: Change) -> (String, usize, usize) {
        assert!(change.range.start <= change.range.end);
        assert!(change.range.end <= source.len());
        let mut out = source.to_string();
        out.replace_range(change.range.clone(), &change.text);
        assert!(out.is_char_boundary(change.anchor));
        assert!(out.is_char_boundary(change.head));
        assert!(change.anchor <= out.len());
        assert!(change.head <= out.len());
        (out, change.anchor, change.head)
    }

    fn run(
        source: &str,
        anchor: usize,
        head: usize,
        command: Command,
    ) -> Option<(String, usize, usize)> {
        let change = apply(source, anchor, head, command)?;
        Some(finish(source, change))
    }

    fn apply_ok(
        source: &str,
        anchor: usize,
        head: usize,
        command: Command,
    ) -> (String, usize, usize) {
        run(source, anchor, head, command).expect("expected a change")
    }

    #[test]
    fn bold_wraps_and_unwraps_selection() {
        assert_eq!(
            apply_ok("hello world", 0, 5, Command::Bold),
            ("**hello** world".to_string(), 2, 7)
        );
        assert_eq!(
            apply_ok("**hello** world", 2, 7, Command::Bold),
            ("hello world".to_string(), 0, 5)
        );
        assert_eq!(
            apply_ok("hello world", 5, 0, Command::Bold),
            ("**hello** world".to_string(), 7, 2)
        );
        assert_eq!(
            apply_ok("**hello** world", 7, 2, Command::Bold),
            ("hello world".to_string(), 5, 0)
        );
        // Selecting the markers too unwraps them.
        assert_eq!(
            apply_ok("**hello**", 0, 9, Command::Bold),
            ("hello".to_string(), 0, 5)
        );
    }

    #[test]
    fn italic_combines_with_bold() {
        assert_eq!(
            apply_ok("**hello**", 2, 7, Command::Italic),
            ("***hello***".to_string(), 3, 8)
        );
        assert_eq!(
            apply_ok("***hello***", 3, 8, Command::Italic),
            ("**hello**".to_string(), 2, 7)
        );
        assert_eq!(
            apply_ok("*hello*", 1, 6, Command::Italic),
            ("hello".to_string(), 0, 5)
        );
        assert_eq!(
            apply_ok("hello", 0, 5, Command::Italic),
            ("*hello*".to_string(), 1, 6)
        );
    }

    #[test]
    fn bold_on_italic_and_italic_on_bold() {
        assert_eq!(
            apply_ok("*hello*", 1, 6, Command::Bold),
            ("***hello***".to_string(), 3, 8)
        );
        assert_eq!(
            apply_ok("***hello***", 3, 8, Command::Bold),
            ("*hello*".to_string(), 1, 6)
        );
    }

    #[test]
    fn strike_wraps_and_unwraps() {
        assert_eq!(
            apply_ok("gone", 0, 4, Command::Strike),
            ("~~gone~~".to_string(), 2, 6)
        );
        assert_eq!(
            apply_ok("~~gone~~", 2, 6, Command::Strike),
            ("gone".to_string(), 0, 4)
        );
    }

    #[test]
    fn inline_caret_formats_word_or_inserts_pair() {
        assert_eq!(
            apply_ok("hello world", 2, 2, Command::Bold),
            ("**hello** world".to_string(), 4, 4)
        );
        assert_eq!(
            apply_ok("**hello** world", 4, 4, Command::Bold),
            ("hello world".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("", 0, 0, Command::Bold),
            ("****".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("a  b", 2, 2, Command::Italic),
            ("a ** b".to_string(), 3, 3)
        );
        assert_eq!(
            apply_ok("**hello world**", 5, 5, Command::Bold),
            ("hello world".to_string(), 3, 3)
        );
        assert_eq!(
            apply_ok("****", 2, 2, Command::Bold),
            ("".to_string(), 0, 0)
        );
    }

    #[test]
    fn inline_code_wraps_and_unwraps() {
        assert_eq!(
            apply_ok("let x = 1;", 0, 10, Command::InlineCode),
            ("`let x = 1;`".to_string(), 1, 11)
        );
        assert_eq!(
            apply_ok("`let x = 1;`", 1, 11, Command::InlineCode),
            ("let x = 1;".to_string(), 0, 10)
        );
        // Content with backticks gets a longer fence; padding is only needed
        // when the content starts or ends with a backtick.
        assert_eq!(
            apply_ok("a`b", 0, 3, Command::InlineCode),
            ("``a`b``".to_string(), 2, 5)
        );
        assert_eq!(
            apply_ok("`` a`b ``", 3, 6, Command::InlineCode),
            ("a`b".to_string(), 0, 3)
        );
        assert_eq!(
            apply_ok("`foo`", 0, 5, Command::InlineCode),
            ("foo".to_string(), 0, 3)
        );
        assert_eq!(
            apply_ok("`foo", 0, 4, Command::InlineCode),
            ("`` `foo ``".to_string(), 3, 7)
        );
        // Caret in code span unwraps it.
        assert_eq!(
            apply_ok("say `hi` now", 5, 5, Command::InlineCode),
            ("say hi now".to_string(), 4, 4)
        );
        // Empty pair between backticks removes.
        assert_eq!(
            apply_ok("``", 1, 1, Command::InlineCode),
            ("".to_string(), 0, 0)
        );
        // Caret in a word wraps it.
        assert_eq!(
            apply_ok("call foo now", 6, 6, Command::InlineCode),
            ("call `foo` now".to_string(), 7, 7)
        );
    }

    #[test]
    fn link_and_image_commands() {
        assert_eq!(
            apply_ok("site", 0, 4, Command::Link),
            ("[site](url)".to_string(), 7, 10)
        );
        assert_eq!(
            apply_ok("[site](url)", 0, 11, Command::Link),
            ("site".to_string(), 0, 4)
        );
        assert_eq!(
            apply_ok("", 0, 0, Command::Link),
            ("[text](url)".to_string(), 1, 5)
        );
        assert_eq!(
            apply_ok("", 0, 0, Command::Image),
            ("![alt](url)".to_string(), 2, 5)
        );
        assert_eq!(
            apply_ok("pic", 0, 3, Command::Image),
            ("![pic](url)".to_string(), 7, 10)
        );
        assert_eq!(
            apply_ok("![pic](url)", 0, 11, Command::Image),
            ("pic".to_string(), 0, 3)
        );
        // A selected URL becomes a link to itself.
        assert_eq!(
            apply_ok("https://example.com", 0, 19, Command::Link),
            (
                "[https://example.com](https://example.com)".to_string(),
                22,
                41
            )
        );
        // Converting between link and image.
        assert_eq!(
            apply_ok("[a](b)", 0, 6, Command::Image),
            ("![a](b)".to_string(), 0, 7)
        );
        assert_eq!(
            apply_ok("![a](b)", 0, 7, Command::Link),
            ("[a](b)".to_string(), 0, 6)
        );
    }

    #[test]
    fn headings_add_change_and_toggle() {
        assert_eq!(
            apply_ok("Title", 0, 0, Command::Heading(1)),
            ("# Title".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("Title", 0, 0, Command::Heading(2)),
            ("## Title".to_string(), 3, 3)
        );
        assert_eq!(
            apply_ok("## Title", 0, 0, Command::Heading(2)),
            ("Title".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("## Title", 0, 0, Command::Heading(1)),
            ("# Title".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("## Title", 3, 3, Command::Heading(0)),
            ("Title".to_string(), 0, 0)
        );
        assert_eq!(run("Title", 0, 0, Command::Heading(0)), None);
        assert_eq!(
            apply_ok("a\nb", 0, 3, Command::Heading(2)),
            ("## a\n## b".to_string(), 3, 9)
        );
        // Headings inside quotes and indented lines keep their prefix.
        assert_eq!(
            apply_ok("> Title", 2, 2, Command::Heading(1)),
            ("> # Title".to_string(), 4, 4)
        );
        assert_eq!(
            apply_ok("  Title", 2, 2, Command::Heading(1)),
            ("  # Title".to_string(), 4, 4)
        );
        assert_eq!(
            apply_ok("#", 1, 1, Command::Heading(0)),
            ("".to_string(), 0, 0)
        );
        // Headings go inside list markers, preserving the list item.
        assert_eq!(
            apply_ok("- item", 0, 0, Command::Heading(1)),
            ("- # item".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("- # item", 0, 0, Command::Heading(1)),
            ("- item".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("- [ ] item", 0, 0, Command::Heading(2)),
            ("- [ ] ## item".to_string(), 0, 0)
        );
    }

    #[test]
    fn bullets_convert_and_toggle() {
        assert_eq!(
            apply_ok("one\ntwo", 0, 7, Command::Bullet),
            ("- one\n- two".to_string(), 2, 11)
        );
        assert_eq!(
            apply_ok("- one\n- two", 2, 11, Command::Bullet),
            ("one\ntwo".to_string(), 0, 7)
        );
        assert_eq!(
            apply_ok("1. one\n2. two", 0, 13, Command::Bullet),
            ("- one\n- two".to_string(), 0, 11)
        );
        // Blank lines inside a selection are left alone.
        assert_eq!(
            apply_ok("one\n\ntwo", 0, 9, Command::Bullet),
            ("- one\n\n- two".to_string(), 2, 12)
        );
        // Indentation is preserved.
        assert_eq!(
            apply_ok("  one", 2, 2, Command::Bullet),
            ("  - one".to_string(), 4, 4)
        );
        // Existing bullet style is kept when converting tasks.
        assert_eq!(
            apply_ok("* [ ] one", 0, 0, Command::Bullet),
            ("* one".to_string(), 0, 0)
        );
        // Multi-space marker separators are preserved when converting.
        assert_eq!(
            apply_ok("-   foo", 4, 4, Command::Bullet),
            ("foo".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("-   foo", 0, 0, Command::Ordered),
            ("1.   foo".to_string(), 0, 0)
        );
    }

    #[test]
    fn ordered_lists_convert_number_and_toggle() {
        assert_eq!(
            apply_ok("one\ntwo\nthree", 0, 13, Command::Ordered),
            ("1. one\n2. two\n3. three".to_string(), 3, 22)
        );
        assert_eq!(
            apply_ok("1. one\n2. two", 3, 13, Command::Ordered),
            ("one\ntwo".to_string(), 0, 7)
        );
        // Converting a bullet keeps its marker separator and renumbers.
        assert_eq!(
            apply_ok("- one\n- two", 0, 11, Command::Ordered),
            ("1. one\n2. two".to_string(), 0, 13)
        );
        // Nested indentation restarts numbering.
        assert_eq!(
            apply_ok("a\n  b\nc", 0, 7, Command::Ordered),
            ("1. a\n  1. b\n2. c".to_string(), 3, 16)
        );
        // Ordered delimiter is preserved.
        assert_eq!(
            apply_ok("1) one\nfoo", 0, 10, Command::Ordered),
            ("1) one\n2. foo".to_string(), 0, 13)
        );
    }

    #[test]
    fn tasks_convert_toggle_and_remove() {
        assert_eq!(
            apply_ok("one\ntwo", 0, 7, Command::Task),
            ("- [ ] one\n- [ ] two".to_string(), 6, 19)
        );
        assert_eq!(
            apply_ok("- [ ] one\n- [x] two", 0, 19, Command::Task),
            ("- one\n- two".to_string(), 0, 11)
        );
        assert_eq!(
            apply_ok("1. [ ] one", 0, 10, Command::Task),
            ("1. one".to_string(), 0, 6)
        );
        // Mixed selection keeps existing task state.
        assert_eq!(
            apply_ok("- [x] done\nplain", 0, 16, Command::Task),
            ("- [x] done\n- [ ] plain".to_string(), 0, 22)
        );
        assert_eq!(
            apply_ok("- [ ] one\n- [x] two", 0, 19, Command::ToggleTask),
            ("- [x] one\n- [ ] two".to_string(), 0, 19)
        );
        assert_eq!(run("plain", 0, 0, Command::ToggleTask), None);
        // Ordered task keeps marker style.
        assert_eq!(
            apply_ok("1. foo", 0, 0, Command::Task),
            ("1. [ ] foo".to_string(), 0, 0)
        );
    }

    #[test]
    fn quote_toggles_and_preserves_indentation() {
        assert_eq!(
            apply_ok("one\ntwo", 0, 7, Command::Quote),
            ("> one\n> two".to_string(), 2, 11)
        );
        assert_eq!(
            apply_ok("> one\n> two", 2, 11, Command::Quote),
            ("one\ntwo".to_string(), 0, 7)
        );
        assert_eq!(
            apply_ok("> > deep", 4, 4, Command::Quote),
            ("> deep".to_string(), 2, 2)
        );
        assert_eq!(apply_ok("", 0, 0, Command::Quote), (">".to_string(), 1, 1));
        // Mixed selection quotes only the unquoted lines.
        assert_eq!(
            apply_ok("> one\ntwo", 0, 9, Command::Quote),
            ("> one\n> two".to_string(), 0, 11)
        );
        assert_eq!(
            apply_ok("  text", 2, 2, Command::Quote),
            (">   text".to_string(), 4, 4)
        );
    }

    #[test]
    fn fences_wrap_and_unwrap() {
        assert_eq!(
            apply_ok("code", 0, 4, Command::Fence),
            ("```\ncode\n```".to_string(), 4, 8)
        );
        assert_eq!(
            apply_ok("```\ncode\n```", 4, 8, Command::Fence),
            ("code\n".to_string(), 0, 4)
        );
        assert_eq!(
            apply_ok("```\ncode\n```", 0, 12, Command::Fence),
            ("code\n".to_string(), 0, 5)
        );
        // Content containing backticks gets a longer fence.
        assert_eq!(
            apply_ok("a ``` b", 0, 7, Command::Fence),
            ("````\na ``` b\n````".to_string(), 5, 12)
        );
        // Caret on an empty line wraps an empty block with the caret inside.
        assert_eq!(
            apply_ok("", 0, 0, Command::Fence),
            ("```\n\n```".to_string(), 4, 4)
        );
        // Fenced blocks protect Enter/Backspace from structural handling.
        assert_eq!(run("```\n- x\n```", 7, 7, Command::Enter), None);
        assert_eq!(run("```\n- x\n```", 6, 6, Command::Backspace), None);
    }

    #[test]
    fn rule_inserts_on_blank_or_after_line() {
        assert_eq!(
            apply_ok("a\n\nb", 2, 2, Command::Rule),
            ("a\n---\n\nb".to_string(), 6, 6)
        );
        assert_eq!(
            apply_ok("foo", 0, 0, Command::Rule),
            ("foo\n---\n".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("foo\nbar", 0, 0, Command::Rule),
            ("foo\n---\nbar".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("", 0, 0, Command::Rule),
            ("---\n".to_string(), 4, 4)
        );
    }

    #[test]
    fn enter_continues_lists_and_quotes() {
        assert_eq!(
            apply_ok("- one", 5, 5, Command::Enter),
            ("- one\n- ".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("- one", 3, 3, Command::Enter),
            ("- o\n- ne".to_string(), 6, 6)
        );
        assert_eq!(
            apply_ok("  - one", 7, 7, Command::Enter),
            ("  - one\n  - ".to_string(), 12, 12)
        );
        assert_eq!(apply_ok("- ", 2, 2, Command::Enter), ("".to_string(), 0, 0));
        assert_eq!(
            apply_ok("  - ", 4, 4, Command::Enter),
            ("".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("    - ", 6, 6, Command::Enter),
            ("  ".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("- [ ] one", 9, 9, Command::Enter),
            ("- [ ] one\n- [ ] ".to_string(), 16, 16)
        );
        assert_eq!(
            apply_ok("- [x] one", 9, 9, Command::Enter),
            ("- [x] one\n- [ ] ".to_string(), 16, 16)
        );
        assert_eq!(
            apply_ok("- [ ] ", 6, 6, Command::Enter),
            ("".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("1. one", 6, 6, Command::Enter),
            ("1. one\n2. ".to_string(), 10, 10)
        );
        assert_eq!(
            apply_ok("9) one", 6, 6, Command::Enter),
            ("9) one\n10) ".to_string(), 11, 11)
        );
        assert_eq!(
            apply_ok("> one", 5, 5, Command::Enter),
            ("> one\n> ".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("> - one", 7, 7, Command::Enter),
            ("> - one\n> - ".to_string(), 12, 12)
        );
        assert_eq!(apply_ok("> ", 2, 2, Command::Enter), ("".to_string(), 0, 0));
        assert_eq!(
            apply_ok("> > ", 4, 4, Command::Enter),
            ("> ".to_string(), 2, 2)
        );
        // Ordinary cases are left to input.
        assert_eq!(run("plain", 5, 5, Command::Enter), None);
        assert_eq!(run("- one", 5, 0, Command::Enter), None);
        assert_eq!(run("# title", 7, 7, Command::Enter), None);
    }

    #[test]
    fn enter_closes_unfinished_fence_opener() {
        assert_eq!(
            apply_ok("```rust", 7, 7, Command::Enter),
            ("```rust\n\n```".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("~~~rust", 7, 7, Command::Enter),
            ("~~~rust\n\n~~~".to_string(), 8, 8)
        );
        assert_eq!(
            apply_ok("````rust", 8, 8, Command::Enter),
            ("````rust\n\n````".to_string(), 9, 9)
        );
        // An existing closing fence is not doubled; input handles Enter.
        assert_eq!(run("```rust\ncode\n```", 7, 7, Command::Enter), None);
        assert_eq!(run("```rust\n\n```", 7, 7, Command::Enter), None);
        // Not at the end of the opener, or inside the unfinished block.
        assert_eq!(run("```rust", 3, 3, Command::Enter), None);
        assert_eq!(run("```rust\ncode", 12, 12, Command::Enter), None);
        // CRLF.
        assert_eq!(
            apply_ok("```rust\r\n", 7, 7, Command::Enter),
            ("```rust\r\n\r\n```\r\n".to_string(), 9, 9)
        );
    }

    #[test]
    fn enter_renumbers_following_ordered_items() {
        assert_eq!(
            apply_ok("1. one\n2. two\n3. three", 6, 6, Command::Enter),
            ("1. one\n2. \n3. two\n4. three".to_string(), 10, 10)
        );
        // Splitting mid-item keeps the remainder on the new item.
        assert_eq!(
            apply_ok("1. one\n2. two\n3. three", 4, 4, Command::Enter),
            ("1. o\n2. ne\n3. two\n4. three".to_string(), 8, 8)
        );
        // Repeated 1. lists are left alone.
        assert_eq!(
            apply_ok("1. one\n1. two\n1. three", 6, 6, Command::Enter),
            ("1. one\n2. \n1. two\n1. three".to_string(), 10, 10)
        );
        // Renumbering stops at a gap, blank line or different indent.
        assert_eq!(
            apply_ok("1. one\n2. two\n\n3. three", 6, 6, Command::Enter),
            ("1. one\n2. \n3. two\n\n3. three".to_string(), 10, 10)
        );
        assert_eq!(
            apply_ok("1. one\n  2. nested", 6, 6, Command::Enter),
            ("1. one\n2. \n  2. nested".to_string(), 10, 10)
        );
        // CRLF is preserved.
        assert_eq!(
            apply_ok("1. one\r\n2. two\r\n3. three", 6, 6, Command::Enter),
            ("1. one\r\n2. \r\n3. two\r\n4. three".to_string(), 11, 11)
        );
    }

    #[test]
    fn hard_break_inserts_two_spaces_and_newline() {
        assert_eq!(
            apply_ok("one two", 3, 3, Command::HardBreak),
            ("one  \n two".to_string(), 6, 6)
        );
        assert_eq!(
            apply_ok("one two", 0, 3, Command::HardBreak),
            ("  \n two".to_string(), 3, 3)
        );
        assert_eq!(
            apply_ok("one two\r\nthree", 3, 3, Command::HardBreak),
            ("one  \r\n two\r\nthree".to_string(), 7, 7)
        );
    }

    #[test]
    fn indent_and_outdent_selected_lines() {
        assert_eq!(
            apply_ok("one\ntwo", 0, 7, Command::Indent),
            ("  one\n  two".to_string(), 2, 11)
        );
        assert_eq!(
            apply_ok("  one\n  two", 2, 11, Command::Outdent),
            ("one\ntwo".to_string(), 0, 7)
        );
        assert_eq!(
            apply_ok("one\n\ntwo", 0, 9, Command::Indent),
            ("  one\n\n  two".to_string(), 2, 12)
        );
        assert_eq!(
            apply_ok("> one", 2, 2, Command::Indent),
            (">   one".to_string(), 4, 4)
        );
        assert_eq!(
            apply_ok(">   one", 4, 4, Command::Outdent),
            ("> one".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("\tone", 1, 1, Command::Outdent),
            ("one".to_string(), 0, 0)
        );
        assert_eq!(run("one", 0, 0, Command::Outdent), None);
        assert_eq!(
            apply_ok("", 0, 0, Command::Indent),
            ("  ".to_string(), 2, 2)
        );
    }

    #[test]
    fn backspace_removes_structural_prefixes() {
        assert_eq!(
            apply_ok("- one", 2, 2, Command::Backspace),
            ("one".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("- [ ] one", 6, 6, Command::Backspace),
            ("- one".to_string(), 2, 2)
        );
        assert_eq!(run("- [ ] one", 2, 2, Command::Backspace), None);
        assert_eq!(
            apply_ok("1. one", 3, 3, Command::Backspace),
            ("one".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("  - one", 4, 4, Command::Backspace),
            ("- one".to_string(), 2, 2)
        );
        assert_eq!(run("  - one", 2, 2, Command::Backspace), None);
        assert_eq!(
            apply_ok("# title", 2, 2, Command::Backspace),
            ("title".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("> quote", 2, 2, Command::Backspace),
            ("quote".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("> > deep", 4, 4, Command::Backspace),
            ("> deep".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("> - item", 4, 4, Command::Backspace),
            ("> item".to_string(), 2, 2)
        );
        assert_eq!(
            apply_ok("  text", 2, 2, Command::Backspace),
            ("text".to_string(), 0, 0)
        );
        assert_eq!(
            apply_ok("- # head", 4, 4, Command::Backspace),
            ("- head".to_string(), 2, 2)
        );
        // Ordinary backspace and selections are left to input.
        assert_eq!(run("plain", 0, 0, Command::Backspace), None);
        assert_eq!(run("plain", 3, 3, Command::Backspace), None);
        assert_eq!(run("plain", 0, 3, Command::Backspace), None);
        assert_eq!(run("- one", 2, 5, Command::Backspace), None);
    }

    #[test]
    fn utf8_offsets_are_preserved() {
        let source = "héllo wörld";
        let (out, anchor, head) = apply_ok(source, 0, 6, Command::Bold);
        assert_eq!(out, "**héllo** wörld");
        assert_eq!(&out[anchor..head], "héllo");
        let (out, anchor, head) = apply_ok(&out, anchor, head, Command::Bold);
        assert_eq!(out, source);
        assert_eq!(&out[anchor..head], "héllo");
    }

    #[test]
    fn crlf_line_endings_are_preserved() {
        let (out, _, _) = apply_ok("one\r\ntwo", 0, 8, Command::Bullet);
        assert_eq!(out, "- one\r\n- two");
        let (out, _, _) = apply_ok("one\r\ntwo", 0, 8, Command::Heading(2));
        assert_eq!(out, "## one\r\n## two");
        let (out, _, _) = apply_ok("one\r\ntwo", 0, 8, Command::Quote);
        assert_eq!(out, "> one\r\n> two");
        let (out, _, _) = apply_ok("- one\r\n", 5, 5, Command::Enter);
        assert_eq!(out, "- one\r\n- \r\n");
        let (out, _, _) = apply_ok("one\r\ntwo", 3, 3, Command::HardBreak);
        assert_eq!(out, "one  \r\n\r\ntwo");
        let (out, _, _) = apply_ok("one two\r\nthree", 3, 3, Command::HardBreak);
        assert_eq!(out, "one  \r\n two\r\nthree");
        let (out, _, _) = apply_ok("one\r\ntwo", 0, 8, Command::Fence);
        assert_eq!(out, "```\r\none\r\ntwo\r\n```");
    }

    #[test]
    fn selection_ending_at_next_line_start_excludes_that_line() {
        let (out, _, _) = apply_ok("one\ntwo", 0, 4, Command::Bullet);
        assert_eq!(out, "- one\ntwo");
    }

    #[test]
    fn invalid_offsets_are_clamped_to_char_boundaries() {
        let source = "héllo";
        // Offset 2 is inside 'é' (bytes 1..3); clamping moves to 1.
        let (out, _, _) = apply_ok(source, 2, 100, Command::Bold);
        assert_eq!(out, "h**éllo**");
        assert_eq!(run(source, 100, 200, Command::Heading(0)), None);
    }

    #[test]
    fn grid_is_reexported() {
        let source = "| A |\n| --- |\n| 1 |";
        let cells = super::grid(source).unwrap();
        assert_eq!(cells.len(), 2);
        assert_eq!(&source[cells[0][0].clone()], "A");
        assert_eq!(&source[cells[1][0].clone()], "1");
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn fuzz_command_utf8_boundaries_and_changes() {
        let alphabet = [
            "a", "b", " ", "\t", "\n", "\r\n", "\r", "*", "**", "_", "~", "~~", "`", "```", "#",
            "##", ">", "-", "+", "1.", "2)", "[", "]", "(", ")", "!", "|", "---", ":", "\\", "é",
            "中", "😀", "e\u{301}",
        ];
        let commands = [
            Command::Bold,
            Command::Italic,
            Command::Strike,
            Command::InlineCode,
            Command::Heading(0),
            Command::Heading(1),
            Command::Heading(2),
            Command::Heading(6),
            Command::Heading(9),
            Command::Bullet,
            Command::Ordered,
            Command::Task,
            Command::Quote,
            Command::Fence,
            Command::Link,
            Command::Image,
            Command::Rule,
            Command::Table,
            Command::ToggleTask,
            Command::AddRow,
            Command::RemoveRow,
            Command::AddColumn,
            Command::RemoveColumn,
            Command::AlignLeft,
            Command::AlignRight,
            Command::AlignCenter,
            Command::NextCell,
            Command::PreviousCell,
            Command::Enter,
            Command::HardBreak,
            Command::Indent,
            Command::Outdent,
            Command::Backspace,
        ];
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut checked = 0usize;
        for case in 0..250 {
            let pieces = (rng.next() % 24) as usize;
            let mut source = String::new();
            for _ in 0..pieces {
                let index = (rng.next() as usize) % alphabet.len();
                source.push_str(alphabet[index]);
            }
            if case % 7 == 0 {
                source.push_str("\n| A | B |\n| :--- | ---: |\n| 1 | 2 |\n");
            }
            let len = source.len();
            let pick = |rng: &mut Rng| -> usize {
                let raw = (rng.next() as usize) % (len + 4).max(1);
                if rng.next().is_multiple_of(3) {
                    raw
                } else {
                    raw.min(len)
                }
            };
            for &command in &commands {
                for round in 0..3 {
                    let anchor = pick(&mut rng);
                    let head = if round == 0 { anchor } else { pick(&mut rng) };
                    let Some(change) = apply(&source, anchor, head, command) else {
                        continue;
                    };
                    assert!(
                        change.range.start <= change.range.end && change.range.end <= source.len(),
                        "case {case} {command:?} range {:?} len {}",
                        change.range,
                        source.len()
                    );
                    assert!(
                        source.is_char_boundary(change.range.start)
                            && source.is_char_boundary(change.range.end),
                        "case {case} {command:?} non-boundary range {:?} source {source:?}",
                        change.range
                    );
                    let mut out = source.clone();
                    out.replace_range(change.range.clone(), &change.text);
                    assert!(
                        change.anchor <= out.len()
                            && change.head <= out.len()
                            && out.is_char_boundary(change.anchor)
                            && out.is_char_boundary(change.head),
                        "case {case} {command:?} selection {}..{} out {out:?} source {source:?}",
                        change.anchor,
                        change.head
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 1000, "fuzz exercised too few changes: {checked}");
    }
}
