//! Clip Children: saved only when on, and in the draw plan the nearest
//! clipping row of each row, as a scrolling group already was.
use super::*;
use crate::component_scene::{ComponentInstance, ObjectNode};

fn node(id: &str, parent: Option<&str>, components: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Default::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: components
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

fn rect(clip_children: bool) -> Component {
    Component::UiRect(UiRect {
        clip_children,
        ..UiRect::default()
    })
}

#[test]
fn clip_children_is_saved_only_when_on_and_reads_back() {
    let plain = serde_json::to_value(UiRect::default()).unwrap();
    assert!(plain.get("clip_children").is_none(), "{plain}");
    assert!(!format!("{:?}", UiRect::default()).contains("clip"));
    let on = UiRect {
        clip_children: true,
        ..UiRect::default()
    };
    let json = serde_json::to_value(&on).unwrap();
    assert_eq!(json["clip_children"], true);
    assert_eq!(serde_json::from_value::<UiRect>(json).unwrap(), on);
}

#[test]
fn each_row_names_the_nearest_scrolling_or_clipping_row_above_it() {
    let scrolling = Component::UiLayout(UiLayout {
        scroll: true,
        ..UiLayout::default()
    });
    let session = crate::Session::new(crate::Scene::empty("clips")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = vec![
        node(
            "canvas",
            None,
            vec![Component::UiCanvas(UiCanvas::default())],
        ),
        // 1: a window that clips, holding a plain panel (2) whose child (3)
        // the window still clips, and a nested clipping panel (4) whose
        // child (5) it clips.
        node("window", Some("canvas"), vec![rect(true)]),
        node("plain", Some("window"), vec![rect(false)]),
        node("deep", Some("plain"), vec![rect(false)]),
        node("inner", Some("window"), vec![rect(true)]),
        node("inner-child", Some("inner"), vec![rect(false)]),
        // 6: a list inside the window, whose card (7) clips its child (8).
        node("list", Some("window"), vec![rect(false), scrolling]),
        node("card", Some("list"), vec![rect(true)]),
        node("card-child", Some("card"), vec![rect(false)]),
        // 9: a top-level row nothing clips.
        node("free", Some("canvas"), vec![rect(false)]),
    ];
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
    let clips: Vec<_> = plan.layers[0].rows.iter().map(|row| row.clip).collect();
    assert_eq!(
        clips,
        [
            None,
            Some(0),
            Some(0),
            Some(0),
            Some(3),
            Some(0),
            Some(5),
            Some(6),
            None
        ]
    );
    // A Clip Children rect is not a scrolling group: no scroll entry, so
    // it takes no wheel and no drag.
    assert!(plan.layers[0].rows[0].scroll.is_none());
    let frame = UiFrame {
        plan: plan.clone(),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    };
    assert!(frame.clip_parents(&plan.layers[0]).is_none());
    // A script turning the window's Clip Children off frees its rows but
    // not those under the list or the inner panel.
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "window-0".to_owned(),
        UiOverride {
            clip_children: Some(false),
            ..Default::default()
        },
    );
    let scripted = UiFrame {
        overrides: Arc::new(overrides),
        ..frame
    };
    let parents = scripted.clip_parents(&plan.layers[0]).unwrap();
    assert_eq!(
        parents,
        [
            None,
            None,
            None,
            None,
            Some(3),
            None,
            Some(5),
            Some(6),
            None
        ]
    );
    assert_eq!(
        UiFrame::clip_parent(&plan.layers[0], Some(&parents), 4),
        Some(3)
    );
    assert_eq!(UiFrame::clip_parent(&plan.layers[0], None, 1), Some(0));
}
