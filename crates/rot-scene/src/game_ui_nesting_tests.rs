//! A UI Canvas under a plain parent: it validates and draws like a
//! top-level one, and a canvas inside another canvas's tree is refused.
use super::*;
use crate::component_scene::{ComponentInstance, ComponentScene, ObjectNode};
use crate::Transform;
use sha2::{Digest, Sha256};

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn node(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        components,
    }
}

fn canvas(id: &str, parent: Option<&str>, sort_order: i32) -> ObjectNode {
    node(
        id,
        parent,
        vec![part(
            &format!("{id}-canvas"),
            Component::UiCanvas(UiCanvas {
                sort_order,
                ..UiCanvas::default()
            }),
        )],
    )
}

fn label(id: &str, parent: &str) -> ObjectNode {
    node(
        id,
        Some(parent),
        vec![
            part(&format!("{id}-rect"), Component::UiRect(UiRect::default())),
            part(&format!("{id}-text"), Component::UiText(UiText::default())),
        ],
    )
}

fn empty() -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
    ComponentScene::from_legacy(&session).unwrap()
}

/// A moved and scaled room holding a canvas with one label, beside a
/// top-level canvas drawn after it.
fn room() -> ComponentScene {
    let mut scene = empty();
    let mut room = node("room", None, Vec::new());
    room.transform = Transform {
        translation: [40.0, -3.0, 7.0],
        rotation: [0.0, 1.0, 0.0],
        scale: [3.0, 3.0, 3.0],
    };
    scene.objects.push(room);
    scene.objects.push(node("shelf", Some("room"), Vec::new()));
    scene.objects.push(canvas("prompt", Some("shelf"), 0));
    scene.objects.push(label("prompt-label", "prompt"));
    scene.objects.push(canvas("hud", None, 1));
    scene.objects.push(label("hud-label", "hud"));
    scene
}

fn layers(scene: &ComponentScene) -> Vec<(String, usize, usize)> {
    let hierarchy = scene.validate().unwrap();
    UiDrawPlan::new(scene, &hierarchy).map_or_else(Vec::new, |plan| {
        plan.layers
            .iter()
            .map(|layer| (layer.canvas.clone(), layer.order, layer.rows.len()))
            .collect()
    })
}

#[test]
fn a_canvas_under_a_plain_parent_draws_by_sort_order_whatever_its_parents_pose() {
    let scene = room();
    assert_eq!(
        layers(&scene),
        [("prompt".to_owned(), 2, 1), ("hud".to_owned(), 4, 1)]
    );
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
    let rect = plan.layers[0].rows[0].rect.as_ref().unwrap();
    assert_eq!(
        rect,
        &UiRect::default(),
        "the room's transform does not reach the rows"
    );

    // Equal sort orders fall back to the object index, as before.
    let mut tied = room();
    if let Component::UiCanvas(value) = &mut tied.objects[4].components[0].kind {
        value.sort_order = 0;
    }
    tied.objects.swap(2, 4);
    tied.objects.swap(3, 5);
    assert_eq!(
        layers(&tied)
            .into_iter()
            .map(|layer| layer.0)
            .collect::<Vec<_>>(),
        ["hud", "prompt"]
    );
}

#[test]
fn disabling_any_parent_of_a_canvas_removes_its_layer() {
    for parent in [0, 1] {
        let mut scene = room();
        scene.objects[parent].enabled = false;
        assert_eq!(
            layers(&scene),
            [("hud".to_owned(), 4, 1)],
            "{}",
            scene.objects[parent].id
        );
    }
    let mut scene = room();
    scene.objects[2].components[0].enabled = false;
    assert_eq!(layers(&scene), [("hud".to_owned(), 4, 1)]);
}

#[test]
fn a_canvas_inside_another_canvas_s_tree_is_refused() {
    for parent in ["hud", "hud-label"] {
        let mut scene = room();
        scene.objects.push(canvas("inner", Some(parent), 0));
        let error = scene.validate().unwrap_err().to_string();
        assert!(
            error.contains("Invalid UI fields on inner-canvas. Canvas needs a root object"),
            "{parent}: {error}"
        );
    }
    // A canvas under a plain child of a plain object inside the room is fine.
    let mut scene = room();
    scene
        .objects
        .push(node("deeper", Some("shelf"), Vec::new()));
    scene.objects.push(canvas("other", Some("deeper"), 0));
    scene.validate().unwrap();
}

/// The draw plans of the committed UI samples, all of whose canvases are
/// top-level objects, are the same as on the commit before canvases could
/// sit under a parent: the digest was taken with the root scan of
/// c51a3a7d (parentless, enabled objects) and pinned.
#[test]
fn top_level_canvases_build_the_same_plan_as_before() {
    let samples: &[&[u8]] = &[
        include_bytes!("../../../examples/content/button-counter/counter.scene.json"),
        include_bytes!("../../../examples/content/canvas-design/arrange-hud.scene.json"),
        include_bytes!("../../../examples/content/localization/menu.scene.json"),
        include_bytes!("../../../examples/content/ui-input/name-entry.scene.json"),
        include_bytes!("../../../examples/content/ui-layout/menu.scene.json"),
        include_bytes!("../../../examples/content/ui-scroll/save-list.scene.json"),
        include_bytes!("../../../examples/content/ui-slider/slider.scene.json"),
        include_bytes!("../../../examples/content/ui-toggle/options.scene.json"),
    ];
    // Safe Area, Mirror for Right-to-Left and Input Field modes came later.
    // Omit their defaults from the debug output before comparing plans.
    let text = |plan: &Option<std::sync::Arc<UiDrawPlan>>| {
        let text = format!("{plan:?}");
        for on in ["safe_area: true", "mirror: true", "mirrored: true"] {
            assert!(!text.contains(on), "{on}");
        }
        text.replace("safe_area: false, ", "")
            .replace("mirror: false, ", "")
            .replace(", mirrored: false", "")
            .replace(", line_type: SingleLine, content_type: Standard", "")
    };
    let mut digest = Sha256::new();
    let mut layer_count = 0;
    for source in samples {
        let mut scene = ComponentScene::read_json(*source).unwrap();
        // A disabled canvas and one with a disabled component, as well.
        let canvases: Vec<_> = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| {
                object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::UiCanvas(_)))
            })
            .map(|(index, _)| index)
            .collect();
        assert!(canvases
            .iter()
            .all(|&index| scene.objects[index].parent.is_none()));
        let hierarchy = scene.validate().unwrap();
        let plan = UiDrawPlan::new(&scene, &hierarchy);
        layer_count += plan.as_ref().map_or(0, |plan| plan.layers.len());
        digest.update(text(&plan));
        if let Some(&first) = canvases.first() {
            scene.objects[first].enabled = false;
            let hierarchy = scene.validate().unwrap();
            let plan = UiDrawPlan::new(&scene, &hierarchy);
            digest.update(text(&plan));
        }
    }
    assert_eq!(layer_count, 7);
    assert_eq!(
        format!("{:x}", digest.finalize()),
        "d4c54d10e8777fc983c86122b4cd6c461a4aa52ddc8a517e836caa2a64eb16a0"
    );
}
