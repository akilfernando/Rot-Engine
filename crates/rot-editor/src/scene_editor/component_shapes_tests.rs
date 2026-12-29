//! Blend shape weights in the Inspector and through `scene_components_edit`:
//! a drag is one Undo step that the Scene view shows while it lasts, and a
//! replace that leaves the weights out keeps them.
use super::Rig;
use crate::scene_editor::component_shapes;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentSession, Geometry};
use rot_scene::ShapeWeights;
use serde_json::{json, Value};

/// A triangle whose shapes lift one corner each.
pub(super) fn face(names: &[&str]) -> rot_assets::Mesh {
    let mut mesh = rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    mesh.shapes = names
        .iter()
        .enumerate()
        .map(|(index, name)| rot_assets::MeshShape {
            name: (*name).into(),
            vertices: vec![index as u32 % 3],
            positions: vec![[0.0, 0.0, 0.5]],
            normals: vec![[0.0; 3]],
        })
        .collect();
    mesh
}

fn rig(names: &[&str], weights: &[(&str, f32)]) -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "face-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "face".into(),
                },
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: weights.iter().copied().collect(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
    });
    rig.editor.meshes = [("face".to_owned(), face(names).into())].into();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn weights(rig: &Rig) -> ShapeWeights {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::MeshRenderer { shapes, .. } => shapes.clone(),
        other => panic!("{other:?}"),
    }
}

fn slider(rig: &Rig, name: &str) -> egui::Rect {
    let id = rig
        .ctx
        .data(|data| data.get_temp::<egui::Id>(component_shapes::slider_id(name)))
        .unwrap_or_else(|| panic!("no slider for {name}"));
    rig.ctx.read_response(id).expect("the slider is drawn").rect
}

fn button(position: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        _ => {}
    }
}

fn drawn(rig: &mut Rig) -> Vec<String> {
    let mut out = Vec::new();
    for clipped in rig.frame(vec![]) {
        texts(&clipped.shape, &mut out);
    }
    out
}

#[test]
fn dragging_a_shape_shows_it_at_once_and_is_one_undo_step() {
    let mut rig = rig(&["Smile", "Blink"], &[]);
    let before = rig.editor.session.scene().clone();
    let rect = slider(&rig, "Blink");
    let at = |fraction: f32| rect.lerp_inside(egui::vec2(fraction, 0.5));

    // Escape during a drag puts the weight back.
    rig.frame(vec![
        egui::Event::PointerMoved(at(0.1)),
        button(at(0.1), true),
    ]);
    rig.frame(vec![egui::Event::PointerMoved(at(0.7))]);
    rig.frame(vec![]);
    assert!(component_shapes::held(&rig.ctx).is_some());
    rig.key(egui::Key::Escape);
    rig.frame(vec![button(at(0.7), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before, "Escape cancels");

    rig.frame(vec![
        egui::Event::PointerMoved(at(0.1)),
        button(at(0.1), true),
    ]);
    for fraction in [0.3, 0.5, 0.8] {
        rig.frame(vec![egui::Event::PointerMoved(at(fraction))]);
    }
    let (component, name, held) = component_shapes::held(&rig.ctx).expect("a held weight");
    assert_eq!((component.as_str(), name.as_str()), ("face-mesh", "Blink"));
    assert!((0.7..=0.9).contains(&held), "{held}");
    assert_eq!(rig.editor.session.revision(), 0, "nothing during the drag");
    rig.frame(vec![button(at(0.8), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::BlendShapes.plain())
    );
    let set = weights(&rig);
    assert_eq!((set.len(), set.get("Blink")), (1, held));
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert!(component_shapes::held(&rig.ctx).is_none());

    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(
        !saved.contains("\"shapes\""),
        "resting shapes are not written"
    );
}

#[test]
fn a_weight_the_mesh_no_longer_names_is_listed_until_it_is_removed() {
    let mut rig = rig(&["Smile"], &[("Smile", 0.5), ("Grin", 1.0)]);
    let labels = drawn(&mut rig);
    let has = |text: &str| labels.iter().any(|label| label == text);
    assert!(
        has("Grin") && has(Text::BlendShapeGone.plain()),
        "{labels:?}"
    );
    let shapes = rig.frame(vec![]);
    let remove = shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == Text::BlendShapeRemove.plain() => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("the remove button");
    rig.frame(vec![
        egui::Event::PointerMoved(remove),
        button(remove, true),
    ]);
    rig.frame(vec![button(remove, false)]);
    rig.frame(vec![]);
    assert_eq!(weights(&rig), [("Smile", 0.5)].into_iter().collect());
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

#[test]
fn a_mesh_without_shapes_shows_no_section_and_more_than_eight_say_so() {
    let mut none = rig(&[], &[]);
    let heading = Text::BlendShapes.plain();
    assert!(!drawn(&mut none).iter().any(|text| text == heading));
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let mut many = rig(&names, &names.map(|name| (name, 0.5)));
    let labels = drawn(&mut many);
    assert!(labels.iter().any(|text| text == heading));
    assert!(labels
        .iter()
        .any(|text| text == Text::BlendShapesLimit.plain()));
}

#[test]
fn mcp_sets_weights_and_a_replace_without_them_keeps_them() {
    let mut rig = rig(&["Smile"], &[("Smile", 0.5)]);
    let mut edit = |extra: Value| {
        let object = rig.editor.session.scene().objects[0].id.clone();
        let revision = rig.editor.session.revision().to_string();
        let mut component = json!({
            "id":"face-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"imported","asset":"face"},"tint":[1,1,1,1]
        });
        component
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let answer = rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":object,"component":component}]
            }),
        );
        (answer, weights(&rig))
    };
    let (answer, kept) = edit(json!({"tint":[0.5,0.5,0.5,1]}));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(kept.get("Smile"), 0.5, "an omitted field keeps the weights");
    let (answer, set) = edit(json!({"shapes":{"Smile":0.25}}));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(set.get("Smile"), 0.25);
    let (answer, same) = edit(json!({"shapes":{"Smile":1.25}}));
    assert_eq!(answer["ok"], false, "{answer}");
    assert_eq!(same, set);
    let (answer, cleared) = edit(json!({"shapes":{}}));
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(cleared.is_empty());
}

#[test]
fn the_model_preview_tries_a_shape_and_saves_nothing() {
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/blend-shapes/Assets");
    let project = tempfile::tempdir().unwrap();
    let assets = project.path().join("Assets");
    std::fs::create_dir(&assets).unwrap();
    for name in ["Face.glb", "Face.glb.rotmeta"] {
        std::fs::copy(sample.join(name), assets.join(name)).unwrap();
    }
    let (store, warnings) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut rig = Rig::new(|_| {});
    rig.editor.meshes = store.mesh_snapshots();
    rig.editor.textures = store.texture_snapshots();
    rig.editor.assets = Some(store);
    rig.editor.asset_browser.selected = Some("blend-shapes-face".into());
    rig.frame(vec![]);
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();
    let shown = |rig: &Rig, name: &str| rig.editor.previewed_shapes().unwrap().get(name);
    assert_eq!(shown(&rig, "Smile"), 0.0);

    // The preview follows the drag and keeps the weight after it.
    let rect = slider(&rig, "Smile");
    let at = |fraction: f32| rect.lerp_inside(egui::vec2(fraction, 0.5));
    rig.frame(vec![
        egui::Event::PointerMoved(at(0.1)),
        button(at(0.1), true),
    ]);
    rig.frame(vec![egui::Event::PointerMoved(at(0.6))]);
    rig.frame(vec![]);
    let held = shown(&rig, "Smile");
    assert!((0.5..=0.7).contains(&held), "{held}");
    rig.frame(vec![button(at(0.6), false)]);
    rig.frame(vec![]);
    assert_eq!(shown(&rig, "Smile"), held);
    assert!(rig
        .editor
        .live_views
        .contains(&rot_render::ViewKey::ModelPreview));
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(rig.editor.session.history_position(), (0, 0));

    // Placed, the face starts at the weights the model starts with.
    let root = rig
        .editor
        .place_model("blend-shapes-face", None, None)
        .unwrap();
    let placed = &rig.editor.session.scene().objects;
    let shapes: Vec<_> = placed
        .iter()
        .filter(|object| object.parent.as_deref() == Some(root.as_str()))
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::MeshRenderer { shapes, .. } => Some(shapes),
            _ => None,
        })
        .collect();
    assert_eq!(shapes, [&ShapeWeights::default()]);

    // The stopped clip preview shows the clip's weights: the blink at 0.5 s.
    let mesh = placed
        .iter()
        .filter(|object| object.parent.as_deref() == Some(root.as_str()))
        .flat_map(|object| &object.components)
        .find(|component| matches!(component.kind, Component::MeshRenderer { .. }))
        .unwrap()
        .id
        .clone();
    let animator = format!("{root}-animator");
    for (seconds, blink) in [(0.5, 1.0), (1.5, 0.0)] {
        rig.editor
            .seek_animation_preview(&root, &animator, seconds)
            .unwrap();
        let preview = rig.editor.current_animation_preview().unwrap();
        let shown = |name: &str| preview.projection.shape(&mesh, name);
        assert_eq!(shown("Blink"), blink);
        assert_eq!(shown("Smile"), 1.0 - blink);
    }
}
