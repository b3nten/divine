//! Table parsing, formatting, navigation and editing.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Alignment {
    Default,
    Left,
    Center,
    Right,
}

fn ends_with_unescaped_pipe(s: &str) -> bool {
    let trimmed = s.trim_end();
    if !trimmed.ends_with('|') {
        return false;
    }
    let mut backslashes = 0;
    for c in trimmed[..trimmed.len() - 1].chars().rev() {
        if c == '\\' {
            backslashes += 1;
        } else {
            break;
        }
    }
    backslashes % 2 == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CellSpan {
    raw: Range<usize>,
    content: Range<usize>,
}

fn row_cells(s: &str) -> Vec<CellSpan> {
    let bytes = s.as_bytes();
    let mut raw_segments: Vec<(usize, usize)> = Vec::new();
    let mut segment_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    let Some(c) = s[i..].chars().next() else {
                        break;
                    };
                    i += c.len_utf8();
                }
            }
            b'|' => {
                raw_segments.push((segment_start, i));
                i += 1;
                segment_start = i;
            }
            _ => {
                let Some(c) = s[i..].chars().next() else {
                    break;
                };
                i += c.len_utf8();
            }
        }
    }
    raw_segments.push((segment_start, s.len()));
    let starts_pipe = s.trim_start().starts_with('|');
    let ends_pipe = ends_with_unescaped_pipe(s);
    if starts_pipe
        && !raw_segments.is_empty()
        && s[raw_segments[0].0..raw_segments[0].1].trim().is_empty()
    {
        raw_segments.remove(0);
    }
    if ends_pipe
        && !raw_segments.is_empty()
        && s[raw_segments.last().unwrap().0..raw_segments.last().unwrap().1]
            .trim()
            .is_empty()
    {
        raw_segments.pop();
    }
    raw_segments
        .into_iter()
        .map(|(a, b)| {
            let raw = &s[a..b];
            let trimmed_start = raw.trim_start();
            let lead = raw.len() - trimmed_start.len();
            let trimmed = trimmed_start.trim_end();
            if trimmed.is_empty() {
                let pos = s[a..b].chars().next().map_or(a, |c| a + c.len_utf8());
                CellSpan {
                    raw: a..b,
                    content: pos..pos,
                }
            } else {
                let content_start = a + lead;
                let content_end = content_start + trimmed.len();
                CellSpan {
                    raw: a..b,
                    content: content_start..content_end,
                }
            }
        })
        .collect()
}

fn split_row_cells(s: &str) -> Vec<String> {
    row_cells(s)
        .into_iter()
        .map(|cell| s[cell.content].to_string())
        .collect()
}

fn parse_delimiter_cell(cell: &str) -> Option<Alignment> {
    let bytes = cell.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let left = bytes[0] == b':';
    let right = bytes[bytes.len() - 1] == b':';
    let start = usize::from(left);
    let end = if right && bytes.len() > start {
        bytes.len() - 1
    } else {
        bytes.len()
    };
    if end <= start || !bytes[start..end].iter().all(|&b| b == b'-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => Alignment::Center,
        (true, false) => Alignment::Left,
        (false, true) => Alignment::Right,
        (false, false) => Alignment::Default,
    })
}

fn parse_delimiter_row(s: &str) -> Option<Vec<Alignment>> {
    let cells = split_row_cells(s);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        aligns.push(parse_delimiter_cell(&cell)?);
    }
    Some(aligns)
}

fn format_table(rows: &[Vec<String>], aligns: &[Alignment]) -> Vec<String> {
    let ncols = rows
        .iter()
        .map(|row| row.len())
        .max()
        .unwrap_or(0)
        .max(aligns.len());
    if ncols == 0 {
        return Vec::new();
    }
    let aligns: Vec<Alignment> = (0..ncols)
        .map(|i| aligns.get(i).copied().unwrap_or(Alignment::Default))
        .collect();
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row.resize(ncols, String::new());
            row
        })
        .collect();
    let widths: Vec<usize> = (0..ncols)
        .map(|col| {
            let mut width = 0;
            for row in &rows {
                width = width.max(row[col].chars().count());
            }
            let minimum = match aligns[col] {
                Alignment::Default => 3,
                Alignment::Left | Alignment::Right => 4,
                Alignment::Center => 5,
            };
            width.max(minimum)
        })
        .collect();
    let format_row = |cells: &[String]| -> String {
        let padded: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(col, cell)| {
                let len = cell.chars().count();
                let pad = widths[col] - len;
                match aligns[col] {
                    Alignment::Right => format!("{}{}", " ".repeat(pad), cell),
                    Alignment::Center => {
                        let left = pad / 2;
                        let right = pad - left;
                        format!("{}{}{}", " ".repeat(left), cell, " ".repeat(right))
                    }
                    _ => format!("{}{}", cell, " ".repeat(pad)),
                }
            })
            .collect();
        format!("| {} |", padded.join(" | "))
    };
    let mut out = Vec::new();
    if rows.is_empty() {
        return out;
    }
    out.push(format_row(&rows[0]));
    let delimiter: Vec<String> = aligns
        .iter()
        .enumerate()
        .map(|(col, &align)| {
            let width = widths[col];
            match align {
                Alignment::Default => "-".repeat(width),
                Alignment::Left => format!(":{}", "-".repeat(width - 1)),
                Alignment::Right => format!("{}:", "-".repeat(width - 1)),
                Alignment::Center => format!(":{}:", "-".repeat(width - 2)),
            }
        })
        .collect();
    out.push(format!("| {} |", delimiter.join(" | ")));
    for row in &rows[1..] {
        out.push(format_row(row));
    }
    out
}

fn find_table_block(
    source: &str,
    all_lines: &[Line],
    line_idx: usize,
) -> Option<(usize, usize, usize)> {
    let has_pipe = |i: usize| -> bool {
        let content = line_content(source, all_lines[i]);
        split_prefix(content).rest.contains('|')
    };
    if !has_pipe(line_idx) {
        return None;
    }
    let mut first = line_idx;
    while first > 0 && has_pipe(first - 1) {
        first -= 1;
    }
    let mut last = line_idx;
    while last + 1 < all_lines.len() && has_pipe(last + 1) {
        last += 1;
    }
    let mut delimiter = None;
    for (j, &line) in all_lines.iter().enumerate().take(last + 1).skip(first + 1) {
        let content = line_content(source, line);
        let rest = split_prefix(content).rest;
        if parse_delimiter_row(rest).is_some() {
            delimiter = Some(j);
            break;
        }
    }
    let delimiter = delimiter?;
    let header = delimiter - 1;
    if line_idx < header || line_idx > last {
        return None;
    }
    Some((header, delimiter, last))
}

fn table_block_text(prefix: &str, formatted: &[String], eol: &str) -> String {
    let mut text = String::new();
    for (i, line) in formatted.iter().enumerate() {
        if i > 0 {
            text.push_str(eol);
        }
        text.push_str(prefix);
        text.push_str(line);
    }
    text
}

pub(super) fn table(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let (start, end, _) = normalize(anchor, head);
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if let Some(table) = table_info_at(source, &all_lines, start)
        && first >= table.header
        && last <= table.last
    {
        let rows = table_rows_strings(source, &all_lines, &table);
        let formatted = format_table(&rows, &table.aligns);
        let prefixes = table_prefixes(source, &all_lines, table.header, table.last);
        if prefixes.len() != formatted.len() {
            return None;
        }
        let new_contents: Vec<String> = prefixes
            .iter()
            .zip(&formatted)
            .map(|(prefix, row)| format!("{prefix}{row}"))
            .collect();
        return replace_table_mapped(source, &all_lines, &table, &new_contents, anchor, head);
    }
    let rows = vec![
        vec!["Column 1".to_string(), "Column 2".to_string()],
        vec![String::new(), String::new()],
    ];
    let formatted = format_table(&rows, &[Alignment::Default, Alignment::Default]);
    if start == end {
        let li = line_of(&all_lines, start);
        let line = all_lines[li];
        let content = line_content(source, line);
        let prefix = split_prefix(content);
        if prefix.rest.trim().is_empty() {
            let prefix_text = format!("{}{}{}", prefix.lead, prefix.quote, prefix.indent);
            let eol = preferred_eol(source, &all_lines, li);
            let text = table_block_text(&prefix_text, &formatted, eol);
            let sel_start = line.start + prefix_text.len() + 2;
            return Some(Change {
                range: line.start..line.content_end,
                text,
                anchor: sel_start,
                head: sel_start + "Column 1".len(),
            });
        }
    }
    let line = all_lines[last];
    let content = line_content(source, line);
    let prefix = split_prefix(content);
    let prefix_text = format!("{}{}{}", prefix.lead, prefix.quote, prefix.indent);
    let eol = preferred_eol(source, &all_lines, last);
    let block = table_block_text(&prefix_text, &formatted, eol);
    let (text, sel_start) = if line.end > line.content_end {
        (format!("{block}{eol}"), line.end + prefix_text.len() + 2)
    } else {
        (
            format!("{eol}{block}"),
            line.end + eol.len() + prefix_text.len() + 2,
        )
    };
    Some(Change {
        range: line.end..line.end,
        text,
        anchor: sel_start,
        head: sel_start + "Column 1".len(),
    })
}

// ---------------------------------------------------------------------------
// Table navigation and editing

#[derive(Clone, Debug)]
struct TableRowInfo {
    line: usize,
    cells: Vec<CellSpan>,
}

#[derive(Clone, Debug)]
struct TableInfo {
    header: usize,
    delimiter: usize,
    last: usize,
    ncols: usize,
    aligns: Vec<Alignment>,
    rows: Vec<TableRowInfo>,
    delimiter_cells: Vec<CellSpan>,
}

/// Parse one Markdown table block into each row's trimmed cell content ranges
/// (header and body, no separator row). Ranges are byte offsets local to
/// `source`. Returns `None` for a malformed table or inconsistent cell counts.
pub(crate) fn grid(source: &str) -> Option<Vec<Vec<Range<usize>>>> {
    let mut all_lines = lines(source);
    if all_lines.len() > 1 {
        let last = *all_lines.last().unwrap();
        if last.start == source.len()
            && last.content_end == source.len()
            && last.end == source.len()
        {
            all_lines.pop();
        }
    }
    if all_lines.len() < 2 {
        return None;
    }
    let header_rest = split_prefix(line_content(source, all_lines[0])).rest;
    if !header_rest.contains('|') {
        return None;
    }
    let header_cells = row_cells_absolute(source, all_lines[0]);
    if header_cells.is_empty() {
        return None;
    }
    let ncols = header_cells.len();
    let delimiter_rest = split_prefix(line_content(source, all_lines[1])).rest;
    if !delimiter_rest.contains('|') {
        return None;
    }
    let aligns = parse_delimiter_row(delimiter_rest)?;
    if aligns.len() != ncols {
        return None;
    }
    let mut rows = Vec::with_capacity(all_lines.len() - 1);
    rows.push(header_cells.into_iter().map(|cell| cell.content).collect());
    for &line in &all_lines[2..] {
        let rest = split_prefix(line_content(source, line)).rest;
        if !rest.contains('|') {
            return None;
        }
        let cells = row_cells_absolute(source, line);
        if cells.len() != ncols {
            return None;
        }
        rows.push(cells.into_iter().map(|cell| cell.content).collect());
    }
    Some(rows)
}

fn row_cells_absolute(source: &str, line: Line) -> Vec<CellSpan> {
    let content = line_content(source, line);
    let prefix = split_prefix(content);
    let rest_start = line.start + (content.len() - prefix.rest.len());
    row_cells(prefix.rest)
        .into_iter()
        .map(|cell| CellSpan {
            raw: (rest_start + cell.raw.start)..(rest_start + cell.raw.end),
            content: (rest_start + cell.content.start)..(rest_start + cell.content.end),
        })
        .collect()
}

fn table_info_at(source: &str, all_lines: &[Line], pos: usize) -> Option<TableInfo> {
    let li = line_of(all_lines, pos);
    let (header, delimiter, last) = find_table_block(source, all_lines, li)?;
    let delimiter_content = line_content(source, all_lines[delimiter]);
    let delimiter_rest = split_prefix(delimiter_content).rest;
    let mut aligns = parse_delimiter_row(delimiter_rest)?;
    let mut delimiter_cells = row_cells_absolute(source, all_lines[delimiter]);
    let mut row_lines = vec![header];
    row_lines.extend((delimiter + 1)..=last);
    let mut rows = Vec::with_capacity(row_lines.len());
    let mut ncols = aligns.len();
    for line_idx in row_lines {
        let line = all_lines[line_idx];
        let cells = row_cells_absolute(source, line);
        ncols = ncols.max(cells.len());
        rows.push(TableRowInfo {
            line: line_idx,
            cells,
        });
    }
    if ncols == 0 {
        return None;
    }
    aligns.resize(ncols, Alignment::Default);
    for row in &mut rows {
        let end = all_lines[row.line].content_end;
        while row.cells.len() < ncols {
            row.cells.push(CellSpan {
                raw: end..end,
                content: end..end,
            });
        }
    }
    let delimiter_end = all_lines[delimiter].content_end;
    while delimiter_cells.len() < ncols {
        delimiter_cells.push(CellSpan {
            raw: delimiter_end..delimiter_end,
            content: delimiter_end..delimiter_end,
        });
    }
    Some(TableInfo {
        header,
        delimiter,
        last,
        ncols,
        aligns,
        rows,
        delimiter_cells,
    })
}

fn locate_in_cells(cells: &[CellSpan], pos: usize) -> usize {
    if cells.is_empty() {
        return 0;
    }
    for (index, cell) in cells.iter().enumerate() {
        if pos >= cell.raw.start && pos <= cell.raw.end {
            return index;
        }
    }
    if pos < cells[0].raw.start {
        0
    } else {
        cells.len() - 1
    }
}

fn locate_table_cell(all_lines: &[Line], table: &TableInfo, pos: usize) -> Option<(usize, usize)> {
    let li = line_of(all_lines, pos);
    if li == table.delimiter {
        return Some((0, locate_in_cells(&table.delimiter_cells, pos)));
    }
    let row_pos = table.rows.iter().position(|row| row.line == li)?;
    let col = locate_in_cells(&table.rows[row_pos].cells, pos);
    Some((row_pos, col))
}

fn table_rows_strings(source: &str, all_lines: &[Line], table: &TableInfo) -> Vec<Vec<String>> {
    table
        .rows
        .iter()
        .map(|row| {
            let content = line_content(source, all_lines[row.line]);
            let rest = split_prefix(content).rest;
            let mut cells = split_row_cells(rest);
            cells.resize(table.ncols, String::new());
            cells
        })
        .collect()
}

fn table_prefixes(source: &str, all_lines: &[Line], header: usize, last: usize) -> Vec<String> {
    (header..=last)
        .map(|idx| {
            let content = line_content(source, all_lines[idx]);
            let prefix = split_prefix(content);
            format!("{}{}{}", prefix.lead, prefix.quote, prefix.indent)
        })
        .collect()
}

fn replace_lines_target(
    source: &str,
    all_lines: &[Line],
    first: usize,
    last: usize,
    new_contents: &[String],
    target: (usize, usize),
) -> Option<Change> {
    let (line_offset, col) = target;
    let (range, text, starts) =
        build_line_replacement(source, all_lines, first, last, new_contents);
    if source[range.clone()] == text {
        return None;
    }
    let idx = line_offset.min(new_contents.len().saturating_sub(1));
    let new_content = &new_contents[idx];
    let prefix = split_prefix(new_content);
    let prefix_len = new_content.len() - prefix.rest.len();
    let cells = row_cells(prefix.rest);
    let (start, end) = if cells.is_empty() {
        let pos = range.start + starts[idx] + new_content.len();
        (pos, pos)
    } else {
        let col = col.min(cells.len() - 1);
        let content = &cells[col].content;
        (
            range.start + starts[idx] + prefix_len + content.start,
            range.start + starts[idx] + prefix_len + content.end,
        )
    };
    Some(Change {
        range,
        text,
        anchor: start,
        head: end,
    })
}

fn table_rebuild(
    source: &str,
    all_lines: &[Line],
    header: usize,
    last: usize,
    prefixes: &[String],
    formatted: &[String],
    target: (usize, usize),
) -> Option<Change> {
    if prefixes.len() != formatted.len() {
        return None;
    }
    let new_contents: Vec<String> = prefixes
        .iter()
        .zip(formatted)
        .map(|(prefix, row)| format!("{prefix}{row}"))
        .collect();
    replace_lines_target(source, all_lines, header, last, &new_contents, target)
}

fn table_selection_change(caret: usize, cell: &CellSpan) -> Change {
    Change {
        range: caret..caret,
        text: String::new(),
        anchor: cell.content.start,
        head: cell.content.end,
    }
}

/// Rebuild a table that keeps the same rows and columns (formatting or
/// alignment), keeping the selection inside its cell at the same offset.
fn replace_table_mapped(
    source: &str,
    all_lines: &[Line],
    table: &TableInfo,
    new_contents: &[String],
    anchor: usize,
    head: usize,
) -> Option<Change> {
    let mut change = replace_lines(
        source,
        all_lines,
        table.header,
        table.last,
        new_contents,
        anchor,
        head,
    )?;
    let range_start = all_lines[table.header].start;
    let (_, _, starts) =
        build_line_replacement(source, all_lines, table.header, table.last, new_contents);
    let map_pos = |pos: usize| -> Option<usize> {
        let li = line_of(all_lines, pos);
        if li == table.delimiter {
            return None;
        }
        let row_pos = table.rows.iter().position(|row| row.line == li)?;
        let old_cells = &table.rows[row_pos].cells;
        let col = locate_in_cells(old_cells, pos);
        let old_content = &old_cells[col].content;
        let clamped = pos.clamp(old_content.start, old_content.end);
        let relative = clamped - old_content.start;
        let line_offset = if row_pos == 0 { 0 } else { row_pos + 1 };
        let new_content = new_contents.get(line_offset)?;
        let prefix = split_prefix(new_content);
        let prefix_len = new_content.len() - prefix.rest.len();
        let new_cells = row_cells(prefix.rest);
        if new_cells.is_empty() {
            return None;
        }
        let col = col.min(new_cells.len() - 1);
        let new_content_range = &new_cells[col].content;
        let new_len = new_content_range.end - new_content_range.start;
        Some(
            range_start
                + starts[line_offset]
                + prefix_len
                + new_content_range.start
                + relative.min(new_len),
        )
    };
    if let Some(mapped) = map_pos(anchor) {
        change.anchor = mapped;
    }
    if let Some(mapped) = map_pos(head) {
        change.head = mapped;
    }
    Some(change)
}

fn table_insert_row(
    source: &str,
    all_lines: &[Line],
    table: &TableInfo,
    after_row_pos: usize,
    target_col: usize,
) -> Option<Change> {
    let rows = table_rows_strings(source, all_lines, table);
    let header = rows[0].clone();
    let mut body: Vec<Vec<String>> = rows[1..].to_vec();
    let prefixes = table_prefixes(source, all_lines, table.header, table.last);
    let mut body_prefixes: Vec<String> = prefixes[2..].to_vec();
    let insert_body = if after_row_pos == 0 { 0 } else { after_row_pos };
    let new_prefix = if after_row_pos == 0 {
        prefixes[0].clone()
    } else {
        prefixes[2 + (after_row_pos - 1)].clone()
    };
    body.insert(insert_body, vec![String::new(); table.ncols]);
    body_prefixes.insert(insert_body, new_prefix);
    let mut table_rows = Vec::with_capacity(1 + body.len());
    table_rows.push(header);
    table_rows.extend(body);
    let formatted = format_table(&table_rows, &table.aligns);
    let mut new_prefixes = Vec::with_capacity(2 + body_prefixes.len());
    new_prefixes.push(prefixes[0].clone());
    new_prefixes.push(prefixes[1].clone());
    new_prefixes.extend(body_prefixes);
    let target_line_offset = 2 + insert_body;
    table_rebuild(
        source,
        all_lines,
        table.header,
        table.last,
        &new_prefixes,
        &formatted,
        (target_line_offset, target_col),
    )
}

pub(super) fn next_cell(source: &str, _anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (row_pos, col) = locate_table_cell(&all_lines, &table, head)?;
    if col + 1 < table.ncols {
        return Some(table_selection_change(
            head,
            &table.rows[row_pos].cells[col + 1],
        ));
    }
    if row_pos + 1 < table.rows.len() {
        return Some(table_selection_change(
            head,
            &table.rows[row_pos + 1].cells[0],
        ));
    }
    table_insert_row(source, &all_lines, &table, row_pos, 0)
}

pub(super) fn prev_cell(source: &str, _anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (row_pos, col) = locate_table_cell(&all_lines, &table, head)?;
    if col > 0 {
        return Some(table_selection_change(
            head,
            &table.rows[row_pos].cells[col - 1],
        ));
    }
    if row_pos > 0 {
        return Some(table_selection_change(
            head,
            &table.rows[row_pos - 1].cells[table.ncols - 1],
        ));
    }
    let last_row = table.rows.last()?;
    Some(table_selection_change(
        head,
        &last_row.cells[table.ncols - 1],
    ))
}

pub(super) fn add_row(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if first < table.header || last > table.last {
        return None;
    }
    let (row_pos, _) = locate_table_cell(&all_lines, &table, head)?;
    table_insert_row(source, &all_lines, &table, row_pos, 0)
}

pub(super) fn remove_row(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if first < table.header || last > table.last {
        return None;
    }
    let rows = table_rows_strings(source, &all_lines, &table);
    let header = rows[0].clone();
    let body: Vec<Vec<String>> = rows[1..].to_vec();
    let prefixes = table_prefixes(source, &all_lines, table.header, table.last);
    let body_prefixes: Vec<String> = prefixes[2..].to_vec();
    let mut select_header = false;
    let mut selected_body = vec![false; body.len()];
    for line_idx in first..=last {
        if line_idx == table.header || line_idx == table.delimiter {
            select_header = true;
        } else if line_idx > table.delimiter && line_idx <= table.last {
            let body_idx = line_idx - (table.delimiter + 1);
            if body_idx < selected_body.len() {
                selected_body[body_idx] = true;
            }
        }
    }
    let any_body = selected_body.iter().any(|&selected| selected);
    if !select_header && !any_body {
        return None;
    }
    let mut surviving_body = Vec::new();
    let mut surviving_prefixes = Vec::new();
    let mut first_removed_body = None;
    for (index, row) in body.into_iter().enumerate() {
        if selected_body[index] {
            if first_removed_body.is_none() {
                first_removed_body = Some(index);
            }
        } else {
            surviving_body.push(row);
            surviving_prefixes.push(body_prefixes[index].clone());
        }
    }
    let (new_header, new_body, new_body_prefixes) = if select_header {
        if surviving_body.is_empty() {
            return None;
        }
        (
            surviving_body.remove(0),
            surviving_body,
            if surviving_prefixes.is_empty() {
                Vec::new()
            } else {
                surviving_prefixes[1..].to_vec()
            },
        )
    } else {
        (header, surviving_body, surviving_prefixes)
    };
    let (_current_row, current_col) = locate_table_cell(&all_lines, &table, head)?;
    let total_new_rows = 1 + new_body.len();
    let target_row_pos = if select_header {
        0
    } else {
        let removed = first_removed_body.unwrap_or(0);
        (1 + removed).min(total_new_rows - 1)
    };
    let target_line_offset = if target_row_pos == 0 {
        0
    } else {
        target_row_pos + 1
    };
    let target_col = current_col.min(table.ncols - 1);
    let mut table_rows = Vec::with_capacity(1 + new_body.len());
    table_rows.push(new_header);
    table_rows.extend(new_body);
    let formatted = format_table(&table_rows, &table.aligns);
    let mut new_prefixes = Vec::with_capacity(2 + new_body_prefixes.len());
    new_prefixes.push(prefixes[0].clone());
    new_prefixes.push(prefixes[1].clone());
    new_prefixes.extend(new_body_prefixes);
    table_rebuild(
        source,
        &all_lines,
        table.header,
        table.last,
        &new_prefixes,
        &formatted,
        (target_line_offset, target_col),
    )
}

pub(super) fn add_column(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if first < table.header || last > table.last {
        return None;
    }
    let (row_pos, col) = locate_table_cell(&all_lines, &table, head)?;
    let mut rows = table_rows_strings(source, &all_lines, &table);
    let mut aligns = table.aligns.clone();
    let insert_col = col + 1;
    for row in &mut rows {
        row.resize(table.ncols, String::new());
        row.insert(insert_col, String::new());
    }
    aligns.insert(insert_col, Alignment::Default);
    let formatted = format_table(&rows, &aligns);
    let prefixes = table_prefixes(source, &all_lines, table.header, table.last);
    let target_line_offset = if row_pos == 0 { 0 } else { row_pos + 1 };
    table_rebuild(
        source,
        &all_lines,
        table.header,
        table.last,
        &prefixes,
        &formatted,
        (target_line_offset, insert_col),
    )
}

pub(super) fn remove_column(source: &str, anchor: usize, head: usize) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if first < table.header || last > table.last {
        return None;
    }
    if table.ncols <= 1 {
        return None;
    }
    let (row_pos, col) = locate_table_cell(&all_lines, &table, head)?;
    let mut rows = table_rows_strings(source, &all_lines, &table);
    let mut aligns = table.aligns.clone();
    for row in &mut rows {
        if col < row.len() {
            row.remove(col);
        }
    }
    aligns.remove(col);
    let formatted = format_table(&rows, &aligns);
    let prefixes = table_prefixes(source, &all_lines, table.header, table.last);
    let target_col = col.min(table.ncols - 2);
    let target_line_offset = if row_pos == 0 { 0 } else { row_pos + 1 };
    table_rebuild(
        source,
        &all_lines,
        table.header,
        table.last,
        &prefixes,
        &formatted,
        (target_line_offset, target_col),
    )
}

fn align(source: &str, anchor: usize, head: usize, alignment: Alignment) -> Option<Change> {
    let all_lines = lines(source);
    let table = table_info_at(source, &all_lines, head)?;
    let (first, last) = selected_line_range(&all_lines, anchor, head);
    if first < table.header || last > table.last {
        return None;
    }
    let (_row_pos, head_col) = locate_table_cell(&all_lines, &table, head)?;
    let rows = table_rows_strings(source, &all_lines, &table);
    let mut aligns = table.aligns.clone();
    let mut col_start = head_col;
    let mut col_end = head_col;
    if anchor != head {
        let (start, end, _) = normalize(anchor, head);
        if let (Some((_, first_col)), Some((_, last_col))) = (
            locate_table_cell(&all_lines, &table, start),
            locate_table_cell(&all_lines, &table, end),
        ) {
            col_start = first_col.min(last_col);
            col_end = first_col.max(last_col);
        }
    }
    if col_start >= aligns.len() {
        return None;
    }
    col_end = col_end.min(aligns.len() - 1);
    let target = if aligns[col_start..=col_end]
        .iter()
        .all(|&align| align == alignment)
    {
        Alignment::Default
    } else {
        alignment
    };
    for align in &mut aligns[col_start..=col_end] {
        *align = target;
    }
    let formatted = format_table(&rows, &aligns);
    let prefixes = table_prefixes(source, &all_lines, table.header, table.last);
    if prefixes.len() != formatted.len() {
        return None;
    }
    let new_contents: Vec<String> = prefixes
        .iter()
        .zip(&formatted)
        .map(|(prefix, row)| format!("{prefix}{row}"))
        .collect();
    replace_table_mapped(source, &all_lines, &table, &new_contents, anchor, head)
}

pub(super) fn align_left(source: &str, anchor: usize, head: usize) -> Option<Change> {
    align(source, anchor, head, Alignment::Left)
}

pub(super) fn align_right(source: &str, anchor: usize, head: usize) -> Option<Change> {
    align(source, anchor, head, Alignment::Right)
}

pub(super) fn align_center(source: &str, anchor: usize, head: usize) -> Option<Change> {
    align(source, anchor, head, Alignment::Center)
}

#[cfg(test)]
mod tests {
    use super::super::{Command, apply};
    use super::grid;

    fn run(
        source: &str,
        anchor: usize,
        head: usize,
        command: Command,
    ) -> Option<(String, usize, usize)> {
        let change = apply(source, anchor, head, command)?;
        assert!(change.range.start <= change.range.end);
        assert!(change.range.end <= source.len());
        assert!(source.is_char_boundary(change.range.start));
        assert!(source.is_char_boundary(change.range.end));
        let mut out = source.to_string();
        out.replace_range(change.range.clone(), &change.text);
        assert!(out.is_char_boundary(change.anchor));
        assert!(out.is_char_boundary(change.head));
        assert!(change.anchor <= out.len());
        assert!(change.head <= out.len());
        Some((out, change.anchor, change.head))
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
    fn table_inserts_and_formats() {
        let (out, anchor, head) = apply_ok("", 0, 0, Command::Table);
        assert_eq!(
            out,
            "| Column 1 | Column 2 |\n| -------- | -------- |\n|          |          |"
        );
        assert_eq!(&out[anchor..head], "Column 1");
        let formatted = apply_ok("|a|bb|\n|:--|--:|\n|ccc|d|", 0, 0, Command::Table);
        assert_eq!(
            formatted.0,
            "| a    |   bb |\n| :--- | ---: |\n| ccc  |    d |"
        );
        assert_eq!(run(&formatted.0, 0, 0, Command::Table), None);
        let centered = apply_ok("|a|\n|:-:|\n|bbb|", 0, 0, Command::Table);
        assert_eq!(centered.0, "|   a   |\n| :---: |\n|  bbb  |");
        assert_eq!(run(&centered.0, 0, 0, Command::Table), None);
        assert_eq!(
            apply_ok("foo", 0, 0, Command::Table).0,
            "foo\n| Column 1 | Column 2 |\n| -------- | -------- |\n|          |          |"
        );
        // Existing quote prefix is preserved.
        let quoted = apply_ok("> foo", 0, 0, Command::Table);
        assert!(quoted.0.starts_with("> foo\n> | Column 1 | Column 2 |"));
    }

    const TABLE: &str = "| A   | B   |\n| --- | --- |\n| 1   | 2   |";

    #[test]
    fn table_cell_navigation() {
        // Header A -> B -> first body cell -> next body cell.
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::NextCell),
            (TABLE.to_string(), 8, 9)
        );
        assert_eq!(
            apply_ok(TABLE, 8, 8, Command::NextCell),
            (TABLE.to_string(), 30, 31)
        );
        assert_eq!(
            apply_ok(TABLE, 30, 30, Command::NextCell),
            (TABLE.to_string(), 36, 37)
        );
        // Tab in the last cell appends a row and selects its first cell.
        assert_eq!(
            apply_ok(TABLE, 36, 36, Command::NextCell),
            (format!("{TABLE}\n|     |     |"), 44, 44)
        );
        // Shift+Tab goes backwards and wraps at the first cell.
        assert_eq!(
            apply_ok(TABLE, 36, 36, Command::PreviousCell),
            (TABLE.to_string(), 30, 31)
        );
        assert_eq!(
            apply_ok(TABLE, 30, 30, Command::PreviousCell),
            (TABLE.to_string(), 8, 9)
        );
        assert_eq!(
            apply_ok(TABLE, 8, 8, Command::PreviousCell),
            (TABLE.to_string(), 2, 3)
        );
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::PreviousCell),
            (TABLE.to_string(), 36, 37)
        );
        // Outside a table the navigation commands do nothing.
        assert_eq!(run("plain", 0, 0, Command::NextCell), None);
        assert_eq!(run("plain", 0, 0, Command::PreviousCell), None);
    }

    #[test]
    fn table_row_editing() {
        // Add row below header (before existing body).
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::AddRow),
            (
                "| A   | B   |\n| --- | --- |\n|     |     |\n| 1   | 2   |".to_string(),
                30,
                30
            )
        );
        // Add row below a body row.
        assert_eq!(
            apply_ok(TABLE, 36, 36, Command::AddRow),
            (format!("{TABLE}\n|     |     |"), 44, 44)
        );
        // Delete the body row; selection moves to the remaining row's cell.
        assert_eq!(
            apply_ok(TABLE, 30, 30, Command::RemoveRow),
            ("| A   | B   |\n| --- | --- |".to_string(), 2, 3)
        );
        // Deleting the header promotes the first body row.
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::RemoveRow),
            ("| 1   | 2   |\n| --- | --- |".to_string(), 2, 3)
        );
        // A header-only table cannot lose its header.
        assert_eq!(
            run("| A   | B   |\n| --- | --- |", 2, 2, Command::RemoveRow),
            None
        );
        // Selection spanning body rows removes them all.
        let two_body = "| A   |\n| --- |\n| 1   |\n| 2   |";
        assert_eq!(
            apply_ok(two_body, 18, 26, Command::RemoveRow),
            ("| A   |\n| --- |".to_string(), 2, 3)
        );
        assert_eq!(run("plain", 0, 0, Command::AddRow), None);
        assert_eq!(run("plain", 0, 0, Command::RemoveRow), None);
        // Table row edits preserve CRLF line endings.
        let crlf = "| A   | B   |\r\n| --- | --- |\r\n| 1   | 2   |";
        assert_eq!(
            apply_ok(crlf, 2, 2, Command::AddRow),
            (
                "| A   | B   |\r\n| --- | --- |\r\n|     |     |\r\n| 1   | 2   |".to_string(),
                32,
                32
            )
        );
    }

    #[test]
    fn table_column_editing_and_alignment() {
        // Add a column to the right of the caret's column.
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::AddColumn),
            (
                "| A   |     | B   |\n| --- | --- | --- |\n| 1   |     | 2   |".to_string(),
                8,
                8
            )
        );
        assert_eq!(
            apply_ok(TABLE, 36, 36, Command::AddColumn),
            (
                "| A   | B   |     |\n| --- | --- | --- |\n| 1   | 2   |     |".to_string(),
                54,
                54
            )
        );
        // Delete a column and select the cell that took its place.
        assert_eq!(
            apply_ok(TABLE, 30, 30, Command::RemoveColumn),
            ("| B   |\n| --- |\n| 2   |".to_string(), 18, 19)
        );
        assert_eq_delete_single_column();
        // Align the caret's column.
        assert_eq!(
            apply_ok(TABLE, 2, 2, Command::AlignCenter),
            (
                "|   A   | B   |\n| :---: | --- |\n|   1   | 2   |".to_string(),
                4,
                4
            )
        );
        assert_eq!(
            apply_ok(
                "|   A   | B   |\n| :---: | --- |\n|   1   | 2   |",
                10,
                10,
                Command::AlignRight
            ),
            (
                "|   A   |    B |\n| :---: | ---: |\n|   1   |    2 |".to_string(),
                13,
                13
            )
        );
        // Aligning an already aligned column again returns it to default.
        assert_eq!(
            apply_ok(
                "|   A   |    B |\n| :---: | ---: |\n|   1   |    2 |",
                13,
                13,
                Command::AlignRight
            ),
            (
                "|   A   | B   |\n| :---: | --- |\n|   1   | 2   |".to_string(),
                10,
                10
            )
        );
        assert_eq!(run("plain", 0, 0, Command::AlignLeft), None);
        assert_eq!(run("plain", 0, 0, Command::AddColumn), None);
        assert_eq!(run("plain", 0, 0, Command::RemoveColumn), None);
    }

    fn assert_eq_delete_single_column() {
        assert_eq!(
            run("| A   |\n| --- |\n| 1   |", 2, 2, Command::RemoveColumn),
            None
        );
    }

    #[test]
    fn grid_returns_trimmed_cell_ranges() {
        let source = "| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |";
        let cells = grid(source).unwrap();
        assert_eq!(cells.len(), 3);
        let values: Vec<Vec<&str>> = cells
            .iter()
            .map(|row| row.iter().map(|range| &source[range.clone()]).collect())
            .collect();
        assert_eq!(values, vec![vec!["A", "B"], vec!["1", "2"], vec!["3", "4"]]);
        assert_eq!(cells[0][0], 2..3);
        assert_eq!(cells[0][1], 6..7);
        // Header-only tables, trailing newlines and CRLF are accepted.
        let header_only = "| A |\n| --- |\n";
        let cells = grid(header_only).unwrap();
        assert_eq!(cells.len(), 1);
        assert_eq!(&header_only[cells[0][0].clone()], "A");
        let crlf = "| A | B |\r\n| --- | --- |\r\n| 1 | 2 |\r\n";
        let cells = grid(crlf).unwrap();
        assert_eq!(cells.len(), 2);
        assert_eq!(&crlf[cells[0][1].clone()], "B");
        assert_eq!(&crlf[cells[1][0].clone()], "1");
        // Quote prefixes are included in the local offsets.
        let quoted = "> | A |\n> | --- |\n> | 1 |";
        let cells = grid(quoted).unwrap();
        assert_eq!(&quoted[cells[0][0].clone()], "A");
        assert_eq!(&quoted[cells[1][0].clone()], "1");
    }

    #[test]
    fn grid_empty_cells_have_valid_utf8_offsets() {
        let source = "| A |　|\n| --- | --- |\n|  | x |";
        let cells = grid(source).unwrap();
        assert_eq!(cells[0][0], 2..3);
        assert_eq!(cells[0][1], 8..8);
        assert_eq!(cells[1][0], 26..26);
        assert_eq!(&source[cells[1][1].clone()], "x");
        for row in &cells {
            for range in row {
                assert!(source.is_char_boundary(range.start));
                assert!(source.is_char_boundary(range.end));
                let _ = &source[range.clone()];
            }
        }
        let empty_source = "|　|\n| --- |\n|　|";
        let empty = grid(empty_source).unwrap();
        assert_eq!(empty, vec![vec![4..4], vec![18..18]]);
        for row in &empty {
            for range in row {
                assert!(empty_source.is_char_boundary(range.start));
            }
        }
    }

    #[test]
    fn grid_rejects_malformed_tables() {
        assert_eq!(grid(""), None);
        assert_eq!(grid("| A |"), None);
        assert_eq!(grid("| A |\n| --- |\n| 1 | 2 |"), None);
        assert_eq!(grid("| A | B |\n| --- |\n| 1 | 2 |"), None);
        assert_eq!(grid("| A |\n| --- |\nplain"), None);
        assert_eq!(grid("| A |\n| nope |\n| 1 |"), None);
        assert_eq!(grid("A\n---"), None);
        assert_eq!(grid("| A | B |\n| --- | --- |\n\n"), None);
        assert_eq!(grid("| A | B |\n| --- | --- |\n| 1 |"), None);
        assert_eq!(grid("| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 |"), None);
    }
}
