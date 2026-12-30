use super::*;
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use crate::game_ui::{UiCanvas, UiText};

fn object(id: &str, parent: Option<&str>, parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: parent.map(Into::into),
        enabled: true,
        transform: Default::default(),
        components: parts
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

/// Two canvases, hearts on each with a child; `inside` keeps the safe area.
fn frame() -> UiFrame {
    let canvas = |safe_area| {
        Component::UiCanvas(UiCanvas {
            safe_area,
            ..Default::default()
        })
    };
    let rect = |corner: [f32; 2]| {
        Component::UiRect(UiRect::anchored(corner, corner, [0.0, -40.0], [200.0, 0.0]))
    };
    let session = crate::Session::new(crate::Scene::empty("safe")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = vec![
        object("inside", None, vec![canvas(true)]),
        object(
            "hearts",
            Some("inside"),
            vec![rect([0.0, 1.0]), Component::UiText(UiText::default())],
        ),
        object("count", Some("hearts"), vec![rect([1.0, 1.0])]),
        object("whole", None, vec![canvas(false)]),
        object("title", Some("whole"), vec![rect([0.0, 1.0])]),
    ];
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
    UiFrame {
        plan,
        overrides: Default::default(),
        strings: Default::default(),
        language: "en".into(),
        prompts: Default::default(),
        direction: Default::default(),
    }
}

fn anchors(frame: &UiFrame, owner: usize) -> [f32; 4] {
    let rows = frame.plan.layers.iter().flat_map(|layer| &layer.rows);
    let row = rows.into_iter().find(|row| row.owner_index == owner);
    let rect = row.unwrap().rect.as_ref().unwrap();
    [
        rect.anchor_min[0],
        rect.anchor_min[1],
        rect.anchor_max[0],
        rect.anchor_max[1],
    ]
}

const NOTCH: SafeArea = SafeArea {
    left: 0,
    top: 100,
    right: 200,
    bottom: 50,
};

#[test]
fn only_what_sits_directly_on_a_safe_canvas_moves() {
    let mut frame = frame();
    let authored = frame.plan.clone();
    let mut placer = SafePlacer::default();
    assert!(placer.place(&mut frame, NOTCH.parts([1000, 1000])));
    // 100 of 1000 pixels from the top; its offsets and size are its own.
    assert_eq!(anchors(&frame, 1), [0.0, 0.9, 0.0, 0.9]);
    // A child counts from its parent, which moved.
    assert_eq!(anchors(&frame, 2), [1.0; 4]);
    assert_eq!(anchors(&frame, 4), [0.0, 1.0, 0.0, 1.0]);
    assert!(frame.in_safe_area(1));
    assert!(!frame.in_safe_area(2) && !frame.in_safe_area(4));

    // The same plan and area give the same placed plan, not a new one.
    let placed = frame.plan.clone();
    frame.plan = authored.clone();
    assert!(placer.place(&mut frame, NOTCH.parts([1000, 1000])));
    assert!(Arc::ptr_eq(&frame.plan, &placed));
}

#[test]
fn without_edges_to_keep_clear_the_plan_is_untouched() {
    let mut frame = frame();
    let authored = frame.plan.clone();
    let mut placer = SafePlacer::default();
    assert!(!placer.place(&mut frame, SafeArea::default().parts([1000, 1000])));
    assert!(Arc::ptr_eq(&frame.plan, &authored));
    // Edges that meet leave no room and are not used.
    let shut = SafeArea {
        left: 600,
        right: 400,
        ..Default::default()
    };
    assert!(shut.parts([1000, 1000]).is_whole());
}

#[test]
fn anchors_stretch_between_the_safe_edges() {
    let area = NOTCH.parts([1000, 1000]);
    let full = UiRect::anchored([0.0, 0.0], [1.0, 1.0], [10.0, 10.0], [-10.0, -10.0]);
    let placed = area.place(&full);
    assert_eq!(placed.anchor_min, [0.0, 0.05]);
    assert!((placed.anchor_max[0] - 0.8).abs() < 1e-6);
    assert!((placed.anchor_max[1] - 0.9).abs() < 1e-6);
    assert_eq!(placed.offset_min, full.offset_min);
    assert_eq!(placed.offset_max, full.offset_max);
}

#[test]
fn the_switch_is_only_written_when_it_is_on() {
    let off = serde_json::to_string(&UiCanvas::default()).unwrap();
    assert!(!off.contains("safe_area"), "{off}");
    let on = UiCanvas {
        safe_area: true,
        ..Default::default()
    };
    let text = serde_json::to_string(&on).unwrap();
    assert!(text.contains("\"safe_area\":true"), "{text}");
    assert_eq!(serde_json::from_str::<UiCanvas>(&text).unwrap(), on);
}
