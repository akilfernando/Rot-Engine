//! The Input Field's caret, selection and clipboard: keys, pointer and
//! drawing, through the same navigation and painter the editor and the
//! player use. Clipboard text goes to egui's output, never the system.
use super::*;
use crate::{
    game_ui::{rgba, SELECTION},
    hud::GameUiPainter,
    TextureMap,
};
use rot_scene::game_ui::{UiButton, UiDrawPlan, UiLayer, UiOverride, UiRect, UiRow};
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
    }
}

/// What one pass gives: the input, gameplay's view of the keys, the text
/// sent to the clipboard and the filled rects painted.
struct Pass {
    input: GameUiInput,
    native: rot_scene::input::NativeInputFrame,
    copied: Vec<String>,
    fills: Vec<(Rect, egui::Color32)>,
}

struct Rig {
    ctx: egui::Context,
    nav: GameUiNavigation,
    painter: GameUiPainter,
    frame: UiFrame,
    session: UiSession,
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
            time: 0.0,
        }
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0))
    }

    /// One input pass and one painting, as the Game view and the player run.
    fn pass(&mut self, events: Vec<egui::Event>) -> Pass {
        let mut input = None;
        let mut native = None;
        self.time += 1.0 / 60.0;
        let (nav, painter, frame, session) =
            (&mut self.nav, &mut self.painter, &self.frame, &self.session);
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Self::screen()),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                input = Some(nav.interact(
                    ui,
                    Self::screen(),
                    Some(frame),
                    session,
                    None,
                    true,
                    true,
                    false,
                ));
                native =
                    Some(crate::NativeActionInput::default().frame(ui.ctx(), Some(Self::screen())));
                let layer = ui.ctx().layer_painter(egui::LayerId::background());
                painter.paint_with_navigation(
                    &layer,
                    Self::screen(),
                    frame,
                    &TextureMap::new(),
                    Some(nav),
                );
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
        Pass {
            input: input.unwrap(),
            native: native.unwrap(),
            copied,
            fills,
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
        let cursor = egui::text::CCursor::new(caret::char_index(self.text(), at));
        view.origin + view.galley.pos_from_cursor(cursor).center().to_vec2()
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
