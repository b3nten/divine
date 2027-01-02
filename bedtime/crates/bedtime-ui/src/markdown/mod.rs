//! Markdown (feature `markdown`): `parse` reads it into blocks and runs, and
//! `MarkdownView` draws them, as a document or compact (tooltips).
mod parse;
mod view;
pub use parse::{
    Block, Callout, Code, Item, Markdown, Run, SourceMap, SourceSegment, Style, parse,
    parse_mapped, slug,
};
pub use view::{BlockDraw, BlockHit, MarkdownStyle, MarkdownView, percent_decode, source_path};
