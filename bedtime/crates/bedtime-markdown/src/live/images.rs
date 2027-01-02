//! Image drops insert references. Never copy, relocate or rename the file.
use bedtime_ui::egui;
use bedtime_workbench::PanelFactoryPayload;
use std::path::{Path, PathBuf};

fn image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        })
}

fn reference(base: Option<&Path>, path: &Path) -> Option<String> {
    let mut relative = path.to_path_buf();
    if let Some(base) = base
        && let Some(parent) = base.ancestors().find(|p| path.starts_with(p))
    {
        let mut name = PathBuf::new();
        for _ in base.strip_prefix(parent).ok()?.components() {
            name.push("..");
        }
        relative = name.join(path.strip_prefix(parent).ok()?);
    }
    let mut url = String::new();
    for byte in relative.to_str()?.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(url, "%{byte:02X}").unwrap();
        }
    }
    let label = path
        .file_stem()?
        .to_str()?
        .replace(['\n', '\r'], " ")
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]");
    Some(format!("![{label}]({url})"))
}

pub(super) fn dropped(ui: &egui::Ui, base: Option<&Path>) -> Option<String> {
    let mut links = Vec::new();
    let reserve = ui.input_mut(|i| {
        i.raw.dropped_files.retain(|file| {
            if image(file.path())
                && let Some(link) = reference(base, file.path())
            {
                links.push(link);
                false
            } else {
                true
            }
        });
        i.raw.dropped_files.is_empty()
            && (!links.is_empty()
                || i.raw
                    .hovered_files
                    .iter()
                    .any(|f| f.path.as_deref().is_none_or(image)))
    });
    if reserve {
        PanelFactoryPayload::reserve_for_content(ui.ctx());
    }
    (!links.is_empty()).then(|| links.join(" "))
}

#[test]
fn image_links_are_relative_and_escape_markdown_and_url_syntax() {
    assert_eq!(
        reference(
            Some(Path::new("/project/docs")),
            Path::new("/project/img/abc [#].png")
        )
        .unwrap(),
        "![abc \\[#\\]](../img/abc%20%5B%23%5D.png)"
    );
}
