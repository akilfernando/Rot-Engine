//! Clip Children and Follow in the Inspector and through MCP: each change
//! is one Undo step and an agent sets and reads the same fields.
use super::super::component_inspector_commit_tests::Rig;
use super::*;
use rot_scene::component_scene::ComponentScene;
use serde_json::json;

fn node(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: format!("{id} name"),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Default::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components,
    }
}

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

/// The Rig's selected object as an element directly under a Canvas, or
/// inside a panel on it, beside a cart to follow.
fn rig(rect: UiRect, inside_a_panel: bool) -> Rig {
    Rig::new(|scene| {
        let canvas = part("hud-canvas", Component::UiCanvas(UiCanvas::default()));
        let panel = part("panel-rect", Component::UiRect(UiRect::default()));
        scene.objects.push(node("cart", None, Vec::new()));
        scene.objects.push(node("hud", None, vec![canvas]));
        scene.objects.push(node("panel", Some("hud"), vec![panel]));
        let object = &mut scene.objects[0];
        object.parent = Some(if inside_a_panel { "panel" } else { "hud" }.into());
        object.components = vec![part("bar-rect", Component::UiRect(rect))];
    })
}

fn stored(scene: &ComponentScene) -> UiRect {
    match &scene.objects[0].components[0].kind {
        Component::UiRect(rect) => rect.clone(),
        other => panic!("{other:?}"),
    }
}

fn following() -> UiRect {
    UiRect {
        follow: Some(UiFollow::new("cart")),
        ..UiRect::default()
    }
}

fn press(rig: &mut Rig, field: Text, key: egui::Key) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("Missing {}", field.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(key);
    rig.frame(vec![]);
}

fn item(rig: &Rig, name: &str) -> Option<egui::Id> {
    let label = format!("{}/{name}", Text::UiFollow.plain());
    crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &label)
}

fn choose(rig: &mut Rig, name: &str) {
    press(rig, Text::UiFollow, egui::Key::Enter);
    let id = item(rig, name).unwrap_or_else(|| panic!("{name} is not listed"));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn clip_children_and_hide_behind_camera_are_one_undo_step_each() {
    let mut clip = rig(UiRect::default(), false);
    let before = clip.editor.session.scene().clone();
    press(&mut clip, Text::UiClipChildren, egui::Key::Space);
    clip.assert_change(before, Text::UiClipChildren.plain(), |scene| {
        assert!(stored(scene).clip_children)
    });
    let mut hide = rig(following(), false);
    let before = hide.editor.session.scene().clone();
    press(&mut hide, Text::UiFollowHide, egui::Key::Space);
    hide.assert_change(before, Text::UiFollowHide.plain(), |scene| {
        assert!(!stored(scene).follow.unwrap().hide_behind_camera)
    });
}

#[test]
fn follow_is_picked_from_the_scenes_objects_and_cleared_in_one_undo_step_each() {
    let mut free = rig(UiRect::default(), false);
    for field in [Text::UiFollowOffset, Text::UiFollowHide] {
        assert!(component_field::test_field(&free.ctx, field).is_none());
    }
    let before = free.editor.session.scene().clone();
    choose(&mut free, "cart name");
    assert!(
        item(&free, "panel name").is_none(),
        "elements are not listed"
    );
    free.assert_change(before, Text::UiFollow.plain(), |scene| {
        assert_eq!(stored(scene).follow, Some(UiFollow::new("cart")))
    });
    let mut bar = rig(following(), false);
    let before = bar.editor.session.scene().clone();
    choose(&mut bar, Text::TwoBoneIkNone.plain());
    bar.assert_change(before, Text::UiFollow.plain(), |scene| {
        assert_eq!(stored(scene).follow, None)
    });
}

#[test]
fn a_typed_follow_offset_is_one_undo_step() {
    let mut rig = rig(following(), false);
    let before = rig.editor.session.scene().clone();
    // The field remembered last is the row's Z.
    rig.type_in(Text::UiFollowOffset, "1.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::UiFollowOffset.plain(), |scene| {
        assert_eq!(stored(scene).follow.unwrap().offset, [0.0, 0.0, 1.5])
    });
}

#[test]
fn an_element_inside_another_offers_no_follow() {
    let shown = |rect, inside| {
        let rig = rig(rect, inside);
        component_field::test_field(&rig.ctx, Text::UiFollow).is_some()
    };
    assert!(shown(UiRect::default(), false));
    assert!(!shown(UiRect::default(), true));
    assert!(shown(following(), true), "one already set can be cleared");
}

#[test]
fn mcp_sets_both_and_reads_them_back_in_one_undo_step() {
    let mut rig = rig(UiRect::default(), false);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let mut request = json!({
        "expected_session_token": "session",
        "expected_revision": rig.editor.session.revision().to_string(),
        "edits": [{
            "operation": "replace",
            "object_id": object,
            "component": {
                "id": "bar-rect", "enabled": true, "type": "ui_rect",
                "clip_children": true,
                "follow": {"object": "cart", "offset": [0, 2, 0]}
            }
        }]
    });
    let answer = rig
        .editor
        .ai_command("session", "scene_components_edit", &request);
    assert_eq!(answer["ok"], true, "{answer}");
    let read = rig.editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({ "object_id": object, "component_id": "bar-rect" }),
    );
    let component = &read["result"]["component"];
    assert_eq!(component["clip_children"], true, "{read}");
    assert_eq!(
        component["follow"],
        json!({"object": "cart", "offset": [0.0, 2.0, 0.0]})
    );
    rig.editor.command(Action::Undo);
    assert_eq!(stored(rig.editor.session.scene()), UiRect::default());
    // An offset out of range is refused with nothing changed.
    let revision = rig.editor.session.revision();
    request["expected_revision"] = json!(revision.to_string());
    request["edits"][0]["component"]["follow"]["offset"] = json!([0, 2.0e6, 0]);
    let refused = rig
        .editor
        .ai_command("session", "scene_components_edit", &request);
    assert!(refused["error"].is_object(), "{refused}");
    assert_eq!(rig.editor.session.revision(), revision);
}
