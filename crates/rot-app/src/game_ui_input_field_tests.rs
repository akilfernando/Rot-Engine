//! The Input Field's caret, selection and clipboard: keys, pointer and
//! drawing, through the same navigation and painter the editor and the
//! player use. Clipboard text goes to egui's output, never the system.
use super::*;
use crate::{
    game_ui::{rgba, SELECTION},
    hud::GameUiPainter,
    TextureMap,
};
use rot_scene::game_ui::{
    UiButton, UiDrawPlan, UiInputContentType, UiLayer, UiOverride, UiRect, UiRow,
};
use std::sync::Arc;

/// A name box across the middle of a 200 by 200 screen, x 20 to 180 and
/// y 85 to 115, with an OK button below. `shown` is the runtime's text.
fn entry(field: UiInputField, shown: Option<&str>) -> UiFrame {
    let row = |owner: &str, lower: [f32; 2], upper: [f32; 2], input: Option<UiInputField>| UiRow {
        owner_index: 0,
        rect_id: String::new(),
        layout_controlled: false,
        scroll: None,
        clip: None,
        parent: None,
        rect: Some(UiRect {
            offset_min: lower,
            offset_max: upper,
            ..UiRect::default()
        }),
        elements: Vec::new(),
        button: Some(ButtonEntry {
            id: format!("{owner}-control"),
            owner: owner.into(),
            style: UiButton::default(),
            slider: None,
            input,
            toggle: None,
            dropdown: None,
        }),
        mirrored: false,
    };
    UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: vec![UiLayer {
                safe_area: false,
                canvas: "entry".into(),
                order: 0,
                reference_height: 200.0,
                rows: vec![
                    row("name", [-80.0, -15.0], [80.0, 15.0], Some(field)),
                    row("ok", [-40.0, -60.0], [40.0, -30.0], None),
                ],
                mirror: false,
            }],
            has_buttons: true,
        }),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        overrides: Arc::new(
            shown
                .map(|text| {
                    let entry = UiOverride {
                        text: Some(text.into()),
                        ..Default::default()
                    };
                    ("name-control".to_owned(), entry)
                })
                .into_iter()
                .collect(),
        ),
        direction: Default::default(),
    }
}

/// What one pass gives: the input, gameplay's view of the keys, the text
/// sent to the clipboard and the filled rects painted.
struct Pass {
    input: GameUiInput,
    native: rot_scene::input::NativeInputFrame,
    copied: Vec<String>,
    fills: Vec<(Rect, egui::Color32)>,
    painted_text: Vec<String>,
}

struct Rig {
    ctx: egui::Context,
    nav: GameUiNavigation,
    painter: GameUiPainter,
    frame: UiFrame,
    session: UiSession,
    screen: Rect,
    /// egui's clock, in seconds: a sixtieth on each pass. Only egui's
    /// double-click timing reads it.
    time: f64,
}

impl Rig {
    fn new(field: UiInputField) -> Self {
        Self {
            ctx: egui::Context::default(),
            nav: GameUiNavigation::default(),
            painter: GameUiPainter::default(),
            frame: entry(field, None),
            session: UiSession::default(),
            screen: Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0)),
            time: 0.0,
        }
    }

    /// One input pass and one painting, as the Game view and the player run.
    fn pass(&mut self, events: Vec<egui::Event>) -> Pass {
        self.pass_with_pad(events, None)
    }

    fn pass_with_pad(
        &mut self,
        events: Vec<egui::Event>,
        mut pad: Option<&mut GamepadFrame>,
    ) -> Pass {
        let mut input = None;
        let mut native = None;
        let screen = self.screen;
        self.time += 1.0 / 60.0;
        let (nav, painter, frame, session) =
            (&mut self.nav, &mut self.painter, &self.frame, &self.session);
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                input = Some(nav.interact(
                    ui,
                    screen,
                    Some(frame),
                    session,
                    pad.as_deref_mut(),
                    true,
                    true,
                    false,
                ));
                native = Some(crate::NativeActionInput::default().frame(ui.ctx(), Some(screen)));
                let layer = ui.ctx().layer_painter(egui::LayerId::background());
                painter.paint_with_navigation(&layer, screen, frame, &TextureMap::new(), Some(nav));
            },
        );
        output.textures_delta.clear();
        let copied = output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        let fills = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.fill != egui::Color32::TRANSPARENT => {
                    Some((shape.rect, shape.fill))
                }
                _ => None,
            })
            .collect();
        let painted_text = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) => Some(shape.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        Pass {
            input: input.unwrap(),
            native: native.unwrap(),
            copied,
            fills,
            painted_text,
        }
    }

    fn text(&self) -> &str {
        self.nav.input_text("name").unwrap()
    }

    /// The caret and the selected text.
    fn caret(&self) -> (usize, &str) {
        let (selection, _) = self.nav.caret("name").unwrap();
        (selection.caret, &self.text()[selection.range()])
    }

    /// Where the gap before byte `at` of the text is on screen, as last drawn.
    fn gap(&self, at: usize) -> Pos2 {
        let views = self.nav.field_views.borrow();
        let view = &views["name"];
        let x = view.laid.caret_x(caret::Selection::at(at).place());
        view.origin + egui::vec2(x, view.laid.galley.size().y * 0.5)
    }
}

fn press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn plain(key: egui::Key) -> egui::Event {
    press(key, egui::Modifiers::NONE)
}

fn text(typed: &str) -> egui::Event {
    egui::Event::Text(typed.into())
}

fn changed(text: &str) -> UiInput {
    UiInput::TextChanged("name".into(), text.into())
}

/// Ctrl as a Linux or Windows keyboard reports it.
const CTRL: egui::Modifiers = egui::Modifiers {
    ctrl: true,
    command: true,
    ..egui::Modifiers::NONE
};

const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

fn with_shift(modifiers: egui::Modifiers) -> egui::Modifiers {
    egui::Modifiers {
        shift: true,
        ..modifiers
    }
}

#[test]
fn a_player_inserts_and_deletes_in_the_middle_and_moves_by_word_and_to_either_end() {
    let mut rig = Rig::new(UiInputField::default());
    let typed = rig.pass(vec![text("Ada King")]);
    assert_eq!(typed.input.events, [changed("Ada King")]);
    assert_eq!(rig.caret(), (8, ""), "the caret follows the typing");

    // Home, then one to the right, puts the caret after A: an l goes in there.
    let home = rig.pass(vec![plain(egui::Key::Home), plain(egui::Key::ArrowRight)]);
    assert!(home.input.events.is_empty(), "a caret move changes no text");
    assert!(home.input.keyboard);
    assert_eq!(rig.caret(), (1, ""));
    let inserted = rig.pass(vec![text("l")]);
    assert_eq!(inserted.input.events, [changed("Alda King")]);
    assert_eq!(rig.caret(), (2, ""));

    // Delete takes the character after the caret, Backspace the one before.
    let deleted = rig.pass(vec![plain(egui::Key::Delete)]);
    assert_eq!(deleted.input.events, [changed("Ala King")]);
    let erased = rig.pass(vec![plain(egui::Key::Backspace)]);
    assert_eq!(erased.input.events, [changed("Aa King")]);
    assert_eq!(rig.caret(), (1, ""));

    // Ctrl+Right goes to the end of a word, Ctrl+Left to the start of one.
    rig.pass(vec![press(egui::Key::ArrowRight, CTRL)]);
    assert_eq!(rig.caret(), (2, ""));
    rig.pass(vec![press(egui::Key::ArrowRight, CTRL)]);
    assert_eq!(rig.caret(), (7, ""), "over the space to the end of King");
    rig.pass(vec![press(egui::Key::ArrowLeft, CTRL)]);
    assert_eq!(rig.caret(), (3, ""));
    // End and Home go to either end.
    rig.pass(vec![plain(egui::Key::End)]);
    assert_eq!(rig.caret(), (7, ""));
    rig.pass(vec![plain(egui::Key::Home)]);
    assert_eq!(rig.caret(), (0, ""));
    // Left at the start and Delete at the end change nothing.
    let still = rig.pass(vec![
        plain(egui::Key::ArrowLeft),
        plain(egui::Key::Backspace),
        plain(egui::Key::End),
        plain(egui::Key::Delete),
    ]);
    assert!(still.input.events.is_empty());
    assert_eq!(rig.text(), "Aa King");
}

#[test]
fn shift_selects_typing_replaces_the_selection_and_ctrl_a_backspace_clears() {
    let mut rig = Rig::new(UiInputField::default());
    rig.pass(vec![text("Ada King")]);
    // Shift+Ctrl+Left selects King; Shift+Left one more takes the space.
    rig.pass(vec![press(egui::Key::ArrowLeft, with_shift(CTRL))]);
    assert_eq!(rig.caret(), (4, "King"));
    rig.pass(vec![press(egui::Key::ArrowLeft, SHIFT)]);
    assert_eq!(rig.caret(), (3, " King"));
    let replaced = rig.pass(vec![text("!")]);
    assert_eq!(
        replaced.input.events,
        [changed("Ada!")],
        "typing replaces the selection in one change"
    );
    assert_eq!(rig.caret(), (4, ""));

    // Shift+Home selects back to the start; Left without Shift collapses
    // the selection to its start.
    rig.pass(vec![press(egui::Key::Home, SHIFT)]);
    assert_eq!(rig.caret(), (0, "Ada!"));
    rig.pass(vec![press(egui::Key::End, SHIFT)]);
    assert_eq!(rig.caret(), (4, ""));
    rig.pass(vec![press(egui::Key::ArrowLeft, SHIFT)]);
    rig.pass(vec![plain(egui::Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (3, ""));

    let cleared = rig.pass(vec![press(egui::Key::A, CTRL), plain(egui::Key::Backspace)]);
    assert_eq!(cleared.input.events, [changed("")]);
    assert_eq!(rig.caret(), (0, ""));
}

#[test]
fn a_held_key_repeats_its_move_and_its_delete() {
    let mut rig = Rig::new(UiInputField::default());
    rig.pass(vec![text("abcd")]);
    let repeat = |key| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: true,
        modifiers: egui::Modifiers::NONE,
    };
    rig.pass(vec![
        plain(egui::Key::ArrowLeft),
        repeat(egui::Key::ArrowLeft),
    ]);
    assert_eq!(rig.caret(), (2, ""));
    let held = rig.pass(vec![
        plain(egui::Key::Backspace),
        repeat(egui::Key::Backspace),
    ]);
    assert_eq!(held.input.events, [changed("acd"), changed("cd")]);
    // A held Enter submits once.
    let enter = rig.pass(vec![plain(egui::Key::Enter), repeat(egui::Key::Enter)]);
    assert_eq!(enter.input.events, [UiInput::Submit("name".into())]);
}

#[test]
fn the_length_limit_holds_on_insert_and_on_paste() {
    let mut rig = Rig::new(UiInputField {
        max_length: 6,
        ..UiInputField::default()
    });
    rig.pass(vec![text("Ada")]);
    rig.pass(vec![plain(egui::Key::Home)]);
    let pasted = rig.pass(vec![egui::Event::Paste("Lady Lovelace".into())]);
    assert_eq!(
        pasted.input.events,
        [changed("LadAda")],
        "the paste is cut to the room left, at the caret"
    );
    assert_eq!(rig.caret(), (3, ""));
    let full = rig.pass(vec![text("x"), egui::Event::Paste("yz".into())]);
    assert!(full.input.events.is_empty() && full.input.keyboard);
    // Over a selection there is room again.
    rig.pass(vec![press(egui::Key::End, SHIFT)]);
    let over = rig.pass(vec![egui::Event::Paste("y Lovelace".into())]);
    assert_eq!(over.input.events, [changed("Lady L")]);
}

#[test]
fn enter_submits_or_breaks_the_line_according_to_line_type() {
    let submit = || UiInput::Submit("name".into());
    let newline = || changed("Ada\n");
    for (line_type, enter, shift_enter) in [
        (UiInputLineType::SingleLine, submit(), submit()),
        (UiInputLineType::MultiLineSubmit, submit(), newline()),
        (UiInputLineType::MultiLineNewline, newline(), newline()),
    ] {
        for (modifiers, expected) in [(egui::Modifiers::NONE, enter), (SHIFT, shift_enter)] {
            let mut rig = Rig::new(UiInputField {
                line_type,
                ..UiInputField::default()
            });
            rig.pass(vec![text("Ada")]);
            let entered = rig.pass(vec![press(egui::Key::Enter, modifiers)]);
            assert_eq!(entered.input.events, [expected], "{line_type:?}");
        }
    }
}

#[test]
fn a_multiline_paste_counts_each_line_ending_once() {
    for line_type in [
        UiInputLineType::MultiLineSubmit,
        UiInputLineType::MultiLineNewline,
    ] {
        let mut rig = Rig::new(UiInputField {
            line_type,
            max_length: 7,
            ..UiInputField::default()
        });
        let pasted = rig.pass(vec![egui::Event::Paste("Ada\r\nB\ty\nron".into())]);
        assert_eq!(pasted.input.events, [changed("Ada\nBy\n")]);
    }
}

#[test]
fn multiline_text_wraps_at_words_and_starts_at_the_top() {
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        font_size: 14.0,
        text: "Alpha beta gamma delta epsilon zeta".into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(egui::Key::Home, CTRL)]);
    let views = rig.nav.field_views.borrow();
    let view = &views["name"];
    assert!(view.laid.galley.rows.len() > 1);
    let first: String = view.laid.galley.rows[0]
        .glyphs
        .iter()
        .map(|g| g.chr)
        .collect();
    assert!(["Alpha", "beta", "gamma", "delta", "epsilon", "zeta"]
        .contains(&first.split_whitespace().last().unwrap()));
    assert_eq!(view.origin.y, 85.0);
    // Both sides of a soft wrap share one byte offset. The caret stays
    // with the character it touches, whichever row it was on.
    for (index, before) in [(0, false), (1, true)] {
        let caret = view.laid.field_caret_rect(
            Caret {
                at: first.len(),
                before,
            }
            .into(),
        );
        assert_eq!(caret.top(), view.laid.galley.rows[index].rect().top());
    }
}

#[test]
fn multiline_scroll_follows_the_caret_to_the_empty_last_row_and_back() {
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        font_size: 14.0,
        ..UiInputField::default()
    });
    let caret_box = |pass: Pass| {
        pass.fills
            .into_iter()
            .find(|(rect, color)| {
                *color == rgba(UiInputField::default().text_color) && rect.width() == 2.0
            })
            .unwrap()
            .0
    };
    let last = caret_box(rig.pass(vec![text("a\nb\nc\n")]));
    assert!(rig.nav.field_scroll("name") > 0.0);
    assert_eq!(last.left(), 26.0);
    assert!(last.top() > 85.0 && last.bottom() <= 115.0);
    let first = caret_box(rig.pass(vec![press(egui::Key::Home, CTRL)]));
    assert_eq!(rig.nav.field_scroll("name"), 0.0);
    assert_eq!(first.top(), 85.0);
}

#[test]
fn multiline_drag_highlights_three_rows_including_an_empty_line() {
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        font_size: 14.0,
        ..UiInputField::default()
    });
    let field = Arc::make_mut(&mut rig.frame.plan).layers[0].rows[0]
        .rect
        .as_mut()
        .unwrap();
    field.offset_min[1] = -42.0;
    field.offset_max[1] = 42.0;
    let value = "ab\n\nשלום";
    rig.pass(vec![text(value)]);
    let (from, to) = {
        let views = rig.nav.field_views.borrow();
        let view = &views["name"];
        let row_y = |index: usize| view.laid.galley.rows[index].rect().center().y;
        (
            view.origin + Vec2::new(0.0, row_y(0)),
            view.origin + Vec2::new(0.0, row_y(2)),
        )
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    rig.pass(vec![egui::Event::PointerMoved(from), button(from, true)]);
    assert_eq!(rig.caret(), (0, ""));
    rig.pass(vec![egui::Event::PointerMoved(to)]);
    let selected = rig.pass(vec![button(to, false)]);
    assert_eq!(rig.caret(), (value.len(), value));
    let mut rows: Vec<_> = selected
        .fills
        .iter()
        .filter(|(_, color)| *color == rgba(SELECTION))
        .map(|(rect, _)| rect.top())
        .collect();
    rows.dedup();
    assert_eq!(rows.len(), 3, "{rows:?}");
}

#[test]
fn multiline_up_uses_a_letter_typed_in_the_same_pass() {
    use egui::Key;
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "WWWW\nW".into(),
        ..UiInputField::default()
    });
    rig.pass(Vec::new());
    let moved = rig.pass(vec![text("WWW"), plain(Key::ArrowUp)]);
    assert_eq!(moved.input.events, [changed("WWWW\nWWWW")]);
    assert!(moved.native.transitions.is_empty());
    assert_eq!(rig.nav.focus.as_deref(), Some("name"));
    assert_eq!(rig.caret(), (4, ""));
}

#[test]
fn multiline_arrows_keep_the_column_over_short_and_empty_rows() {
    use egui::Key;
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "WWWW\nW\n\nWWWW".into(),
        ..UiInputField::default()
    });
    // Compute the first movement before any text has been painted.
    rig.pass(vec![
        press(Key::Home, CTRL),
        plain(Key::ArrowRight),
        plain(Key::ArrowRight),
        plain(Key::ArrowRight),
        plain(Key::ArrowDown),
    ]);
    assert_eq!(rig.caret(), (6, ""));
    for at in [7, 11] {
        let moved = rig.pass(vec![plain(Key::ArrowDown)]);
        assert!(moved.input.text_capture && moved.native.transitions.is_empty());
        assert_eq!(rig.caret(), (at, ""));
    }
    rig.pass(vec![press(Key::ArrowUp, SHIFT)]);
    assert_eq!(rig.caret(), (7, "\nWWW"));
    rig.pass(vec![press(Key::ArrowUp, SHIFT), press(Key::ArrowUp, SHIFT)]);
    assert_eq!(rig.caret(), (3, "W\nW\n\nWWW"));
}

#[test]
fn multiline_home_and_end_use_the_wrapped_row_unless_modified() {
    use egui::Key;
    let value = "Alpha beta gamma delta epsilon zeta";
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: value.into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::Home, CTRL)]);
    let wrap = rig.nav.field_views.borrow()["name"].laid.galley.rows[0]
        .glyphs
        .len();
    assert!(wrap < value.len());

    rig.pass(vec![plain(Key::End)]);
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(!rig.nav.caret("name").unwrap().0.before);
    rig.pass(vec![plain(Key::ArrowDown), plain(Key::Home)]);
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(rig.nav.caret("name").unwrap().0.before);

    rig.pass(vec![press(Key::End, CTRL)]);
    assert_eq!(rig.caret(), (value.len(), ""));
    rig.pass(vec![press(Key::Home, CTRL)]);
    assert_eq!(rig.caret(), (0, ""));
}

#[test]
fn multiline_row_keys_follow_reading_order_and_keep_emoji_whole() {
    use egui::Key;
    let emoji = "👍🏽";
    let mixed = "שלום Ali";
    let last = "مرحبا";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: format!("{emoji}\n{mixed}\n{last}"),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::Home, CTRL), plain(Key::End)]);
    assert_eq!(rig.caret(), (emoji.len(), ""));
    rig.pass(vec![plain(Key::ArrowDown), plain(Key::Home)]);
    let mixed_start = emoji.len() + 1;
    assert_eq!(rig.caret(), (mixed_start, ""));
    rig.pass(vec![press(Key::End, SHIFT)]);
    assert_eq!(rig.caret(), (mixed_start + mixed.len(), mixed));
    rig.pass(vec![plain(Key::ArrowDown), plain(Key::End)]);
    assert_eq!(
        rig.caret(),
        (mixed_start + mixed.len() + 1 + last.len(), "")
    );
    rig.pass(vec![plain(Key::ArrowUp), plain(Key::ArrowUp)]);
    assert!([0, emoji.len()].contains(&rig.caret().0));
}

#[test]
fn multiline_mixed_end_paints_at_the_row_edge_and_uses_that_column() {
    use egui::Key;
    let first = "abc שלום";
    let value = format!("{first}\nabcdefghijk");
    let command = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..egui::Modifiers::NONE
    };
    for end in [plain(Key::End), press(Key::ArrowRight, command)] {
        let mut rig = mixed_rig(UiInputField {
            line_type: UiInputLineType::MultiLineNewline,
            text: value.clone(),
            ..UiInputField::default()
        });
        let moved = rig.pass(vec![press(Key::Home, CTRL), end]);
        assert_eq!(rig.caret(), (first.len(), ""));
        let down = {
            let views = rig.nav.field_views.borrow();
            let view = &views["name"];
            let rows = &view.laid.galley.rows;
            let right = rows[0].rect().right();
            assert_at(multiline_caret_left(&moved), view.origin.x + right);
            view.laid
                .caret_at(Vec2::new(right, rows[1].rect().center().y))
                .at
        };
        rig.pass(vec![plain(Key::ArrowDown)]);
        assert_eq!(rig.caret(), (down, ""));
    }
}

#[test]
fn multiline_mixed_end_stays_on_the_upper_row_of_a_soft_wrap() {
    use egui::Key;
    let value = "abcשלוםשלוםשלוםשלוםשלום";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: value.into(),
        ..UiInputField::default()
    });
    let moved = rig.pass(vec![press(Key::Home, CTRL), plain(Key::End)]);
    let next_top = {
        let views = rig.nav.field_views.borrow();
        let view = &views["name"];
        let rows = &view.laid.galley.rows;
        assert!(rows.len() > 1);
        let wrap: usize = rows[0]
            .glyphs
            .iter()
            .map(|glyph| glyph.chr.len_utf8())
            .sum();
        assert!(wrap > "abc".len() && wrap < value.len());
        assert_eq!(rig.caret(), (wrap, ""));
        let selection = rig.nav.caret("name").unwrap().0;
        let mark = view.laid.field_caret_rect(selection.field_place());
        assert_eq!(mark.top(), rows[0].rect().top());
        assert_at(
            multiline_caret_left(&moved),
            (view.origin.x + rows[0].rect().right()).min(RIGHT),
        );
        rows[1].rect().top()
    };
    rig.pass(vec![plain(Key::ArrowRight)]);
    let selection = rig.nav.caret("name").unwrap().0;
    let views = rig.nav.field_views.borrow();
    let mark = views["name"].laid.field_caret_rect(selection.field_place());
    assert_eq!(mark.top(), next_top);
}

#[test]
fn multiline_delete_and_backspace_join_hard_lines() {
    use egui::Key;
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "A\nB".into(),
        ..UiInputField::default()
    });
    let deleted = rig.pass(vec![
        press(Key::Home, CTRL),
        plain(Key::End),
        plain(Key::Delete),
    ]);
    assert_eq!(deleted.input.events, [changed("AB")]);
    let joined = rig.pass(vec![plain(Key::Enter), plain(Key::Backspace)]);
    assert_eq!(joined.input.events, [changed("A\nB"), changed("AB")]);
    assert_eq!(rig.caret(), (1, ""));
}

#[test]
fn multiline_tab_and_gamepad_keep_moving_focus_and_south_submits() {
    use egui::Key;
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "First\nSecond".into(),
        ..UiInputField::default()
    });
    rig.pass(vec![plain(Key::Tab)]);
    assert_eq!(rig.nav.focus.as_deref(), Some("ok"));

    let mut pad = GamepadFrame {
        connected: true,
        events: vec![GamepadEvent::Button(GamepadButton::DpadUp, true)],
        ..Default::default()
    };
    rig.pass_with_pad(Vec::new(), Some(&mut pad));
    assert_eq!(rig.nav.focus.as_deref(), Some("name"));
    assert!(pad.events.is_empty());

    pad.events = vec![GamepadEvent::Button(GamepadButton::South, true)];
    let submitted = rig.pass_with_pad(Vec::new(), Some(&mut pad));
    assert_eq!(submitted.input.events, [UiInput::Submit("name".into())]);
    assert_eq!(rig.text(), "First\nSecond");
    assert!(pad.events.is_empty());

    pad.events = vec![GamepadEvent::Button(GamepadButton::DpadDown, true)];
    rig.pass_with_pad(Vec::new(), Some(&mut pad));
    assert_eq!(rig.nav.focus.as_deref(), Some("ok"));
    assert!(pad.events.is_empty());
}

#[test]
fn multiline_tab_routes_text_later_in_the_pass_to_the_new_field() {
    let field = UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        ..UiInputField::default()
    };
    let mut rig = Rig::new(field.clone());
    Arc::make_mut(&mut rig.frame.plan).layers[0].rows[1]
        .button
        .as_mut()
        .unwrap()
        .input = Some(field);
    rig.pass(vec![text("first")]);
    let moved = rig.pass(vec![plain(egui::Key::Tab), text("second")]);
    assert_eq!(
        moved.input.events,
        [UiInput::TextChanged("ok".into(), "second".into())]
    );
    assert_eq!(rig.nav.input_text("ok"), Some("second"));
}

#[test]
fn multiline_right_stays_at_the_final_ltr_edge_after_an_rtl_line() {
    use egui::Key;
    let value = "שלום\nABC";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: value.into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::End, CTRL), plain(Key::ArrowRight)]);
    assert_eq!(rig.caret(), (value.len(), ""));
    rig.pass(vec![plain(Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (value.len() - 1, ""));
}

#[test]
fn multiline_horizontal_arrows_visit_both_edges_of_a_soft_wrap() {
    use egui::Key;
    let mut rig = Rig::new(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "Alpha beta gamma delta epsilon zeta".into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::Home, CTRL), plain(Key::End)]);
    let wrap = rig.nav.field_views.borrow()["name"].laid.galley.rows[0]
        .glyphs
        .len();
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(!rig.nav.caret("name").unwrap().0.before);

    rig.pass(vec![press(Key::ArrowRight, SHIFT)]);
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(rig.nav.caret("name").unwrap().0.before);
    rig.pass(vec![press(Key::ArrowRight, SHIFT)]);
    assert_eq!(rig.caret().0, wrap + 1);
    assert_eq!(rig.caret().1.len(), 1);
    rig.pass(vec![plain(Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(rig.nav.caret("name").unwrap().0.before);
    rig.pass(vec![plain(Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (wrap, ""));
    assert!(!rig.nav.caret("name").unwrap().0.before);
}

#[test]
fn multiline_horizontal_arrows_cross_a_hard_break_and_an_empty_row() {
    use egui::Key;
    let rtl = "שלום";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: format!("{rtl}\n\nABC"),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::Home, CTRL), plain(Key::End)]);
    assert_eq!(rig.caret(), (rtl.len(), ""));
    rig.pass(vec![plain(Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (rtl.len() + 1, ""));
    rig.pass(vec![press(Key::ArrowRight, SHIFT)]);
    assert_eq!(rig.caret(), (rtl.len() + 2, "\n"));
    rig.pass(vec![plain(Key::ArrowRight)]);
    assert_eq!(rig.caret(), (rtl.len() + 2, ""));
    rig.pass(vec![plain(Key::ArrowLeft), plain(Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (rtl.len(), ""));
}

#[test]
fn multiline_left_crosses_to_the_right_edge_of_a_wrapped_rtl_row() {
    use egui::Key;
    let value = "שלום Ali שלום Ali שלום Ali";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: value.into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::Home, CTRL)]);
    let next_row = rig.nav.field_views.borrow()["name"].laid.galley.rows[1].rect();
    let caret_rect = |rig: &Rig| {
        let (selection, _) = rig.nav.caret("name").unwrap();
        rig.nav.field_views.borrow()["name"]
            .laid
            .field_caret_rect(selection.field_place())
    };
    let mut from = caret_rect(&rig);
    for _ in value.chars() {
        rig.pass(vec![plain(Key::ArrowLeft)]);
        let to = caret_rect(&rig);
        if to.top() != from.top() {
            assert_eq!(to.top(), next_row.top());
            assert_at(to.left(), next_row.right());
            return;
        }
        assert!(to.left() < from.left(), "{to:?} left of {from:?}");
        from = to;
    }
    panic!("Left never crossed the wrap");
}

#[test]
fn multiline_word_moves_follow_the_current_rows_direction() {
    use egui::Key;
    let value = "שלום\none two";
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: value.into(),
        ..UiInputField::default()
    });
    rig.pass(vec![press(Key::End, CTRL), press(Key::ArrowLeft, CTRL)]);
    assert_eq!(rig.caret(), (value.find("two").unwrap(), ""));
    rig.pass(vec![press(Key::ArrowRight, CTRL)]);
    assert_eq!(rig.caret(), (value.len(), ""));
}

#[test]
fn password_paints_only_dots_and_never_copies_or_cuts_text() {
    use egui::Key;
    let field = UiInputField {
        content_type: UiInputContentType::Password,
        ..UiInputField::default()
    };
    let value = "Aé e\u{301}👍🏽 عربي";
    let dots = "•".repeat(10);
    let expected = std::slice::from_ref(&dots);
    let mut rig = mixed_rig(field.clone());
    let typed = rig.pass(vec![text(value)]);
    assert_eq!(typed.input.events, [changed(value)]);
    assert_eq!(typed.painted_text.as_slice(), expected);

    rig.pass(vec![press(Key::A, CTRL)]);
    let clipboard = rig.pass(vec![egui::Event::Copy, egui::Event::Cut]);
    assert!(clipboard.copied.is_empty());
    assert!(clipboard.input.events.is_empty());
    assert_eq!(rig.caret(), (value.len(), value));
    assert_eq!(clipboard.painted_text.as_slice(), expected);

    rig.frame = entry(field, Some(value));
    let unfocused = rig.pass(vec![plain(Key::Tab)]);
    assert_eq!(rig.nav.focus.as_deref(), Some("ok"));
    assert_eq!(unfocused.painted_text.as_slice(), expected);
}

#[test]
fn password_click_and_drag_use_dot_positions_in_a_right_to_left_game() {
    use egui::Key;
    let part = "é👍🏽";
    let value = format!("a{part} عربي");
    let mut rig = mixed_rig(UiInputField {
        content_type: UiInputContentType::Password,
        ..UiInputField::default()
    });
    rig.frame.direction.right_to_left = true;
    rig.pass(vec![text(&value)]);
    assert_at(caret_left(&rig.pass(vec![plain(Key::Home)])), LEFT);
    assert_eq!(rig.caret(), (0, ""));
    rig.pass(vec![plain(Key::ArrowRight)]);
    assert_eq!(rig.caret(), (1, ""));

    let dot_gap = |n| rig.gap(n * '•'.len_utf8());
    let (from, to) = (dot_gap(1), dot_gap(3));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    rig.pass(vec![egui::Event::PointerMoved(from), button(from, true)]);
    assert_eq!(rig.caret(), (1, ""));
    rig.pass(vec![egui::Event::PointerMoved(to)]);
    let selected = rig.pass(vec![button(to, false)]);
    assert_eq!(rig.caret(), (1 + part.len(), part));
    let boxes: Vec<_> = selected
        .fills
        .iter()
        .filter(|(_, color)| *color == rgba(SELECTION))
        .map(|(rect, _)| *rect)
        .collect();
    assert_eq!(boxes.len(), 1);
    assert_at(boxes[0].left(), from.x);
    assert_at(boxes[0].right(), to.x);
    assert_at(caret_left(&selected), to.x);
}

#[test]
fn password_word_commands_and_double_click_use_the_field_edges() {
    use egui::Key;
    let value = "hello عربي world";
    let mut rig = mixed_rig(UiInputField {
        content_type: UiInputContentType::Password,
        ..UiInputField::default()
    });
    rig.pass(vec![text(value), press(Key::ArrowLeft, CTRL)]);
    assert_eq!(rig.caret(), (0, ""));
    rig.pass(vec![
        plain(Key::ArrowRight),
        press(Key::ArrowRight, with_shift(CTRL)),
    ]);
    assert_eq!(rig.caret(), (value.len(), &value[1..]));

    let inside = rig.gap(2 * '•'.len_utf8());
    for pressed in [true, false, true, false] {
        rig.pass(vec![egui::Event::PointerButton {
            pos: inside,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    assert_eq!(rig.caret(), (value.len(), value));

    let deleted = rig.pass(vec![
        plain(Key::Home),
        plain(Key::ArrowRight),
        press(Key::Delete, CTRL),
    ]);
    assert_eq!(deleted.input.events, [changed("h")]);
    let deleted = rig.pass(vec![text("a b"), press(Key::Backspace, CTRL)]);
    assert_eq!(deleted.input.events, [changed("ha b"), changed("")]);
}

#[test]
fn a_combined_character_and_an_emoji_are_moved_over_and_removed_whole() {
    let mut rig = Rig::new(UiInputField::default());
    // e with a combining accent, a thumbs-up with a skin tone, then x.
    let accent = "e\u{301}";
    let thumb = "👍🏽";
    rig.pass(vec![text(&format!("{accent}{thumb}x"))]);
    rig.pass(vec![plain(egui::Key::ArrowLeft)]);
    let before_x = accent.len() + thumb.len();
    assert_eq!(rig.caret(), (before_x, ""));
    rig.pass(vec![plain(egui::Key::ArrowLeft)]);
    assert_eq!(
        rig.caret(),
        (accent.len(), ""),
        "over the emoji in one step"
    );
    rig.pass(vec![press(egui::Key::ArrowRight, SHIFT)]);
    assert_eq!(rig.caret(), (before_x, thumb), "the emoji selects whole");
    rig.pass(vec![plain(egui::Key::ArrowLeft)]);
    let gone = rig.pass(vec![plain(egui::Key::Backspace)]);
    assert_eq!(
        gone.input.events,
        [changed(&format!("{thumb}x"))],
        "the accent goes with its letter"
    );
    let gone = rig.pass(vec![plain(egui::Key::Delete)]);
    assert_eq!(gone.input.events, [changed("x")], "the skin tone goes too");
}

#[test]
fn copy_and_cut_send_the_selection_and_a_pasted_line_break_is_removed() {
    let mut rig = Rig::new(UiInputField::default());
    rig.pass(vec![text("Ada King")]);
    // Nothing selected: copy sends nothing and changes nothing.
    let nothing = rig.pass(vec![egui::Event::Copy]);
    assert!(nothing.copied.is_empty() && nothing.input.events.is_empty());
    assert!(nothing.input.keyboard, "the field still takes the copy");

    rig.pass(vec![press(egui::Key::ArrowLeft, with_shift(CTRL))]);
    let copy = rig.pass(vec![egui::Event::Copy]);
    assert_eq!(copy.copied, ["King"]);
    assert!(copy.input.events.is_empty(), "copy leaves the text");
    let cut = rig.pass(vec![egui::Event::Cut]);
    assert_eq!(cut.copied, ["King"]);
    assert_eq!(cut.input.events, [changed("Ada ")]);
    assert_eq!(rig.caret(), (4, ""));

    let pasted = rig.pass(vec![egui::Event::Paste("Lady\r\nLove\nlace".into())]);
    assert_eq!(
        pasted.input.events,
        [changed("Ada LadyLovelace")],
        "one line: the breaks are removed"
    );
}

#[test]
fn a_click_places_the_caret_a_drag_selects_and_a_double_click_takes_a_word() {
    let mut rig = Rig::new(UiInputField::default());
    rig.pass(vec![text("Ada King")]);
    // The runtime shows what was typed.
    rig.frame = entry(UiInputField::default(), Some("Ada King"));
    // Focus moves to OK; a click just right of the gap between d and a
    // brings it back with the caret there, not at the end.
    let between = rig.gap(2) + Vec2::new(1.0, 0.0);
    rig.pass(vec![plain(egui::Key::ArrowDown)]);
    assert_eq!(rig.nav.focus.as_deref(), Some("ok"));
    rig.pass(vec![egui::Event::PointerMoved(between)]);
    let down = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    rig.pass(vec![down(between, true)]);
    assert_eq!(rig.nav.focus.as_deref(), Some("name"));
    assert_eq!(rig.caret(), (2, ""));
    let up = rig.pass(vec![down(between, false)]);
    assert!(up.input.events.is_empty(), "a click changes no text");
    let typed = rig.pass(vec![text("r")]);
    assert_eq!(typed.input.events, [changed("Adra King")]);

    // A drag from the start of King to its end selects it.
    rig.time += 1.0;
    let (from, to) = (rig.gap(5), rig.gap(9));
    rig.pass(vec![egui::Event::PointerMoved(from)]);
    rig.pass(vec![down(from, true)]);
    rig.pass(vec![egui::Event::PointerMoved(to)]);
    rig.pass(vec![down(to, false)]);
    assert_eq!(rig.caret(), (9, "King"));

    // A double click in Adra selects the word.
    rig.time += 1.0;
    let inside = rig.gap(1);
    for pressed in [true, false, true, false] {
        rig.pass(vec![down(inside, pressed)]);
    }
    assert_eq!(rig.caret(), (4, "Adra"));
}

#[test]
fn caret_keys_stay_out_of_gameplay_only_while_a_field_has_focus() {
    // Each key pressed and let go, so the next pass's press is not a repeat.
    let keys = || {
        [
            plain(egui::Key::Home),
            plain(egui::Key::End),
            plain(egui::Key::Delete),
            press(egui::Key::ArrowLeft, CTRL),
            press(egui::Key::ArrowRight, SHIFT),
            press(egui::Key::A, CTRL),
        ]
        .into_iter()
        .flat_map(|down| {
            let egui::Event::Key { key, modifiers, .. } = down else {
                unreachable!()
            };
            let up = egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers,
            };
            [down, up]
        })
        .collect::<Vec<_>>()
    };
    let mut rig = Rig::new(UiInputField::default());
    rig.pass(vec![text("Ada")]);
    let held = rig.pass(keys());
    assert!(held.input.text_capture);
    assert!(
        held.native.transitions.is_empty(),
        "caret keys reached gameplay: {:?}",
        held.native.transitions
    );
    // Ctrl+S is still not the field's.
    let chord = rig.pass(vec![press(egui::Key::S, CTRL)]);
    assert_eq!(chord.native.transitions.len(), 1);
    assert_eq!(
        rig.text(),
        "Ada",
        "and nothing the keys did changed the text"
    );

    rig.pass(vec![plain(egui::Key::ArrowDown)]);
    assert_eq!(rig.nav.focus.as_deref(), Some("ok"));
    let free = rig.pass(keys());
    assert!(!free.input.text_capture);
    assert_eq!(
        free.native.transitions.len(),
        keys().len(),
        "with focus on a button every one reaches gameplay"
    );
}

#[test]
fn input_field_live_patch_clears_invalid_pending_text_before_the_next_letter() {
    for content_type in [UiInputContentType::Standard, UiInputContentType::Password] {
        for (draft, next) in [("a\nb", "c"), ("ab", "ac")] {
            let mut rig = Rig::new(UiInputField {
                line_type: UiInputLineType::MultiLineNewline,
                ..UiInputField::default()
            });
            let started = rig.pass(vec![text(draft), press(egui::Key::ArrowLeft, SHIFT)]);
            assert_eq!(started.input.events, [changed(draft)]);
            assert_eq!(rig.caret(), (draft.len() - 1, "b"));
            // The runtime publishes the new type before this view has seen
            // the typed text. The authored value is still empty.
            rig.frame = entry(
                UiInputField {
                    content_type,
                    ..UiInputField::default()
                },
                None,
            );
            let typed = rig.pass(vec![text("c")]);
            assert_eq!(typed.input.events, [changed(next)]);
            assert_eq!(rig.caret(), (next.len(), ""));
        }
    }
}

#[test]
fn a_script_setting_the_text_mid_edit_leaves_the_caret_inside_it() {
    let field = UiInputField::default();
    let mut rig = Rig::new(field.clone());
    rig.pass(vec![text("Ada Lovelace")]);
    rig.pass(vec![press(egui::Key::ArrowLeft, with_shift(CTRL))]);
    assert_eq!(rig.caret(), (4, "Lovelace"));
    // The script shortens it to less than where the caret was.
    rig.frame = entry(field.clone(), Some("Ada"));
    let scripted = rig.pass(Vec::new());
    assert!(scripted.input.events.is_empty());
    assert_eq!(rig.text(), "Ada");
    assert_eq!(rig.caret(), (3, ""), "at the end, and nothing selected");
    let typed = rig.pass(vec![text("m")]);
    assert_eq!(typed.input.events, [changed("Adam")]);
    // A longer text with a combined character, set with the caret at the
    // start: the caret goes to its end, and steps back over whole characters.
    rig.pass(vec![plain(egui::Key::Home)]);
    rig.frame = entry(field, Some("e\u{301}e\u{301}"));
    rig.pass(Vec::new());
    assert_eq!(rig.caret(), (6, ""));
    rig.pass(vec![plain(egui::Key::ArrowLeft)]);
    assert_eq!(rig.caret(), (3, ""));
}

#[test]
fn the_caret_blinks_on_the_tick_shows_where_it_is_and_the_view_follows_it() {
    let mut rig = Rig::new(UiInputField::default());
    let ink = egui::Color32::from_rgba_unmultiplied(26, 26, 26, 255);
    let carets = |pass: &Pass| {
        pass.fills
            .iter()
            .filter(|(rect, fill)| *fill == ink && rect.width() == 2.0)
            .map(|(rect, _)| rect.left())
            .collect::<Vec<_>>()
    };
    rig.session.tick = 100;
    rig.pass(vec![text("Ada King")]);
    rig.pass(vec![plain(egui::Key::Home), plain(egui::Key::ArrowRight)]);
    let lit = rig.pass(Vec::new());
    let gap = rig.gap(1);
    assert_eq!(carets(&lit), [gap.x], "drawn after the A, not at the end");
    rig.session.tick = 100 + BLINK_TICKS;
    assert!(
        carets(&rig.pass(Vec::new())).is_empty(),
        "dark half the time"
    );
    rig.session.tick = 100 + 2 * BLINK_TICKS;
    assert_eq!(carets(&rig.pass(Vec::new())).len(), 1, "lit again");
    // A key lights it at once and holds it for a moment.
    rig.session.tick = 100 + 3 * BLINK_TICKS;
    assert_eq!(carets(&rig.pass(vec![plain(egui::Key::End)])).len(), 1);
    rig.session.tick = 100 + 4 * BLINK_TICKS - 1;
    assert_eq!(carets(&rig.pass(Vec::new())).len(), 1);
    // Paused, the tick stops and the caret holds lit.
    rig.session.tick = 100 + 4 * BLINK_TICKS;
    rig.session.paused = true;
    assert_eq!(carets(&rig.pass(Vec::new())).len(), 1);
    rig.session.paused = false;

    // A selection draws as a tinted box behind its text.
    rig.pass(vec![press(egui::Key::ArrowLeft, with_shift(CTRL))]);
    let selected = rig.pass(Vec::new());
    let (start, end) = (rig.gap(4), rig.gap(8));
    let tint = rgba(SELECTION);
    let boxes: Vec<_> = selected
        .fills
        .iter()
        .filter(|(_, fill)| *fill == tint)
        .map(|(rect, _)| (rect.left(), rect.right()))
        .collect();
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    let (left, right) = boxes[0];
    assert!((left - start.x).abs() < 0.01 && (right - end.x).abs() < 0.01);

    // A text longer than the box: at the end the view shows the end; Home
    // brings the start back, and the view moves only as far as it must.
    rig.pass(vec![
        plain(egui::Key::End),
        text(" of Lovelace and Babbage"),
    ]);
    let inner_right = 174.0;
    assert!(rig.nav.field_scroll("name") > 0.0);
    assert!(rig.gap(rig.text().len()).x <= inner_right);
    rig.pass(vec![plain(egui::Key::Home)]);
    rig.pass(Vec::new());
    assert_eq!(rig.nav.field_scroll("name"), 0.0);
    rig.pass(vec![plain(egui::Key::ArrowRight)]);
    rig.pass(Vec::new());
    assert_eq!(
        rig.nav.field_scroll("name"),
        0.0,
        "the caret is still in sight"
    );
}

/// A field over fonts with Arabic and Hebrew letters.
fn mixed_rig(field: UiInputField) -> Rig {
    let mut rig = Rig::new(field);
    rig.ctx = crate::bidi_text::tests::context();
    rig
}

const LONG_NOTES: [(&str, &str, char); 2] =
    [("Latin", "abcdefgh", 'e'), ("Arabic", "سلامبرحن", 'م')];

fn type_the_last_letter_in_a_long_note(
    alphabet: &str,
    letter: char,
    edit: impl FnOnce(&mut Rig, Vec<egui::Event>) -> Pass,
) {
    let max_length = UiInputField::MAX_LENGTH;
    let alphabet: Vec<char> = alphabet.chars().collect();
    let letters = alphabet.as_slice();
    // Vary the words so that warming the field also fills the font cache
    // as it would for a note with many distinct words.
    let before: String = (0_usize..)
        .flat_map(|mut word| {
            (0..5)
                .map(move |_| {
                    let letter = letters[word % letters.len()];
                    word /= letters.len();
                    letter
                })
                .chain([' '])
        })
        .take(max_length as usize - 1)
        .collect();
    let mut after = before.clone();
    after.push(letter);
    assert_eq!(after.chars().count(), max_length as usize);

    // Use the Notes and Password sample's field size and text settings.
    let mut rig = mixed_rig(UiInputField {
        line_type: UiInputLineType::MultiLineSubmit,
        text: before,
        max_length,
        font_size: 24.0,
        ..UiInputField::default()
    });
    rig.screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
    let layer = &mut Arc::make_mut(&mut rig.frame.plan).layers[0];
    layer.reference_height = 1080.0;
    layer.rows.truncate(1);
    let rect = layer.rows[0].rect.as_mut().unwrap();
    rect.offset_min = [-210.0, -20.0];
    rect.offset_max = [210.0, 100.0];
    let warm = rig.pass(Vec::new());
    assert!(warm.input.events.is_empty());
    assert!(rig.nav.field_views.borrow()["name"].laid.galley.rows.len() > 1);

    let typed = edit(&mut rig, vec![text(&letter.to_string())]);
    assert_eq!(typed.input.events, [changed(&after)]);
    assert_eq!(typed.painted_text, [after]);
}

#[test]
fn a_long_multiline_note_accepts_and_paints_its_last_letter() {
    for (_, alphabet, letter) in LONG_NOTES {
        type_the_last_letter_in_a_long_note(alphabet, letter, Rig::pass);
    }
}

/// Run this focused test in release with `--ignored --nocapture` on a
/// quiet machine. Record machine load with `uptime` before and after.
#[test]
#[ignore = "release timing probe"]
fn bench_multiline_input_field_typing_at_max_length() {
    use std::time::{Duration, Instant};

    const ROUNDS: usize = 15;
    let mut samples: [Vec<Duration>; LONG_NOTES.len()] = Default::default();
    for _ in 0..ROUNDS {
        // Alternate languages so both see the same machine load.
        for ((_, alphabet, letter), samples) in LONG_NOTES.into_iter().zip(&mut samples) {
            type_the_last_letter_in_a_long_note(alphabet, letter, |rig, events| {
                let start = Instant::now();
                let typed = rig.pass(events);
                samples.push(start.elapsed());
                typed
            });
        }
    }
    for ((language, _, _), samples) in LONG_NOTES.into_iter().zip(&mut samples) {
        samples.sort_unstable();
        println!(
            "{language} multiline input and paint to {} characters ({ROUNDS} passes): median {:?}, min {:?}, max {:?}",
            UiInputField::MAX_LENGTH,
            samples[ROUNDS / 2],
            samples[0],
            samples[ROUNDS - 1],
        );
    }
}

/// Where the lit caret was painted.
fn caret_left(pass: &Pass) -> f32 {
    caret_left_matching_width(pass, |width| width == 2.0)
}

fn multiline_caret_left(pass: &Pass) -> f32 {
    caret_left_matching_width(pass, |width| (width - 2.0).abs() <= 1.0 / 32.0)
}

fn caret_left_matching_width(pass: &Pass, matches: impl Fn(f32) -> bool) -> f32 {
    let color = rgba(UiInputField::default().text_color);
    let carets: Vec<_> = pass
        .fills
        .iter()
        .filter(|(rect, fill)| *fill == color && matches(rect.width()))
        .collect();
    assert_eq!(carets.len(), 1, "{:?}", pass.fills);
    carets[0].0.left()
}

/// The box's text runs from x 26 to 174, less the caret's width.
/// egui rounds a text's size, so a place is right to a thirty-second.
const LEFT: f32 = 26.0;
const RIGHT: f32 = 172.0;

fn assert_at(x: f32, wanted: f32) {
    assert!((x - wanted).abs() <= 1.0 / 32.0, "{x}, not {wanted}");
}

#[test]
fn arrows_move_the_caret_that_way_on_screen_in_mixed_text() {
    use egui::Key;
    let mixed = "שלום Ali";
    let count = 8;
    let mut rig = mixed_rig(UiInputField::default());
    let typed = rig.pass(vec![text(mixed)]);
    assert_eq!(typed.input.events, [changed(mixed)]);
    // The line starts at the right: Home is there and End at its left.
    let end = caret_left(&rig.pass(vec![plain(Key::End)]));
    let home = caret_left(&rig.pass(vec![plain(Key::Home)]));
    assert_at(home, RIGHT);
    assert!(end > LEFT + 20.0 && end < home - 40.0, "{end}");
    assert_eq!(rig.caret(), (0, ""));

    // From one end to the other, one character a press, whatever its
    // direction; at the end the caret stays.
    let mut at = home;
    let mut stops = vec![0];
    for _ in 0..count {
        let next = caret_left(&rig.pass(vec![plain(Key::ArrowLeft)]));
        assert!(next < at, "{next} left of {at}");
        at = next;
        stops.push(rig.caret().0);
    }
    assert_eq!(at, end);
    // Through the Hebrew word in reading order, then through the Latin one
    // from its end to its start.
    assert_eq!(stops, [0, 2, 4, 6, 8, 9, 11, 10, 9]);
    assert_eq!(caret_left(&rig.pass(vec![plain(Key::ArrowLeft)])), end);
    for _ in 0..count {
        let next = caret_left(&rig.pass(vec![plain(Key::ArrowRight)]));
        assert!(next > at, "{next} right of {at}");
        at = next;
    }
    assert_eq!(at, home);
}

#[test]
fn deleting_typing_and_pasting_go_by_reading_order_in_mixed_text() {
    use egui::Key;
    let mut rig = mixed_rig(UiInputField::default());
    rig.pass(vec![text("שלום Ali")]);
    // At the end Backspace takes the last character read, the i.
    let erased = rig.pass(vec![plain(Key::Backspace)]);
    assert_eq!(erased.input.events, [changed("שלום Al")]);
    // One to the left of the line's start is after the first letter.
    rig.pass(vec![plain(Key::Home), plain(Key::ArrowLeft)]);
    let deleted = rig.pass(vec![plain(Key::Delete)]);
    assert_eq!(deleted.input.events, [changed("שום Al")]);
    let pasted = rig.pass(vec![egui::Event::Paste("5ל".into())]);
    assert_eq!(pasted.input.events, [changed("ש5לום Al")]);
    assert_eq!(rig.caret(), ("ש5ל".len(), ""));
    // By word, toward the end of the line, which is to the left.
    rig.pass(vec![press(Key::ArrowLeft, CTRL)]);
    assert_eq!(rig.caret(), ("ש5לום".len(), ""));
    rig.pass(vec![press(Key::ArrowRight, CTRL)]);
    assert_eq!(rig.caret(), (0, ""));
}

#[test]
fn a_selection_over_two_directions_is_drawn_in_its_parts() {
    use egui::Key;
    let mut rig = mixed_rig(UiInputField::default());
    let mixed = "שלום Ali";
    rig.pass(vec![text(mixed)]);
    let boxes = |pass: &Pass| {
        let mut boxes: Vec<_> = pass
            .fills
            .iter()
            .filter(|(_, fill)| *fill == rgba(SELECTION))
            .map(|(rect, _)| rect.x_range())
            .collect();
        boxes.sort_by(|a, b| a.min.total_cmp(&b.min));
        boxes
    };
    let all = boxes(&rig.pass(vec![press(Key::A, CTRL)]));
    assert_eq!(all.len(), 1);
    assert_at(all[0].max, RIGHT);
    // From after the second letter to after the l of Ali: the rest of the
    // Hebrew, the space and "Al", with the i between them unselected.
    rig.pass(vec![
        plain(Key::Home),
        plain(Key::ArrowLeft),
        plain(Key::ArrowLeft),
    ]);
    let moves = vec![press(Key::ArrowLeft, SHIFT); 4];
    rig.pass(moves);
    assert_eq!(rig.caret(), ("שלום Al".len(), "ום Al"));
    let parts = boxes(&rig.pass(Vec::new()));
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert!(parts[0].min == all[0].min && parts[0].max < parts[1].min);
    // Without Shift, Right goes to the right end of what is selected.
    let right = caret_left(&rig.pass(vec![plain(Key::ArrowRight)]));
    assert!((right - parts[1].max).abs() < 0.01, "{right} {parts:?}");
    // A press beside a letter puts the caret there.
    let press_at = |x: f32| egui::Event::PointerButton {
        pos: Pos2::new(x, 100.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let pressed = rig.pass(vec![
        egui::Event::PointerMoved(Pos2::new(parts[1].max - 1.0, 100.0)),
        press_at(parts[1].max - 1.0),
    ]);
    assert!((caret_left(&pressed) - parts[1].max).abs() < 0.01);
    assert_eq!(rig.caret(), ("של".len(), ""));
}

#[test]
fn a_field_starts_on_the_side_of_its_language_or_its_text() {
    let mut rig = mixed_rig(UiInputField::default());
    let (strings, arabic) = (Arc::default(), Arc::from("ar"));
    rig.frame.show_language(&strings, &arabic, true);
    // Empty, and with Latin letters: at the right, read from left to right.
    let empty = rig.pass(Vec::new());
    assert_at(caret_left(&empty), RIGHT);
    let typed = rig.pass(vec![text("Ali")]);
    assert_at(caret_left(&typed), RIGHT);
    let home = caret_left(&rig.pass(vec![plain(egui::Key::Home)]));
    assert!(home < RIGHT - 10.0);
    // In English, Latin text is at the left as before.
    rig.frame.show_language(&strings, &Arc::from("en"), false);
    assert_at(caret_left(&rig.pass(Vec::new())), LEFT);
}

#[test]
fn multiline_rows_align_to_the_side_of_the_language_or_their_text() {
    use egui::Key;
    let field = UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        font_size: 12.0,
        ..UiInputField::default()
    };
    let mut rig = mixed_rig(field.clone());
    rig.frame
        .show_language(&Arc::default(), &Arc::from("ar"), true);
    let empty = rig.pass(Vec::new());
    assert_at(multiline_caret_left(&empty), RIGHT);
    assert_at(
        rig.nav.field_views.borrow()["name"].laid.galley.rows[0]
            .rect()
            .right()
            + LEFT,
        RIGHT,
    );

    // Up is handled before the new text is painted. The right edges of the
    // short and long rows must be in the same column in both layouts.
    let moved = rig.pass(vec![text("WWWW\nW"), plain(Key::ArrowUp)]);
    assert_eq!(rig.caret(), (4, ""));
    assert_at(multiline_caret_left(&moved), RIGHT);

    let mut rig = mixed_rig(UiInputField {
        text: "שלום\nabc".into(),
        ..field
    });
    let rect = Arc::make_mut(&mut rig.frame.plan).layers[0].rows[0]
        .rect
        .as_mut()
        .unwrap();
    rect.offset_min[1] = -42.0;
    rect.offset_max[1] = 42.0;
    rig.pass(Vec::new());
    let views = rig.nav.field_views.borrow();
    let view = &views["name"];
    let rows = &view.laid.galley.rows;
    assert_at(view.origin.x + rows[0].rect().right(), RIGHT);
    assert_at(view.origin.x + rows[1].rect().left(), LEFT);
    let point = Pos2::new(RIGHT - 0.5, view.origin.y + rows[0].rect().center().y);
    drop(views);
    let pressed = rig.pass(vec![
        egui::Event::PointerMoved(point),
        egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    assert!(pressed.input.pointer, "click at {point:?}");
    assert_eq!(rig.caret(), (0, ""));
    assert_at(multiline_caret_left(&pressed), RIGHT);
}

#[test]
fn a_long_right_to_left_text_keeps_its_caret_in_sight() {
    let mut rig = mixed_rig(UiInputField::default());
    let long = "שלום עולם שלום עולם שלום";
    rig.pass(vec![text(long)]);
    let end = caret_left(&rig.pass(vec![plain(egui::Key::End)]));
    // The end of the text is at the left edge.
    assert_at(end, LEFT);
    let home = caret_left(&rig.pass(vec![plain(egui::Key::Home)]));
    assert_at(home, RIGHT);
}
