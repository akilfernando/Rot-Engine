use eframe::egui::{self, RichText};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::ui_kit;

pub(super) struct FormattedReply(Vec<Run>);

struct Run {
    text: String,
    style: Style,
}

#[derive(Clone, Copy, Default)]
struct Style {
    strong: usize,
    emphasis: usize,
    code: bool,
}

impl FormattedReply {
    pub(super) fn parse(source: &str) -> Option<Self> {
        let mut runs = Vec::new();
        let mut style = Style::default();
        let mut cursor = 0;
        // Use the parser only for matched inline syntax. Copy the gaps so line
        // breaks, URLs, code fences and unsupported markup remain readable.
        for (event, range) in Parser::new(source).into_offset_iter() {
            let mut next_style = style;
            let (syntax, code) = match event {
                Event::Start(Tag::Emphasis) => {
                    next_style.emphasis += 1;
                    (range.start..range.start + 1, None)
                }
                Event::End(TagEnd::Emphasis) => {
                    next_style.emphasis -= 1;
                    (range.end - 1..range.end, None)
                }
                Event::Start(Tag::Strong) => {
                    next_style.strong += 1;
                    (range.start..range.start + 2, None)
                }
                Event::End(TagEnd::Strong) => {
                    next_style.strong -= 1;
                    (range.end - 2..range.end, None)
                }
                Event::Code(text) => (range, Some(text)),
                _ => continue,
            };

            let literal = source.get(cursor..syntax.start)?;
            if !literal.is_empty() {
                runs.push(Run {
                    text: literal.to_owned(),
                    style,
                });
            }
            if let Some(text) = code {
                runs.push(Run {
                    text: text.into_string(),
                    style: Style {
                        code: true,
                        ..style
                    },
                });
            }
            cursor = syntax.end;
            style = next_style;
        }
        if cursor == 0 {
            return None;
        }
        let rest = source.get(cursor..)?;
        if !rest.is_empty() {
            runs.push(Run {
                text: rest.to_owned(),
                style,
            });
        }
        Some(Self(runs))
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let mut job = egui::text::LayoutJob::default();
        let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
        for run in &self.0 {
            let mut text = RichText::new(&run.text);
            if run.style.code {
                text = text.code();
            }
            if run.style.strong > 0 {
                text = text.strong();
                if !run.style.code {
                    text = text.font(ui_kit::semibold(body_size));
                }
            }
            if run.style.emphasis > 0 {
                text = text.italics();
            }
            text.append_to(
                &mut job,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        }
        ui.label(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displayed(source: &str) -> String {
        FormattedReply::parse(source).map_or_else(
            || source.to_owned(),
            |reply| reply.0.into_iter().map(|run| run.text).collect(),
        )
    }

    #[test]
    fn styles_nested_unicode_and_code_in_one_reply() {
        let reply = FormattedReply::parse("Ås **0.25 *m*** with `dodge_distance`").unwrap();
        let runs = reply
            .0
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.style.strong > 0,
                    run.style.emphasis > 0,
                    run.style.code,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            runs,
            [
                ("Ås ", false, false, false),
                ("0.25 ", true, false, false),
                ("m", true, true, false),
                (" with ", false, false, false),
                ("dodge_distance", false, false, true),
            ]
        );
        assert_eq!(displayed("***moss*** and ``a ` b``"), "moss and a ` b");
    }

    #[test]
    fn leaves_literal_and_unsupported_syntax_in_place() {
        let source = r#"Keep \*literal\*, 2 * 3, and an `unfinished cap"#;
        assert!(FormattedReply::parse(source).is_none());
        let source = "**Set**\n- [read](https://example.invalid/a_b)\n\n```lua\nlocal x = '**text**'\n```\n\n<script>alert(1)</script>";
        assert_eq!(displayed(source), source.replacen("**Set**", "Set", 1));
    }
}
