use eframe::egui::{self, RichText};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::ops::Range;

use crate::ui_kit;

mod table;

pub(super) struct FormattedReply(Vec<Block>);

enum Block {
    Text(InlineReply),
    Table(table::Table),
}

struct InlineReply(Vec<Run>);

impl FormattedReply {
    pub(super) fn parse(source: &str) -> Option<Self> {
        let tables = if source.contains('|') {
            table::parse(source)
        } else {
            Vec::new()
        };
        if tables.is_empty() {
            return InlineReply::parse(source).map(|text| Self(vec![Block::Text(text)]));
        }
        let mut blocks = Vec::new();
        let mut cursor = 0;
        for (span, table) in tables {
            append_text_block(&mut blocks, source.get(cursor..span.start)?);
            blocks.push(Block::Table(table));
            cursor = span.end;
        }
        append_text_block(&mut blocks, source.get(cursor..)?);
        Some(Self(blocks))
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        if let [Block::Text(text)] = self.0.as_slice() {
            text.show(ui, false);
            return;
        }
        ui.push_id(ui.next_auto_id(), |ui| {
            for (index, block) in self.0.iter().enumerate() {
                match block {
                    Block::Text(text) => {
                        text.show(ui, false);
                    }
                    Block::Table(table) => {
                        ui.push_id(index, |ui| table.show(ui));
                    }
                }
            }
        });
    }
}

fn append_text_block(blocks: &mut Vec<Block>, text: &str) {
    if !text.trim().is_empty() {
        blocks.push(Block::Text(InlineReply::or_plain(
            text.trim_matches(['\r', '\n']),
        )));
    }
}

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

fn closed_fence(source: &str, range: Range<usize>) -> Option<Range<usize>> {
    // CommonMark supplies an end event even when a fence runs to EOF.
    let (opening, body) = source.get(range.clone())?.split_once('\n')?;
    let marker = *opening.as_bytes().first()?;
    let opening_len = opening.bytes().take_while(|&byte| byte == marker).count();
    let closing = body.rsplit('\n').next()?;
    let markers = closing.trim_start_matches(' ');
    if closing.len() - markers.len() > 3 {
        return None;
    }
    let markers = markers.trim_end_matches(' ');
    if markers.len() < opening_len || !markers.bytes().all(|byte| byte == marker) {
        return None;
    }
    // The parser starts its range at the first delimiter, after any indent.
    let indent = source.as_bytes()[..range.start]
        .iter()
        .rev()
        .take(3)
        .take_while(|&&byte| byte == b' ')
        .count();
    Some(range.start - indent..range.end)
}

impl InlineReply {
    fn or_plain(source: &str) -> Self {
        Self::parse(source).unwrap_or_else(|| {
            Self(vec![Run {
                text: source.to_owned(),
                style: Style::default(),
            }])
        })
    }

    fn parse(source: &str) -> Option<Self> {
        let mut runs = Vec::new();
        let mut style = Style::default();
        let mut cursor = 0;
        let mut depth = 0;
        let mut fence = None;
        // Copy gaps around matched syntax to retain line breaks and literal markup.
        for (event, range) in Parser::new(source).into_offset_iter() {
            let top_level = depth == 0;
            match &event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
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
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) if top_level => {
                    fence = closed_fence(source, range).map(|span| (span, String::new()));
                    continue;
                }
                Event::Text(text) => {
                    if let Some((_, body)) = &mut fence {
                        body.push_str(&text);
                    }
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {
                    let Some((mut span, body)) = fence.take() else {
                        continue;
                    };
                    if body.ends_with('\n') {
                        // The code's final newline already separates the next line.
                        let after = source.get(span.end..)?;
                        span.end += if after.starts_with("\r\n") {
                            2
                        } else {
                            usize::from(after.starts_with('\n'))
                        };
                    }
                    (span, Some(body.into()))
                }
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

    fn show(&self, ui: &mut egui::Ui, strong: bool) -> egui::Response {
        let mut job = egui::text::LayoutJob::default();
        let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
        for run in &self.0 {
            let mut text = RichText::new(&run.text);
            if run.style.code {
                text = text.code();
            }
            if strong || run.style.strong > 0 {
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
        ui.add(egui::Label::new(job).wrap().selectable(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displayed(source: &str) -> String {
        InlineReply::parse(source).map_or_else(
            || source.to_owned(),
            |reply| reply.0.into_iter().map(|run| run.text).collect(),
        )
    }

    #[test]
    fn styles_nested_unicode_and_code_in_one_reply() {
        let reply = InlineReply::parse("Ås **0.25 *m*** with `dodge_distance`").unwrap();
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
        let source = "**Set**\n- [read](https://example.invalid/a_b)\n\n> ```lua\n> local x = '**text**'\n> ```\n\n<script>alert(1)</script>";
        assert_eq!(displayed(source), source.replacen("**Set**", "Set", 1));
    }

    #[test]
    fn styles_fenced_code_and_keeps_prose_boundaries_and_code_whitespace() {
        let source = "**Avant**\n\n  ~~~~lua\n    local café = '**text**'  \n\n  \treturn café\n  ~~~~~  \n\n*Après* and `id`.";
        let reply = InlineReply::parse(source).unwrap();
        let code = "  local café = '**text**'  \n\n\treturn café\n";
        assert_eq!(displayed(source), format!("Avant\n\n{code}\nAprès and id."));
        assert_eq!(
            reply
                .0
                .iter()
                .filter(|run| run.style.code)
                .map(|run| run.text.as_str())
                .collect::<Vec<_>>(),
            [code, "id"]
        );
        assert!(reply.0.iter().any(|run| run.style.strong > 0));
        assert!(reply.0.iter().any(|run| run.style.emphasis > 0));
        assert_eq!(
            displayed("before\n```json\n{\"rooms\": 2}\n```\nafter"),
            "before\n{\"rooms\": 2}\nafter"
        );
        assert_eq!(
            displayed("````text\r\ninner ```\r\n````\r\n\r\nnext"),
            "inner ```\n\r\nnext"
        );
        let only_block = InlineReply::parse("```\n雪\n```").unwrap();
        assert_eq!(only_block.0.len(), 1);
        assert!(only_block.0[0].style.code);
        assert_eq!(only_block.0[0].text, "雪\n");
    }

    #[test]
    fn keeps_unfinished_and_nested_code_fences_literal() {
        for source in [
            "```",
            "```lua\n  **draft**\n",
            "~~~~\n  draft\n~~~",
            "~~~\n  draft\n```",
            "```\n  draft\n``` trailing",
            "```\n  draft\n    ```",
            "- List item\n\n  ```\n  draft\n  ```",
            "> ~~~\n> draft\n> ~~~",
            "    indented code\n    indented code\n",
        ] {
            assert!(FormattedReply::parse(source).is_none(), "{source:?}");
        }
        assert_eq!(
            displayed("**Before**\n\n```\n  `literal`"),
            "Before\n\n```\n  `literal`"
        );
    }

    #[test]
    fn completed_table_keeps_prose_and_fenced_pipes_in_their_original_order() {
        let source = concat!(
            "**Before**\n\n",
            "| Asset | Kind |\n| --- | --- |\n| Heart Strip | Texture |\n\n",
            "*After*\n\n```text\n| a | b |\n| --- | --- |\n| c | d |\n```",
        );
        let reply = FormattedReply::parse(source).unwrap();
        let [Block::Text(before), Block::Table(_), Block::Text(after)] = reply.0.as_slice() else {
            panic!("expected one table between two text blocks");
        };
        assert!(before
            .0
            .iter()
            .any(|run| run.text == "Before" && run.style.strong > 0));
        assert!(after
            .0
            .iter()
            .any(|run| run.text == "After" && run.style.emphasis > 0));
        assert!(after
            .0
            .iter()
            .any(|run| run.style.code && run.text == "| a | b |\n| --- | --- |\n| c | d |\n"));
    }

    #[test]
    fn wraps_one_selectable_label_without_changing_code_text() {
        let code = format!("  return \"{}\"\n", "unbroken".repeat(44));
        let reply =
            FormattedReply::parse(&format!("Before\n\n```lua\n{code}```\n\nAfter")).unwrap();
        let expected = format!("Before\n\n{code}\nAfter");
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(240.0, 500.0),
                )),
                ..Default::default()
            },
            |ui| reply.show(ui),
        );
        output.textures_delta.clear();
        let galley = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == expected => Some(&text.galley),
                _ => None,
            })
            .expect("the whole reply is in one label");
        assert!(galley.rows.len() > expected.lines().count());
        assert!(galley.rect.width() <= 240.0);
    }
}
