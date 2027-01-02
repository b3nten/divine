"""Previews: the file explorer's Open With shows Markdown rendered (with its
images) and JSON/TOML as trees, in the editor's area (the largest other than
the explorer's), following edits. Markdown opens in the Markdown Editor
(Live mode); Markdown Preview and the classic Text Editor are in Open With."""
import shutil
import tempfile
from pathlib import Path
from bed import Bed


def until(bed, check, what):
    for _ in range(300):
        if check():
            return
        bed.wait(5)
    bed.screenshot("previews-failed")
    raise AssertionError(f"never: {what}")


def tabs(bed, name):
    """`name`'s tabs, left to right: its Markdown Editor's, then its other viewer's.
    (Buttons: the status bar falls back to a focused panel's title as a label.)"""
    return sorted(bed.find_all(name, role="Button"), key=lambda widget: widget["rect"][0])[1:]


def focus_editor(bed, name):
    """Show `name`'s editor (its first tab), switch a Markdown Editor to Source
    mode, and click into its text editor."""
    tab = tabs(bed, name)[0]
    bed.click(tab)
    x, _, _, y = tab["rect"]
    bed.move(x + 60, y + 100)
    bed.wait(10)
    if bed.exists("Source", role="RadioButton"):
        bed.click("Source", role="RadioButton")
    until(bed, lambda: any(w["role"] == "TextInput" and w.get("value") for w in bed.widgets()),
          "the editor shows its text")
    editor = next(w for w in bed.widgets() if w["role"] == "TextInput" and w.get("value"))
    x0, y0, x1, y1 = editor["rect"]
    bed.click((x0 + 40, y0 + 20))


def show_view(bed, name):
    """Show `name`'s other viewer (its last tab)."""
    bed.click(tabs(bed, name)[-1])


def row(bed, name):
    """The tree's row (tabs with the same name are further right)."""
    return min(bed.find_all(name, role="Button"), key=lambda widget: widget["rect"][0])


def open_with(bed, name, viewer):
    """`name` in another viewer, from the explorer's menu."""
    bed.click(row(bed, name), button="Right")
    until(bed, lambda: bed.exists("Open With ⏵"), "the row's menu opens")
    bed.click(bed.find("Open With ⏵"))
    until(bed, lambda: bed.exists(viewer), "Open With lists the viewer")
    bed.click(bed.find(viewer))


README = """# Previews

Some *emphasis*, **strong** text, `inline code` and [a link](#usage).

![A sample picture](images/sample.png)

- [x] done
- [ ] not yet
  - nested

> [!NOTE]
> A callout.

## Usage

```rust
fn main() {
    println!("hello");
}
```

| Name | Value |
|------|------:|
| one  |     1 |
"""

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / "README.md").write_text(README)
    (root / "images").mkdir()
    shutil.copy(Path(__file__).resolve().parents[1] / "fixtures" / "images" / "sample.png",
                root / "images" / "sample.png")
    (root / "data.json").write_text(
        '{"name": "bed", "version": 3, "tags": ["editor", "bevy"], "nested": {"deep": {"x": null}}}'
    )
    (root / "config.toml").write_text(
        'title = "bEd"\nwhen = 2026-11-02\n\n[server]\nport = 8080\n\n[[plugins]]\nname = "git"\n'
    )

    with Bed(folder) as bed:
        until(bed, lambda: bed.exists("README.md"), "the root is listed")

        # Markdown opens in the Markdown Editor (Live mode), then its preview
        # beside it via Open With.
        bed.click(row(bed, "README.md"))
        until(bed, lambda: len(bed.find_all("README.md")) >= 2, "README.md opens in the Markdown Editor")
        until(bed, lambda: bed.exists("Live", role="RadioButton"), "the Markdown Editor shows")
        assert bed.find("Live", role="RadioButton")["toggled"] == "True", "Live is the default mode"
        open_with(bed, "README.md", "Markdown Preview")
        until(bed, lambda: bed.exists(contains="Some emphasis, strong text"), "the preview renders")
        assert bed.exists(contains="println!"), "the code block shows"
        until(bed, lambda: bed.exists("A sample picture", role="Image"), "the image shows")
        bed.wait(30)
        bed.screenshot("previews-markdown")
        assert not bed.status()["errors"], bed.status()["errors"]

        # Typing in the editor's Source mode shows in the preview.
        focus_editor(bed, "README.md")
        bed.key("Primary+A")
        bed.type("Typed live. ")
        show_view(bed, "README.md")
        until(bed, lambda: bed.exists(contains="Typed live."), "the preview follows the edit")

        # JSON as a tree: top-level containers open, deeper ones closed.
        bed.click(row(bed, "data.json"))
        until(bed, lambda: len(bed.find_all("data.json")) >= 2, "data.json opens")
        open_with(bed, "data.json", "Tree View")
        until(bed, lambda: bed.exists("tags: 2 items"), "the JSON tree shows")
        assert bed.exists("0: editor"), "open arrays list their items"
        assert bed.exists("deep: 1 key") and not bed.exists("x: null"), "deeper levels start closed"
        bed.click(bed.find("deep: 1 key"))
        until(bed, lambda: bed.exists("x: null"), "a click opens a table")
        bed.screenshot("previews-json")
        assert not bed.status()["errors"], bed.status()["errors"]

        # TOML, and an edit that doesn't parse keeps the last tree.
        bed.click(row(bed, "config.toml"))
        until(bed, lambda: len(bed.find_all("config.toml")) >= 2, "config.toml opens")
        open_with(bed, "config.toml", "Tree View")
        until(bed, lambda: bed.exists("port: 8080"), "the TOML tree shows")
        assert bed.exists("when: 2026-11-02"), "dates show"
        assert bed.exists("plugins: 1 item"), "arrays of tables are arrays"
        focus_editor(bed, "config.toml")
        bed.type("= broken")
        show_view(bed, "config.toml")
        until(bed, lambda: bed.exists(contains="Showing the last version that parsed"),
              "a parse error is reported")
        assert bed.exists("port: 8080"), "the last tree stays"
        bed.screenshot("previews-toml")
        assert not bed.status()["errors"], bed.status()["errors"]
