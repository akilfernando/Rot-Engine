//! Top-level GFM tables in completed Agent replies.

use super::InlineReply;
use crate::strings::Text;
use crate::ui_kit::tokens::{SPACE_S, SPACE_XS};
use eframe::egui;
use pulldown_cmark::{Alignment, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

pub(super) struct Table {
    alignments: Vec<Alignment>,
    rows: Vec<Vec<InlineReply>>,
    column_chars: Vec<usize>,
}

pub(super) fn parse(source: &str) -> Vec<(Range<usize>, Table)> {
    let mut tables = Vec::new();
    let mut depth = 0;
    let mut events = Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter();
    while let Some((event, span)) = events.next() {
        match event {
            Event::Start(Tag::Table(alignments)) if depth == 0 => {
                if let Some(table) = parse_table(source, alignments, &mut events) {
                    tables.push((span, table));
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    tables
}

fn parse_table<'a>(
    source: &str,
    alignments: Vec<Alignment>,
    events: &mut impl Iterator<Item = (Event<'a>, Range<usize>)>,
) -> Option<Table> {
    let columns = alignments.len();
    let mut cells = Vec::new();
    let mut rows = Vec::new();
    let mut complete = true;
    for (event, span) in events.take_while(|(event, _)| !matches!(event, Event::End(TagEnd::Table)))
    {
        match event {
            Event::Start(Tag::TableCell) => cells.push(span),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                // Synthesized cells begin at the end of the row. Dropped excess
                // cells leave more than one optional closing pipe after the last cell.
                complete &= cells.len() == columns
                    && cells.iter().all(|cell| cell.start < span.end)
                    && cells.last().is_some_and(|cell| {
                        source
                            .get(cell.end..span.end)
                            .is_some_and(|tail| matches!(trim_padding(tail), "" | "|"))
                    });
                if complete {
                    rows.push(std::mem::take(&mut cells));
                }
                cells.clear();
            }
            _ => {}
        }
    }
    if !complete || rows.is_empty() {
        return None;
    }

    let mut column_chars = vec![0; columns];
    let mut formatted = Vec::with_capacity(rows.len());
    for row in rows {
        let mut formatted_row = Vec::with_capacity(columns);
        for (span, width_hint) in row.into_iter().zip(&mut column_chars) {
            let cell = unescape_pipes(trim_padding(source.get(span)?));
            *width_hint = (*width_hint).max(cell.chars().count());
            formatted_row.push(InlineReply::or_plain(&cell));
        }
        formatted.push(formatted_row);
    }
    Some(Table {
        alignments,
        rows: formatted,
        column_chars,
    })
}

fn trim_padding(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

fn unescape_pipes(text: &str) -> Cow<'_, str> {
    if !text.contains(r"\|") {
        return Cow::Borrowed(text);
    }
    // GFM consumes the pipe escape even inside a code span. Keep other escapes
    // for the ordinary inline parser, including earlier pairs before the pipe.
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((prefix, suffix)) = rest.split_once(r"\|") {
        let backslashes = prefix
            .bytes()
            .rev()
            .take_while(|&byte| byte == b'\\')
            .count();
        decoded.push_str(&prefix[..prefix.len() - backslashes % 2]);
        decoded.push('|');
        rest = suffix;
    }
    decoded.push_str(rest);
    Cow::Owned(decoded)
}

impl Table {
    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let font_size = egui::TextStyle::Body.resolve(ui.style()).size;
        let (widths, overflow) = self.column_widths(ui.available_width(), font_size);
        if !overflow {
            self.show_rows(ui, &widths);
            return;
        }

        let focus_id = ui.make_persistent_id("table-scroll-focus");
        let viewport = egui::ScrollArea::horizontal()
            .id_salt("table-scroll")
            .auto_shrink([false, true])
            .scroll_source(
                egui::scroll_area::ScrollSource::SCROLL_BAR
                    | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
            )
            .show(ui, |ui| {
                if ui.memory(|memory| memory.has_focus(focus_id)) {
                    let direction = ui.input_mut(|input| {
                        let left = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft);
                        let right = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight);
                        f32::from(u8::from(left)) - f32::from(u8::from(right))
                    });
                    if direction != 0.0 {
                        ui.scroll_with_delta(egui::vec2(direction * font_size * 4.0, 0.0));
                    }
                }
                self.show_rows(ui, &widths);
            });
        let focus = ui.interact(
            viewport.inner_rect,
            focus_id,
            egui::Sense::focusable_noninteractive(),
        );
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                focus_id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        ui.ctx().accesskit_node_builder(focus.id, |node| {
            node.set_role(egui::Role::ScrollView);
            node.set_label(Text::AgentReplyTableScroll.plain());
            node.set_description(Text::AgentReplyTableScrollHint.plain());
        });
        crate::editor_theme::paint_focus_ring(ui, &focus);
    }

    fn column_widths(&self, available: f32, font_size: f32) -> (Vec<f32>, bool) {
        let columns = self.alignments.len();
        let minimum = font_size * 4.0;
        let spacing = (columns - 1) as f32 * SPACE_S;
        let minimum_total = columns as f32 * minimum + spacing;
        let mut widths: Vec<_> = self
            .column_chars
            .iter()
            .map(|&count| (count as f32 * font_size * 0.6).max(minimum))
            .collect();
        let desired_total = widths.iter().sum::<f32>() + spacing;
        let fraction = ((available - minimum_total) / (desired_total - minimum_total).max(1.0))
            .clamp(0.0, 1.0);
        for width in &mut widths {
            *width = minimum + (*width - minimum) * fraction;
        }
        (widths, available < minimum_total)
    }

    fn show_rows(&self, ui: &mut egui::Ui, widths: &[f32]) {
        let row_width = widths.iter().sum::<f32>() + (widths.len() - 1) as f32 * SPACE_S;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(SPACE_S, SPACE_XS);
            for (index, row) in self.rows.iter().enumerate() {
                let header = index == 0;
                let fill = header.then_some(ui.visuals().faint_bg_color);
                crate::ui_kit::striped_row(ui, fill, |ui| {
                    // Each row grows to its tallest wrapped cell in this pass.
                    ui.allocate_ui_with_layout(
                        egui::vec2(row_width, 0.0),
                        egui::Layout::left_to_right(egui::Align::Min),
                        |ui| {
                            for ((cell, &width), alignment) in
                                row.iter().zip(widths).zip(&self.alignments)
                            {
                                let alignment = match alignment {
                                    Alignment::Left | Alignment::None => egui::Align::Min,
                                    Alignment::Center => egui::Align::Center,
                                    Alignment::Right => egui::Align::Max,
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, 0.0),
                                    egui::Layout::top_down(alignment),
                                    |ui| {
                                        ui.set_width(width);
                                        cell.show(ui, header);
                                    },
                                );
                            }
                        },
                    )
                    .response
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_exact_offsets_styles_alignment_and_explicit_empty_cells() {
        let body = "| Asset | Kind | Path |\r\n| :--- | :---: | ---: |\r\n| `a\\|b` | **Texture** | x\\|y |\r\n| Player | Lua ||\r\n";
        let source = format!("Before a | pipe.\r\n\r\n{body}\r\nAfter.");
        let tables = parse(&source);
        assert_eq!(tables.len(), 1);
        let (range, table) = &tables[0];
        assert_eq!(&source[range.clone()], body);
        assert_eq!(
            table.alignments,
            [Alignment::Left, Alignment::Center, Alignment::Right]
        );
        let cells: Vec<Vec<String>> = table
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.0.iter().map(|run| run.text.as_str()).collect())
                    .collect()
            })
            .collect();
        assert_eq!(
            cells,
            [
                ["Asset", "Kind", "Path"],
                ["a|b", "Texture", "x|y"],
                ["Player", "Lua", ""],
            ]
        );
        assert!(table.rows[1][0].0[0].style.code);
        assert!(table.rows[1][1].0[0].style.strong > 0);
    }

    #[test]
    fn keeps_nested_literal_and_lossy_tables_on_the_text_path() {
        for source in [
            "A | B\n--- |\n",
            "| A | B |\n| --- | --- |\n| a |\n",
            "| A | B |\n| --- | --- |\n| a | b | dropped text |\n",
            "| A | B |\n| --- | --- |\n| a | b ||\n",
            "| A | B |\n| --- | --- |\n| a | b |\nplain text without a blank line\n",
            "```text\n| A | B |\n| --- | --- |\n| a | b |\n```",
            "> | A | B |\n> | --- | --- |\n> | a | b |\n",
            "- Item\n\n  | A | B |\n  | --- | --- |\n  | a | b |\n",
        ] {
            assert!(parse(source).is_empty(), "{source:?}");
        }
    }

    #[test]
    fn compact_paths_wrap_without_overlapping_the_next_row_after_resize() {
        let path = "Assets/Character/CanopyCrossing/Sprites/Hud/HeartStrip.png";
        let next_path = "Assets/player.lua";
        let source = format!(
            "| Asset | Kind | Path |\n| --- | --- | --- |\n| Heart Strip | Texture | `{path}` |\n| Player Lua | Lua | `{next_path}` |\n"
        );
        let tables = parse(&source);
        let (_, table) = &tables[0];
        let (widths, overflow) = table.column_widths(240.0, 13.0);
        assert!(!overflow);
        assert!(widths[2] > widths[0] && widths[2] > widths[1]);
        assert!(table.column_widths(155.0, 13.0).1);

        let ctx = egui::Context::default();
        let render = |width| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 400.0),
                    )),
                    ..Default::default()
                },
                |ui| table.show(ui),
            );
            output.textures_delta.clear();
            let text = |expected: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == expected => Some(text),
                        _ => None,
                    })
                    .expect("the complete cell text is visible")
            };
            let wrapped = text(path);
            let wrapped_rect = wrapped.galley.rect.translate(wrapped.pos.to_vec2());
            assert!(wrapped_rect.width() <= width);
            for cell in ["Player Lua", "Lua", next_path] {
                let next = text(cell);
                let next_rect = next.galley.rect.translate(next.pos.to_vec2());
                assert!(wrapped_rect.bottom() <= next_rect.top(),
                    "row following the wrapped path overlaps at {width} points: {wrapped_rect:?}, {next_rect:?}");
            }
            wrapped.galley.rows.len()
        };
        let wide_rows = render(760.0);
        assert!(render(240.0) > wide_rows);
        assert_eq!(render(760.0), wide_rows);
    }

    #[test]
    fn overflowing_table_names_its_keyboard_scroll_region() {
        let mut tables = parse("| A | B | C | D |\n| --- | --- | --- | --- |\n| a | b | c | d |");
        let (_, table) = tables.pop().unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(150.0, 300.0),
                )),
                ..Default::default()
            },
            |ui| table.show(ui),
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.role() == egui::Role::ScrollView
                && node.label() == Some(Text::AgentReplyTableScroll.plain())
                && node.description() == Some(Text::AgentReplyTableScrollHint.plain())
        }));
    }
}
