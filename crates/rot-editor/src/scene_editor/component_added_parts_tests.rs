//! Components scripts add in Play (P5B-268): the Inspector shows them
//! read-only with a tag, and Stop leaves the scene as it was.
use super::super::*;
use super::Play;
use crate::scene_editor::{component_live, toolbar_icons::Icon};

/// Gives the Fence a Light and a Force Volume and takes the Crate's mesh.
const ADDER: &str = r#"return {
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        host.find("fence"):add_component("Light", { intensity = 3.25 })
        host.find("fence"):add_component("ForceVolume", { force = { 6.5, 0, 0 } })
        host.find("crate"):remove_component("MeshRenderer")
    end,
}"#;

fn row(texts: &[(String, egui::Rect)], name: &str, inspector: bool) -> Option<egui::Rect> {
    texts
        .iter()
        .find(|(text, rect)| text == name && (rect.left() > 640.0) == inspector)
        .map(|(_, rect)| *rect)
}

#[test]
fn an_added_component_shows_read_only_in_play_and_goes_at_stop() {
    let mut play = Play::with_script(ADDER);
    let before = play.editor.session.scene().clone();
    let revision = play.editor.session.revision();
    play.step_to(3);
    let (texts, _) = play.frame(vec![]);
    let fence = row(&texts, "Fence", false).expect("the Fence is in the Hierarchy");
    play.click(fence.center());
    assert_eq!(play.selected(), Some("fence"));
    let (texts, nodes) = play.frame(vec![]);
    let tag = Text::HierarchyRuntimeTag.plain();
    let light = format!("{} · {tag}", Text::LabelCreateLight.plain());
    let volume = format!("{} · {tag}", Text::ForceVolume.plain());
    for shown in [light.as_str(), volume.as_str(), "3.25", "6.5"] {
        assert!(row(&texts, shown, true).is_some(), "{shown}: {texts:?}");
    }

    // Its fields take no input: a click on its switch changes nothing.
    let switch = format!(
        "{} {}",
        Text::ComponentEnable.plain(),
        Text::LabelCreateLight.plain()
    );
    assert!(nodes.iter().any(|(label, _)| *label == switch), "{nodes:?}");
    let switch = row(&texts, &switch, true).unwrap();
    play.click(switch.center());
    play.step_to(5);
    let live = |play: &Play, id: &str| {
        let frame = play.editor.live_inspector_frame().unwrap();
        let scene = frame.component_scene.as_deref().unwrap();
        let object = scene.objects.iter().find(|object| object.id == id);
        object.unwrap().components.clone()
    };
    let parts = live(&play, "fence");
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|part| part.enabled));
    assert!(live(&play, "crate").is_empty());
    // The Hierarchy draws each icon by what the object has now.
    let icon = |play: &Play, id: &str| {
        let objects = &play.editor.session.scene().objects;
        let index = objects.iter().position(|object| object.id == id).unwrap();
        let live = play.editor.runtime_rows.changed(index);
        live.map(Icon::for_object)
    };
    assert_eq!(icon(&play, "fence"), Some(Icon::Light));
    assert_eq!(icon(&play, "crate"), Some(Icon::Object));
    assert!(play.editor.error.is_none(), "{:?}", play.editor.error);

    // Stop: only the authored scene is left, as it was.
    play.editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while play.editor.runtime.in_play_mode() {
        assert!(std::time::Instant::now() < deadline, "Play did not stop");
        play.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (texts, _) = play.frame(vec![]);
    assert!(row(&texts, &light, true).is_none(), "{texts:?}");
    assert_eq!(icon(&play, "fence"), None);
    assert_eq!(play.editor.session.scene(), &before);
    assert_eq!(play.editor.session.revision(), revision);
}

/// Apply to Scene writes a changed value and never an added component.
#[test]
fn apply_to_scene_leaves_added_components_out() {
    let authored = super::node("fence", "Fence", None);
    let mut live = authored.clone();
    live.transform.translation = [1.0, 0.0, 0.0];
    live.components.push(
        serde_json::from_value(serde_json::json!({"id": "rot-added-1", "enabled": true,
            "type": "decal"}))
        .unwrap(),
    );
    let merged = component_live::merge_live_into_authored(&authored, &live);
    assert_eq!(merged.transform.translation, [1.0, 0.0, 0.0]);
    assert!(merged.components.is_empty());
}
