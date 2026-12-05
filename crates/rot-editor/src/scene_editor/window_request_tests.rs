//! Editor Play and `host.window`: the calls succeed and are recorded for
//! the Game view, and the editor never asks the window system for a new
//! size, position or mode.
use super::super::ComponentWorkspace;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::window_settings::{WindowChange, WindowMode, WindowRequest};
use rot_scene::{Scene, Session};

const MENU: &str = r#"return {
    on_start = function(_, _, host)
        host.window.set({ mode = "Borderless", vsync = true })
    end,
    on_update = function(_, _, _, host)
        host.window.set({ mode = "Windowed", width = 960, height = 540, vsync = false })
        -- Editor Play reads the fixed headless window, whatever was asked.
        local now = host.window.get()
        assert(now.mode == "Windowed" and now.width == 1280 and now.vsync)
    end,
}"#;

fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("menu.lua"), MENU).unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let menu = scene.objects[0].id.clone();
    scene.objects[0].components.push(
        serde_json::from_value(serde_json::json!({
            "id":"menu-script","enabled":true,"type":"script","source_kind":"asset",
            "binding":{"object_id":menu,"enabled":true,"source_id":"menu","properties":{}}
        }))
        .unwrap(),
    );
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store.import("menu", "menu.lua").unwrap();
    editor.assets = Some(store);
    (folder, editor)
}

/// One editor frame; returns the window commands it sent and its labels.
fn frame(
    ctx: &egui::Context,
    time: &mut f64,
    editor: &mut ComponentWorkspace,
) -> (Vec<egui::ViewportCommand>, Vec<String>) {
    *time += 1.0 / 60.0;
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            time: Some(*time),
            ..Default::default()
        },
        |ui| {
            // With views drawn, so the Game view and its status line show.
            editor.show_workspace(ui, true);
        },
    );
    output.textures_delta.clear();
    let commands = output
        .viewport_output
        .values()
        .flat_map(|viewport| viewport.commands.iter().cloned())
        .filter(|command| {
            matches!(
                command,
                egui::ViewportCommand::InnerSize(_)
                    | egui::ViewportCommand::OuterPosition(_)
                    | egui::ViewportCommand::Fullscreen(_)
                    | egui::ViewportCommand::Maximized(_)
                    | egui::ViewportCommand::Minimized(_)
                    | egui::ViewportCommand::Decorations(_)
                    | egui::ViewportCommand::MinInnerSize(_)
                    | egui::ViewportCommand::MaxInnerSize(_)
                    | egui::ViewportCommand::Resizable(_)
                    | egui::ViewportCommand::BeginResize(_)
                    | egui::ViewportCommand::StartDrag
            )
        })
        .collect();
    let labels = output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    (commands, labels)
}

#[test]
fn editor_play_records_window_requests_and_never_resizes_the_editor() {
    let (_folder, mut editor) = project();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut time = 0.0;
    frame(&ctx, &mut time, &mut editor);
    editor.command(Action::Play);
    frame(&ctx, &mut time, &mut editor);
    // Bring the Game view forward so its status line is drawn.
    editor.show_pane(super::Pane::Game, false);
    let expected = WindowRequest {
        reset: false,
        change: WindowChange {
            mode: Some(WindowMode::Windowed),
            size: Some([960, 540]),
            vsync: Some(false),
        },
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut sent = Vec::new();
    let mut shown = false;
    loop {
        let (commands, labels) = frame(&ctx, &mut time, &mut editor);
        sent.extend(commands);
        let recorded = editor
            .runtime
            .displayed_frame()
            .and_then(|frame| frame.window_request);
        shown |= labels
            .iter()
            .any(|label| label == "Window: Windowed · 960 × 540 · Vertical Sync Off");
        if recorded == Some(expected) && shown {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{recorded:?} {} {labels:?}",
            editor.runtime.status
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // A few more Play frames still ask for nothing.
    for _ in 0..10 {
        sent.extend(frame(&ctx, &mut time, &mut editor).0);
    }
    assert!(editor.runtime.in_play_mode());
    assert!(sent.is_empty(), "{sent:?}");
}

#[test]
fn the_game_view_line_names_each_field_asked_for() {
    let text = super::window_request_text;
    let reset = WindowRequest {
        reset: true,
        change: WindowChange {
            vsync: Some(true),
            ..Default::default()
        },
    };
    assert_eq!(text(&reset), "Window: Project settings · Vertical Sync On");
    let borderless = WindowRequest {
        reset: false,
        change: WindowChange {
            mode: Some(WindowMode::Borderless),
            ..Default::default()
        },
    };
    assert_eq!(text(&borderless), "Window: Borderless");
}
