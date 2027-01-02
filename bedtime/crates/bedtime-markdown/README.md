# bedtime-markdown

Markdown document editing and preview for workbench apps. bEd opens `.md`,
`.markdown`, `.mdown`, `.mkd` and `.mkdn` in **Markdown Editor**. Open With
also offers the plain **Text Editor** and the standalone **Markdown Preview**.

## Writing

- **Live** renders the document. Click to edit a block. The current block
  exposes its source syntax, including incomplete markup. Inline emphasis,
  strike and code delimiters appear as the caret or selection reaches them.
  Click a rendered checkbox to toggle that task, or a heading triangle to
  fold a section. Cmd/Ctrl-click a link to follow it.
- **Source** is `bedtime-code`'s text editor, with its usual editing tools.
  Files over 2 MiB or 25,000 lines use Source automatically to avoid laying out
  the entire document.
- **Reading** is the rendered, non-editing view. Links follow a click here.
  Relative links open in the app, `#anchors` jump to headings and external
  links open in the browser. Local images are resolved beside the document.

Move over the document to show the floating controls at the bottom. The
pencil, code and book icons switch modes. In Live, use the formatting icons,
**Format** (three dots), context menu or command palette. `Primary` is Cmd on
macOS, Ctrl elsewhere.

| Shortcut | Action |
| --- | --- |
| Primary+B / Primary+I | Bold / italic |
| Primary+Shift+X | Strikethrough |
| Primary+K | Link |
| Enter | Continue or exit a list or quote; complete an opening code fence |
| Shift+Enter | Insert a Markdown hard break |
| Tab / Shift+Tab | Indent / outdent, or move between table cells |
| Primary+F | Find, with optional replacement |

Paste a web URL over selected text to make a link. Drop an image to insert a
reference without moving the file. Put the caret in an inline link, image or
fenced block for additional toolbar controls. Use the table menu to change
alignment or add and remove rows and columns. Selecting across cell boundaries,
or editing a table that doesn't fit the grid, exposes the table source.

Settings → Markdown controls the Live column width, text scale and formatting
toolbar. Formatting actions have `keys.markdown.*` key overrides. Numbered
layout shortcuts are left alone.

## Installing

Install the code and Markdown plugins after workbench documents. The reusable
plugin keeps the plain text editor as the default; bEd opts into Live:

```rust,ignore
app.add_plugins((CodePlugin, MarkdownPlugin))
    .set_default_viewer::<MarkdownEditorPanel>(MARKDOWN);
```

All views use the same `TextBuffer` document, revision journal and undo
history, including unsaved edits. Live uses `draw_text_surface` to share the
source editor's input, selection, search and workbench session. Formatting
commands replace UTF-8 byte ranges, not a serialization of the rendered tree.
`MarkdownView::new_mapped` in `bedtime-ui` adds source ranges and hit testing
only for callers that request them. Chat and tooltips remain read-only.

```sh
cargo test --locked -p bedtime-markdown
cargo test --locked -p bedtime-ui --all-features markdown::
python3 tools/bed.py run tests/automation/markdown_editor.py tests/automation/previews.py
```
