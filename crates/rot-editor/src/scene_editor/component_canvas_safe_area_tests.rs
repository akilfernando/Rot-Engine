//! A phone size in the Game view: the safe area in Edit Canvas and in a
//! capture's Canvas, and in Play the edges and fingers a script reads.
//! The mouse events are made here; nobody touched a screen.
use super::*;
use crate::strings::Text;
use rot_scene::component_scene::ComponentScene;

const NOTCH: [u32; 2] = [1170, 2532];
const NOTCH_SIDEWAYS: [u32; 2] = [2532, 1170];

fn set_safe_area(scene: &mut ComponentScene) {
    for part in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::UiCanvas(canvas) = &mut part.kind {
            canvas.safe_area = true;
        }
    }
}

fn show(game: &mut Game, size: [u32; 2]) -> Rect {
    game.editor.workspace.prefs.game_size = GameViewSize::fixed(size);
    game.frame(vec![]);
    game.frame(vec![]);
    game.editor.game_view.picture.unwrap()
}

/// How far an element's edges are from the picture's, in the phone's pixels:
/// left, top, right, bottom.
fn gaps(game: &Game, id: &str, picture: Rect, size: [u32; 2]) -> [f32; 4] {
    let rect = game.row(id).rect;
    let scale = size[0] as f32 / picture.width();
    [
        rect.left() - picture.left(),
        rect.top() - picture.top(),
        picture.right() - rect.right(),
        picture.bottom() - rect.bottom(),
    ]
    .map(|gap| gap * scale)
}

fn near(value: [f32; 4], expected: [f32; 4]) {
    let close = value.iter().zip(expected).all(|(a, b)| (a - b).abs() < 3.0);
    assert!(close, "{value:?}, expected {expected:?}");
}

/// The card sits 24 units from the top left and the bar 24 from three
/// edges; a unit is a 360th of the picture's height.
#[test]
fn safe_area_moves_a_canvas_off_the_notch_and_only_with_the_switch() {
    let mut plain = Game::new();
    let mut safe = Game::with_scene(set_safe_area);
    for (size, area) in [
        (NOTCH, [0.0, 141.0, 0.0, 102.0]),
        (NOTCH_SIDEWAYS, [141.0, 0.0, 141.0, 63.0]),
    ] {
        let unit = size[1] as f32 / 360.0;
        let edge = 24.0 * unit;
        let picture = show(&mut plain, size);
        let card = gaps(&plain, "status-card", picture, size);
        let bar = gaps(&plain, "action-bar", picture, size);
        near([card[0], card[1], 0.0, 0.0], [edge, edge, 0.0, 0.0]);
        near([bar[0], 0.0, bar[2], bar[3]], [edge, 0.0, edge, edge]);

        assert_eq!(show(&mut safe, size), picture);
        let moved = gaps(&safe, "status-card", picture, size);
        near(
            [moved[0], moved[1], 0.0, 0.0],
            [edge + area[0], edge + area[1], 0.0, 0.0],
        );
        // The bar is still stretched between the edges, now the safe ones.
        let moved = gaps(&safe, "action-bar", picture, size);
        near(
            [moved[0], 0.0, moved[2], moved[3]],
            [edge + area[0], 0.0, edge + area[2], edge + area[3]],
        );
        // Only its place changed: not its size, its text or the scale.
        let (before, after) = (plain.row("status-card"), safe.row("status-card"));
        assert!((before.rect.size() - after.rect.size()).length() < 0.01);
        assert_eq!(before.scale, after.scale);
    }
    // Any other size is safe to its edges.
    assert_eq!(
        show(&mut plain, [1920, 1080]),
        show(&mut safe, [1920, 1080])
    );
    assert_eq!(plain.row("status-card").rect, safe.row("status-card").rect);
}

#[test]
fn dragging_in_a_safe_area_moves_the_authored_place_by_the_pointer() {
    let mut game = Game::with_scene(set_safe_area);
    // On its side the phone has room for the whole card.
    show(&mut game, NOTCH_SIDEWAYS);
    game.editor.select(Some("status-card".into()));
    game.frame(vec![]);
    game.frame(vec![]);
    let before = game.rect("status-card");
    let row = game.row("status-card");
    let (scale, shown) = (row.scale, row.rect);
    // Beside the card's Text, which a press would pick instead.
    let at = egui::pos2(shown.right() - 20.0, shown.center().y);
    game.button(at, true);
    let there = at + egui::vec2(20.0, 30.0) * scale;
    game.frame(vec![egui::Event::PointerMoved(there)]);
    // The outline is under the pointer while it moves, and stays there.
    let dragged = game.row("status-card").rect;
    assert!((dragged.min - shown.min - (there - at)).length() < 0.1);
    game.button(there, false);
    game.frame(vec![]);
    let after = game.rect("status-card");
    close(after.offset_min[0], before.offset_min[0] + 20.0);
    close(after.offset_min[1], before.offset_min[1] - 30.0);
    assert_eq!(after.anchor_min, before.anchor_min, "nothing of the phone");
    assert_eq!(after.anchor_max, before.anchor_max);
    let settled = game.row("status-card").rect;
    assert!((settled.min - dragged.min).length() < 0.1);
}

#[cfg(any(unix, windows))]
#[test]
fn a_capture_lays_the_canvas_out_as_the_view_does() {
    let mut game = Game::with_scene(set_safe_area);
    show(&mut game, NOTCH);
    let top = |game: &mut Game| {
        let ctx = game.ctx.clone();
        let frame = game.editor.game_capture_frame(&ctx, [4096, 4096]).unwrap();
        let card = game.object("status-card");
        let ui = frame.draw.ui().unwrap();
        let rows = ui.plan.layers.iter().flat_map(|layer| &layer.rows);
        let row = rows.into_iter().find(|row| row.owner_index == card);
        (
            frame.size,
            row.unwrap().rect.as_ref().unwrap().anchor_max[1],
        )
    };
    let (size, anchor) = top(&mut game);
    assert_eq!(size, NOTCH);
    assert!((anchor - (1.0 - 141.0 / 2532.0)).abs() < 1e-3, "{anchor}");
    game.editor.workspace.prefs.game_size = GameViewSize::fixed([1920, 1080]);
    assert_eq!(top(&mut game).1, 1.0);
}

/// What one Play on the notch phone logs: the edges, then each finger.
const PROBE: &str = r#"
local told = false
return {
    on_update = function(_, _, _, h)
        local screen = h.screen()
        if screen and not told then
            told = true
            h.log("screen " .. screen.width .. "x" .. screen.height
                .. " safe " .. screen.safe.top .. ".." .. screen.safe.bottom)
        end
        for _, touch in ipairs(h.touches()) do
            if touch.phase ~= "moved" then
                h.log(string.format("finger %d %s %.0f %.0f %s", touch.id, touch.phase,
                    touch.x, touch.y, tostring(touch.mouse)))
            end
        end
    end,
}
"#;

fn play(game: &mut Game, what: &str, done: impl Fn(&[String]) -> bool) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        workspace_frame(game, vec![]);
        let lines = lines(game);
        if done(&lines) {
            return lines;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: {lines:?}, {:?}, {:?}, playing {}",
            game.editor.error,
            game.editor.runtime.status,
            game.editor.runtime.in_play_mode(),
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn workspace_frame(game: &mut Game, events: Vec<egui::Event>) {
    game.frame_with(events, |editor, ui| {
        editor.show_workspace(ui, true);
    });
}

fn lines(game: &Game) -> Vec<String> {
    let entries = game.editor.console.entries();
    entries.map(|entry| entry.text.to_string()).collect()
}

#[test]
fn ctrl_and_the_mouse_give_a_playing_script_two_fingers() {
    let mut game = Game::with_scene(|scene| {
        // The sample's own script is not in this project.
        for object in &mut scene.objects {
            object
                .components
                .retain(|part| !matches!(part.kind, Component::Script { .. }));
        }
        let holder = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(serde_json::json!({
                "id": "probe-script", "enabled": true, "type": "script",
                "source_kind": "asset",
                "binding": {"object_id": holder, "enabled": true,
                    "source_id": "probe", "properties": {}}
            }))
            .unwrap(),
        );
    });
    let root = game._project.path().to_owned();
    std::fs::write(root.join("probe.lua"), PROBE).unwrap();
    let mut store = rot_assets::AssetStore::open(&root).unwrap();
    store.import("probe", "probe.lua").unwrap();
    game.editor.assets = Some(store);
    game.editor.game_view.canvas_design.exit();
    game.editor.workspace.prefs.game_size = GameViewSize::fixed(NOTCH);
    workspace_frame(&mut game, vec![]);
    game.editor.command(Action::Play);
    workspace_frame(&mut game, vec![]);
    // Only a Game view that is drawn has a screen.
    game.editor
        .show_pane(super::super::super::Pane::Game, false);
    play(&mut game, "the screen's edges", |lines| {
        lines
            .iter()
            .any(|line| line.contains("screen 1170x2532 safe 141..2430"))
    });

    // Take the game's input with a click, then press with Ctrl held.
    let picture = game.editor.game_view.picture.unwrap();
    let at = picture.center() + egui::vec2(20.0, 10.0);
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let press = |pressed, modifiers| {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            },
        ]
    };
    for pressed in [true, false] {
        workspace_frame(&mut game, press(pressed, egui::Modifiers::NONE));
    }
    play(&mut game, "the game's input", |_| true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !game.editor.runtime.input_owned() {
        workspace_frame(&mut game, vec![]);
        assert!(std::time::Instant::now() < deadline, "no input lease");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        !lines(&game).iter().any(|line| line.contains("finger")),
        "the mouse alone is no finger"
    );
    workspace_frame(&mut game, press(true, ctrl));
    let fingers = |lines: &[String], phase: &str| -> Vec<[f32; 3]> {
        let mut found = Vec::new();
        for line in lines {
            let Some(start) = line.find("finger ") else {
                continue;
            };
            let words: Vec<_> = line[start..].split_whitespace().collect();
            if words[2] == phase {
                let mouse = f32::from(u8::from(words[5].starts_with("true")));
                found.push([words[3].parse().unwrap(), words[4].parse().unwrap(), mouse]);
            }
        }
        found
    };
    let said = play(&mut game, "two fingers", |lines| {
        fingers(lines, "began").len() == 2
    });
    let began = fingers(&said, "began");
    // In the phone's pixels, across the middle from each other; the first
    // is the mouse too.
    let scale = NOTCH[0] as f32 / picture.width();
    assert!(
        (began[0][0] - (585.0 + 20.0 * scale)).abs() < 2.0,
        "{began:?}"
    );
    assert!((began[0][1] - (1266.0 + 10.0 * scale)).abs() < 2.0);
    assert!(
        (began[0][0] + began[1][0] - 1170.0).abs() < 2.0,
        "{began:?}"
    );
    assert!(
        (began[0][1] + began[1][1] - 2532.0).abs() < 2.0,
        "{began:?}"
    );
    assert_eq!((began[0][2], began[1][2]), (1.0, 0.0));
    assert!(fingers(&said, "ended").is_empty());

    workspace_frame(&mut game, press(false, ctrl));
    play(&mut game, "both fingers ended", |lines| {
        fingers(lines, "ended").len() == 2
    });
    game.editor.command(Action::Play);
}

/// The menu's rows, and that a phone's size names it.
#[test]
fn the_size_menu_names_phones_by_shape_and_pixels() {
    use rot_app::creation::DEFAULT_WINDOW_SIZE;
    let label = |size| {
        let label = GameViewSize::fixed(size).label(DEFAULT_WINDOW_SIZE);
        label.text().to_owned()
    };
    assert_eq!(label(NOTCH), "Phone, Notch (1170 × 2532)");
    assert_eq!(label(NOTCH_SIDEWAYS), "Phone, Notch (2532 × 1170)");
    assert_eq!(label([1171, 2532]), "1171 × 2532");
    assert!(Text::PhoneFingers.plain().contains("Ctrl"));
}

/// A popup scrolls past 400 points, and what the last rows say would hide.
#[test]
fn the_size_menu_shows_every_row_and_names_each_phone_size() {
    use rot_app::creation::DEFAULT_WINDOW_SIZE;
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut choice = GameViewSize::fixed(NOTCH_SIDEWAYS);
    let mut custom = CustomResolution::default();
    let mut height = 0.0;
    let mut names = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rows = ui.scope(|ui| {
                let pixels = Some([320, 180]);
                game_size_menu(ui, &mut choice, &mut custom, DEFAULT_WINDOW_SIZE, pixels)
            });
            assert!(!rows.inner, "nothing was chosen");
            height = rows.response.rect.height();
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.unwrap();
        names = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label().map(str::to_owned))
            .collect();
    }
    // What a popup's first size leaves inside its frame.
    let style = ctx.global_style();
    let frame = egui::Frame::popup(&style).total_margin().sum().y;
    let room = style.spacing.default_area_size.y - frame;
    assert!(height <= room, "{height} of {room}");
    for view in phone::PhoneView::all() {
        let [width, height] = view.size();
        let name = format!("{} ({width} × {height})", view.name().plain());
        assert!(names.contains(&name), "{name}: {names:?}");
    }
}
