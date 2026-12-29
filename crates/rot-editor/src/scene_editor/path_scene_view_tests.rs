//! A Path in the Scene view, with a synthetic orthographic view: 100 points
//! to a unit, world origin at (400, 400), looking down -Z. Every enabled
//! Path's line is drawn, selected or not, and moving a point with the Move
//! tool changes the line.
use super::super::ComponentWorkspace;
use super::DRAWN_PATH;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use glam::{Mat4, Vec3};
use rot_render::ViewportInteraction;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;

const RECT: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(800., 800.),
};

/// A rail at the origin with points at x -2, 0 and 2, the middle one at
/// the origin, and nothing selected.
fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    for object in &mut scene.objects {
        object.transform.translation = [9.0, 9.0, -5.0];
    }
    let node = |value: serde_json::Value| serde_json::from_value(value).unwrap();
    scene.objects.push(node(json!({
        "id":"rail","name":"Rail","enabled":true,"parent":null,
        "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
        "components":[{"id":"rail-path","enabled":true,"type":"path"}]
    })));
    for (id, x, y) in [("a", -2.0, -1.0), ("b", 0.0, 0.0), ("c", 2.0, -1.0)] {
        scene.objects.push(node(json!({
            "id":id,"name":id,"enabled":true,"parent":"rail",
            "transform":{"translation":[x,y,0],"rotation":[0,0,0],"scale":[1,1,1]},
            "components":[]
        })));
    }
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

/// One Scene view frame: the pointer tools, then the markers and paths.
/// Returns the drawn segment count and measured line of the rail.
fn frame(
    ctx: &egui::Context,
    editor: &mut ComponentWorkspace,
    events: Vec<egui::Event>,
) -> (usize, Vec<[f64; 3]>) {
    let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y).to_cols_array_2d();
    let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.).to_cols_array_2d();
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(RECT),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            let response = ui.interact(
                RECT,
                egui::Id::unique("path-surface"),
                egui::Sense::CLICK | egui::Sense::DRAG,
            );
            let interaction = ViewportInteraction {
                receipt: Default::default(),
                rect: RECT,
                player_content: None,
                response,
                picked: None,
                box_selection: None,
                fit_attempted: false,
                fit_error: None,
                view,
                projection,
                gizmo_projection: projection,
            };
            editor.scene_pointer_tools(ui, &interaction, false, false, true, None);
            editor.draw_component_markers(ui, &interaction, true);
        },
    )
    .drop_without_applying_deltas();
    let owner = index(editor, "rail");
    ctx.data(|data| {
        data.get_temp::<(usize, Vec<[f64; 3]>)>(egui::Id::unique(DRAWN_PATH).with(owner))
    })
    .unwrap_or_default()
}

fn index(editor: &ComponentWorkspace, id: &str) -> usize {
    let objects = &editor.session.scene().objects;
    objects.iter().position(|object| object.id == id).unwrap()
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn every_enabled_path_is_drawn_and_moving_a_point_changes_its_line() {
    let (_folder, mut editor) = project();
    let ctx = egui::Context::default();
    // Not selected, still drawn: smooth, two stretches of 16 pieces.
    let (drawn, before) = frame(&ctx, &mut editor, vec![]);
    assert_eq!(drawn, 32);
    assert_eq!(before.first(), Some(&[-2.0, -1.0, 0.0]));
    assert_eq!(before.last(), Some(&[2.0, -1.0, 0.0]));
    assert!(before.contains(&[0.0, 0.0, 0.0]));

    // Drag the middle point's X arrow 0.3 units right with the Move tool.
    editor.select(Some("b".into()));
    editor.transform_tool.enabled = true;
    let grip = egui::pos2(450., 400.);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(grip)]);
    frame(&ctx, &mut editor, vec![button(grip, true)]);
    assert!(
        editor.transform_tool.active(),
        "the Move tool took the press"
    );
    let to = egui::pos2(480., 400.);
    for step in 1..=4 {
        let at = grip + (to - grip) * (step as f32 / 4.0);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
    }
    frame(&ctx, &mut editor, vec![button(to, false)]);
    let (_, after) = frame(&ctx, &mut editor, vec![]);
    let moved = editor.session.scene().objects[index(&editor, "b")]
        .transform
        .translation;
    assert!((moved[0] - 0.3).abs() < 1e-3, "{moved:?}");
    // The line runs through the point where it now is.
    let through = after
        .iter()
        .any(|point| (point[0] - f64::from(moved[0])).abs() < 1e-6 && point[1].abs() < 1e-6);
    assert!(through, "{after:?}");
    assert_ne!(after, before);
    assert_eq!(after.first(), before.first());

    // A disabled path is not drawn.
    editor.command(Action::Undo);
    let owner = index(&editor, "rail");
    let revision = editor.session.revision().to_string();
    let reply = editor.ai_command(
        "session",
        "scene_components_edit",
        &json!({
            "expected_session_token":"session","expected_revision":revision,
            "edits":[{"operation":"replace","object_id":"rail",
                "component":{"id":"rail-path","enabled":false,"type":"path"}}]
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    ctx.data_mut(|data| {
        data.remove_temp::<(usize, Vec<[f64; 3]>)>(egui::Id::unique(DRAWN_PATH).with(owner))
    });
    assert_eq!(frame(&ctx, &mut editor, vec![]).0, 0);
}
