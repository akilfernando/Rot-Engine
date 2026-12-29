//! Area Lights in the editor, with a synthetic orthographic Scene view: 100
//! points to a unit, world origin at (400, 400), looking down -Z.
use super::*;
use crate::workspace::{Action, SceneIcon, SceneIcons, Workspace};
use glam::{Mat4, Vec3};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;

const RECT: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::pos2(800., 800.),
};

/// A window 2 wide and 1 high at the origin, selected.
fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    for object in &mut scene.objects {
        object.transform.translation = [9.0, 9.0, -5.0];
    }
    scene.objects.push(
        serde_json::from_value(json!({
            "id":"window","name":"Window","enabled":true,"parent":null,
            // Its scale leaves the light's size alone.
            "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[3,3,3]},
            "components":[{"id":"glow","enabled":true,"type":"light","color":[1,1,1],
                "intensity":4,"kind":{"type":"area","range":8,
                    "shape":{"type":"rectangle","width":2,"height":1}}}]
        }))
        .unwrap(),
    );
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.select(Some("window".into()));
    (folder, editor)
}

fn shape(editor: &ComponentWorkspace, id: &str) -> AreaShape {
    let objects = &editor.session.scene().objects;
    let object = objects.iter().find(|object| object.id == id).unwrap();
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Light {
                kind: LightKind::Area { shape, .. },
                ..
            } => Some(*shape),
            _ => None,
        })
        .unwrap()
}

/// One Scene view frame. Returns whether a tool owned the pointer.
fn frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> bool {
    let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y).to_cols_array_2d();
    let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.).to_cols_array_2d();
    let mut owned = false;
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
                egui::Id::unique("area-surface"),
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
            owned = editor
                .scene_pointer_tools(ui, &interaction, false, false, true, None)
                .0;
        },
    )
    .drop_without_applying_deltas();
    owned
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn drag(ctx: &egui::Context, editor: &mut ComponentWorkspace, from: egui::Pos2, to: egui::Pos2) {
    frame(ctx, editor, vec![]);
    frame(ctx, editor, vec![egui::Event::PointerMoved(from)]);
    frame(ctx, editor, vec![button(from, true)]);
    assert!(editor.area_light_tool.active(), "the grip took the press");
    for step in 1..=4 {
        let at = from + (to - from) * (step as f32 / 4.0);
        frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    }
}

#[test]
fn dragging_a_side_sizes_the_light_about_its_middle_in_one_undo_step() {
    let (_folder, mut editor) = project();
    let ctx = egui::Context::default();
    let before = editor.session.history_position().0;
    // The right side sits at x 1, whatever the object's scale.
    let to = egui::pos2(550., 400.);
    drag(&ctx, &mut editor, egui::pos2(500., 400.), to);
    let widened = AreaShape::Rectangle {
        width: 3.0,
        height: 1.0,
    };
    assert_eq!(editor.area_light_tool.dragged("glow"), Some(&widened));
    assert!(frame(&ctx, &mut editor, vec![button(to, false)]));
    assert_eq!(shape(&editor, "window"), widened);
    assert_eq!(editor.session.history_position().0, before + 1);
    editor.command(Action::Undo);
    let original = AreaShape::Rectangle {
        width: 2.0,
        height: 1.0,
    };
    assert_eq!(shape(&editor, "window"), original);

    // The top grip changes the height only, and Escape puts it back.
    drag(
        &ctx,
        &mut editor,
        egui::pos2(400., 350.),
        egui::pos2(400., 300.),
    );
    assert_eq!(
        editor.area_light_tool.dragged("glow"),
        Some(&AreaShape::Rectangle {
            width: 2.0,
            height: 2.0
        })
    );
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut editor, vec![escape]);
    assert!(!editor.area_light_tool.active());
    assert_eq!(shape(&editor, "window"), original);
}

#[test]
fn a_dragged_size_stays_within_its_limits() {
    let wide = AreaShape::Rectangle {
        width: 1.0,
        height: 1.0,
    };
    let AreaShape::Rectangle { width, height } = resized(&wide, true, -5.0) else {
        unreachable!()
    };
    assert_eq!((width, height), (AREA_SIZE.0, 1.0));
    let disc = AreaShape::Disc { radius: 2.0 };
    assert_eq!(
        resized(&disc, false, 1e9),
        AreaShape::Disc {
            radius: AREA_RADIUS.1
        }
    );
    assert_eq!(resized(&disc, true, 0.5), AreaShape::Disc { radius: 2.5 });
}

#[test]
fn an_area_light_is_created_in_one_undo_step_with_its_own_icon() {
    let (_folder, mut editor) = project();
    let count = editor.session.scene().objects.len();
    editor.command(Action::CreateAreaLight);
    let objects = &editor.session.scene().objects;
    assert_eq!(objects.len(), count + 1);
    let made = objects.last().unwrap();
    assert_eq!(made.name, Text::LabelCreateAreaLight.plain());
    let id = made.id.clone();
    assert_eq!(
        shape(&editor, &id),
        AreaShape::Rectangle {
            width: 1.0,
            height: 1.0
        }
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().objects.len(), count);
    // Its icon has its own tick, and hiding it hides no other light's.
    let mut icons = SceneIcons::ALL;
    icons.set(SceneIcon::AreaLight, false);
    assert!(SceneIcon::ALL
        .into_iter()
        .all(|icon| icons.shows(icon) == (icon != SceneIcon::AreaLight)));
}
