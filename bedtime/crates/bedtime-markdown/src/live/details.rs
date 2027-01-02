//! Contextual editing for the inline link, image or fence at the caret.
//! The fields contain the original Markdown, not decoded URLs or rich text.
use super::*;
use bedtime_ui::{Button, MenuButton, MenuItem, Text, TextField, Tip, icons};
use pulldown_cmark::{Event, Parser, Tag};

pub(super) enum Detail {
    Link {
        range: Range<usize>,
        image: bool,
        label: String,
        destination: String,
    },
    Code {
        range: Range<usize>,
        language: String,
        block: usize,
    },
}

impl Page {
    fn part(&self, at: usize) -> Option<&Part> {
        let index = self
            .parts
            .partition_point(|p| p.range.start <= at)
            .checked_sub(1)?;
        self.parts.get(index)
    }
    pub(super) fn target(&self, at: usize) -> Option<(Range<usize>, bool, String)> {
        let part = self.part(at)?;
        let start = part.range.start;
        let raw = &self.source[part.range.clone()];
        if !raw.contains('[') && !raw.contains('<') {
            return None;
        }
        Parser::new(raw).into_offset_iter().find_map(|(event, r)| {
            if !(r.start..=r.end).contains(&(at - start)) {
                return None;
            }
            let (image, url) = match event {
                Event::Start(Tag::Link { dest_url, .. }) => (false, dest_url),
                Event::Start(Tag::Image { dest_url, .. }) => (true, dest_url),
                _ => return None,
            };
            Some((start + r.start..start + r.end, image, url.into_string()))
        })
    }
    pub(super) fn detail(&self, at: usize) -> Option<Detail> {
        let part = self.part(at)?;
        let block = part.block?;
        if let Block::Code(code) = &self.view.markdown().blocks[block] {
            let line = self.source[part.range.clone()].lines().next()?.trim_start();
            if !(line.starts_with("```") || line.starts_with("~~~")) {
                return None;
            }
            let rest = line.trim_start_matches(line.chars().next()?).trim_start();
            let language = rest.split_whitespace().next().unwrap_or("").to_owned();
            let start = part.range.start + self.source[part.range.clone()].lines().next()?.len()
                - rest.len();
            if language != code.language && !code.language.is_empty() {
                return None;
            }
            return Some(Detail::Code {
                range: start..start + language.len(),
                language,
                block,
            });
        }
        let (range, image, _) = self.target(at)?;
        let raw = &self.source[range.clone()];
        if raw.contains(['\r', '\n']) {
            return None;
        }
        let text = commands::parse_exact_link(raw, image)?.text;
        let destination = raw[text.end + 2..raw.len() - 1].to_owned();
        Some(Detail::Link {
            range,
            image,
            label: raw[text].to_owned(),
            destination,
        })
    }
}

impl LiveState {
    pub(super) fn detail_menu(&mut self, ui: &mut egui::Ui) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        let title = match detail {
            Detail::Code { .. } => "Code block",
            Detail::Link { image: true, .. } => "Edit image",
            Detail::Link { .. } => "Edit link",
        };
        let Some(page) = &self.page else {
            return;
        };
        let button = MenuButton::new(Button::icon_only(icons::SLIDERS, title).ghost());
        let button = if matches!(detail, Detail::Link { .. }) {
            button.keep_open()
        } else {
            button
        };
        button
            .show(ui, |ui| {
                let (range, text) = match detail {
                    Detail::Link {
                        range,
                        image,
                        label,
                        destination,
                    } => {
                        ui.add(Text::new(if *image { "Alt text" } else { "Label" }));
                        ui.add(TextField::new(label).width(250.));
                        ui.add(Text::new(if *image { "Image path" } else { "Destination" }));
                        ui.add(TextField::new(destination).width(250.));
                        if !ui
                            .add_enabled(self.writable, Button::new("Apply"))
                            .clicked()
                        {
                            return;
                        }
                        let prefix = if *image { "!" } else { "" };
                        (range.clone(), format!("{prefix}[{label}]({destination})"))
                    }
                    Detail::Code {
                        range,
                        language,
                        block,
                    } => {
                        if ui.add(MenuItem::new("Copy code")).clicked()
                            && let Block::Code(code) = &page.view.markdown().blocks[*block]
                        {
                            ui.ctx().copy_text(code.text.clone());
                        }
                        ui.add(Text::new("Fence language").muted());
                        let mut selected = None;
                        for lang in [
                            "",
                            "bash",
                            "c",
                            "cpp",
                            "csharp",
                            "html",
                            "javascript",
                            "json",
                            "python",
                            "rust",
                            "sql",
                            "toml",
                            "typescript",
                            "yaml",
                        ] {
                            if ui
                                .add_enabled(
                                    self.writable && lang != language,
                                    MenuItem::new(if lang.is_empty() {
                                        "Plain text"
                                    } else {
                                        lang
                                    }),
                                )
                                .clicked()
                            {
                                selected = Some(lang.to_owned());
                            }
                        }
                        let Some(lang) = selected else {
                            return;
                        };
                        (range.clone(), lang)
                    }
                };
                let head = range.start + text.len();
                self.detail_edit = Some((
                    page.revision,
                    Change {
                        range,
                        text,
                        anchor: head,
                        head,
                    },
                ));
                ui.close();
            })
            .tip(title);
    }
}
