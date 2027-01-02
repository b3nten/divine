"""Markdown Editor: Markdown files open in the Markdown Editor in Live mode
(rendered and editable); the Live/Source/Reading switcher moves between the
rendered editor, the raw text editor and read-only reading; formatting and
undo edit the shared document; the classic Text Editor and Markdown Preview
stay in Open With."""
import tempfile
import time
from pathlib import Path
from bed import Bed


def until(bed, check, what, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if check():
            return
        bed.wait(10)
    bed.screenshot("markdown-editor-failed")
    raise AssertionError(f"never: {what}")


def row(bed, name):
    """The tree's row (its tab buttons are further right)."""
    return min(bed.find_all(name, role="Button"), key=lambda widget: widget["rect"][0])


def tabs(bed, name):
    """`name`'s tab buttons, left to right (its explorer row is leftmost)."""
    return sorted(bed.find_all(name, role="Button"), key=lambda widget: widget["rect"][0])[1:]


def mode(bed):
    """The selected Markdown mode."""
    for widget in bed.find_all(role="RadioButton"):
        if widget.get("label") in ("Live", "Source", "Reading") and widget.get("toggled") == "True":
            return widget["label"]
    return None


def text_input(bed):
    """The code editor's text widget (Source mode or the classic editor)."""
    return next((w for w in bed.widgets()
                 if w["role"] == "TextInput" and w.get("value") is not None), None)


def editor_value(bed):
    widget = text_input(bed)
    return None if widget is None else widget.get("value")


def click_in_rendered(bed, text):
    """Click at the start of rendered `text` to put the live caret there."""
    widget = bed.find(contains=text)
    x0, y0, x1, y1 = widget["rect"]
    bed.click((x0 + 1, (y0 + y1) / 2))
    bed.wait(3)


def type_lines(bed, text):
    """Type `text` a line at a time (egui drops newlines in text events)."""
    for index, line in enumerate(text.split("\n")):
        if index:
            bed.key("Enter")
        if line:
            bed.type(line)


def open_with(bed, name, viewer):
    bed.click(row(bed, name), button="Right")
    until(bed, lambda: bed.exists("Open With ⏵"), "the row's menu opens")
    bed.click(bed.find("Open With ⏵"))
    until(bed, lambda: bed.exists(viewer), f"Open With lists {viewer}")
    bed.click(bed.find(viewer))


NOTES = """# Field notes

A *rendered* paragraph with **bold** text.

- [ ] first task
- [x] done task
"""

SOURCE_TEXT = "# Source edit\n\nChanged *in source* — héllo 🌍.\n"
CLASSIC_TEXT = "# Classic edit\n\nFrom the *Text Editor*.\n"

with tempfile.TemporaryDirectory() as folder:
    notes = Path(folder) / "notes.md"
    notes.write_text(NOTES)

    with Bed(folder) as bed:
        until(bed, lambda: bed.exists("notes.md"), "the root is listed")

        # A click opens Markdown in bEd's default Markdown Editor, Live mode.
        bed.click(row(bed, "notes.md"))
        until(bed, lambda: bed.exists(contains="A rendered paragraph with bold text."),
              "notes.md renders in the Markdown Editor")
        # Hover inside the panel so the floating toolbar fades in.
        x0, y0, x1, y1 = bed.find(contains="A rendered paragraph")["rect"]
        bed.move((x0 + x1) / 2, (y0 + y1) / 2)
        bed.wait(15)
        until(bed, lambda: mode(bed) == "Live", "Live mode is selected")
        for label in ("Live", "Source", "Reading"):
            assert bed.exists(label, role="RadioButton"), f"the mode switcher has {label}"
        assert bed.exists("Bold", role="Button"), "the Live formatting toolbar shows"
        assert not bed.exists(contains="min read")
        assert bed.find("Bold", role="Button")["rect"][1] > y1
        bed.screenshot("markdown-editor-live")

        # Clicking rendered text edits there; typing renders and saves live.
        click_in_rendered(bed, "A rendered paragraph")
        bed.type("live ")
        until(bed, lambda: bed.exists(contains="live A"),
              "typing in Live mode renders")
        bed.key("Primary+S")
        until(bed, lambda: "live A *rendered* paragraph with **bold** text." in notes.read_text(),
              "the Live edit saves")

        # Undo and redo edit the shared document.
        bed.key("Primary+Z")
        until(bed, lambda: bed.exists(contains="rendered")
              and not bed.exists(contains="live A"), "undo removes the Live edit")
        bed.key("Primary+Shift+Z")
        until(bed, lambda: bed.exists(contains="live A"), "redo restores it")

        # Select the first character and format it with the Bold button.
        click_in_rendered(bed, "live A")
        bed.key("Shift+Right")
        bed.wait(3)
        bed.click("Bold", role="Button")
        until(bed, lambda: bed.exists(contains="**l**ive")
              or "**l**ive A *rendered*" in notes.read_text(),
              "Bold wraps the selection")
        bed.key("Primary+S")
        until(bed, lambda: "**l**ive A *rendered* paragraph with **bold** text." in notes.read_text(),
              "the Bold edit saves")
        bed.key("Primary+Z")
        bed.wait(5)
        bed.key("Primary+S")
        until(bed, lambda: "live A *rendered* paragraph with **bold** text." in notes.read_text()
              and "**l**ive" not in notes.read_text(), "undo reverts the formatting")

        # Source mode is the real text editor over the same buffer.
        bed.click("Source", role="RadioButton")
        until(bed, lambda: mode(bed) == "Source", "Source is selected")
        until(bed, lambda: (editor_value(bed) or "").startswith("# Field notes"),
              "Source shows the raw Markdown")
        bed.click(text_input(bed))
        bed.key("Primary+A")
        type_lines(bed, SOURCE_TEXT)
        until(bed, lambda: "Changed *in source*" in (editor_value(bed) or ""),
              "Source edits the text")
        bed.key("Primary+S")
        until(bed, lambda: notes.read_text() == SOURCE_TEXT, "the Source edit saves")
        bed.screenshot("markdown-editor-source")

        # Back to Live: the rendered document follows the shared buffer.
        bed.click("Live", role="RadioButton")
        until(bed, lambda: mode(bed) == "Live", "Live is selected again")
        until(bed, lambda: bed.exists(contains="Changed")
              and bed.exists(contains="héllo 🌍"), "Live renders the Source edit")
        assert bed.exists("Bold", role="Button"), "the toolbar returns in Live"

        # Reading is rendered and read-only: typing changes nothing.
        bed.click("Reading", role="RadioButton")
        until(bed, lambda: mode(bed) == "Reading", "Reading is selected")
        until(bed, lambda: bed.exists(contains="héllo 🌍"), "Reading renders the document")
        assert not bed.exists("Bold", role="Button"), "Reading has no formatting toolbar"
        bed.type("not saved")
        bed.wait(10)
        assert notes.read_text() == SOURCE_TEXT, "Reading ignores typing"
        assert not bed.exists(contains="not saved"), "Reading doesn't show typed text"
        bed.screenshot("markdown-editor-reading")

        # Format Unicode text in Live mode.
        bed.click("Live", role="RadioButton")
        until(bed, lambda: mode(bed) == "Live" and bed.exists("Bold", role="Button"),
              "back to Live")
        click_in_rendered(bed, "Changed")
        bed.key("Shift+Right")
        bed.wait(3)
        bed.key("Primary+B")
        until(bed, lambda: bed.exists(contains="**C**hanged"), "Bold shortcut formats the selection")
        bed.key("Primary+S")
        until(bed, lambda: "**C**hanged *in source* — héllo 🌍." in notes.read_text(),
              "Bold formats the Unicode paragraph")
        bed.key("Primary+Z")
        bed.wait(5)
        bed.key("Primary+S")
        until(bed, lambda: "Changed *in source* — héllo 🌍." in notes.read_text()
              and "**C**hanged" not in notes.read_text(),
              "undo removes the Unicode formatting")

        # Open With still offers the classic Text Editor and Markdown Preview.
        bed.click(row(bed, "notes.md"), button="Right")
        until(bed, lambda: bed.exists("Open With ⏵"), "the row's menu opens")
        bed.click(bed.find("Open With ⏵"))
        until(bed, lambda: bed.exists("Markdown Editor") and bed.exists("Markdown Preview")
              and bed.exists("Text Editor"), "Open With lists every Markdown viewer")
        bed.click(bed.find("Text Editor"))
        until(bed, lambda: len(tabs(bed, "notes.md")) >= 2, "the classic Text Editor opens")
        until(bed, lambda: (editor_value(bed) or "").startswith("# Source edit"),
              "the classic Text Editor shows the same document")
        bed.click(text_input(bed))
        bed.key("Primary+A")
        type_lines(bed, CLASSIC_TEXT)
        until(bed, lambda: "Classic edit" in (editor_value(bed) or ""),
              "the classic editor edits the text")
        bed.key("Primary+S")
        until(bed, lambda: notes.read_text() == CLASSIC_TEXT, "the classic edit saves")

        # The Markdown Editor tab follows the classic editor's edit.
        bed.click(tabs(bed, "notes.md")[0])
        until(bed, lambda: bed.exists("Live", role="RadioButton"), "the Markdown Editor tab shows")
        until(bed, lambda: bed.exists(contains="Classic edit")
              and bed.exists(contains="Text Editor"),
              "the Markdown Editor follows the shared edit")

        # Markdown Preview opens in Open With and shows the shared document.
        open_with(bed, "notes.md", "Markdown Preview")
        until(bed, lambda: len(tabs(bed, "notes.md")) >= 3, "Markdown Preview opens")
        until(bed, lambda: bed.exists(contains="From the Text Editor"),
              "Markdown Preview renders the shared document")
        bed.wait(20)
        bed.screenshot("markdown-editor-preview")
        assert not bed.status()["errors"], bed.status()["errors"]

print("ok")
