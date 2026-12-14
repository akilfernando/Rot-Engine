//! In-process checks of the graph's Noise group and the Output's Normal
//! input in the material editor.
use super::*;

/// A draft on "lit" of Base Color, a Color "tilt" and Output, whose Normal
/// reads `normal`.
fn normal_draft(editor: &mut ComponentWorkspace, normal: Option<&str>) {
    let graph: rot_scene::MaterialGraph = serde_json::from_value(json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"tilt","position":[0.0,120.0],"kind":{"type":"color","value":[0.7,0.5,0.9]}},
        {"id":"output","position":[260.0,0.0],"kind":{"type":"output","color":"base","normal":normal}}
    ]}))
    .unwrap();
    edit_lit(editor);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(graph));
}

#[test]
fn material_graph_output_normal_is_wired_in_the_inspector_and_base_color_there_is_refused() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    normal_draft(&mut editor, None);
    let (position, _) = editor.session.history_position();
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    // Normal sits between Metallic and Opacity and keeps the material's
    // normal until connected.
    let mut unset: Vec<_> = ui
        .texts
        .iter()
        .filter(|(shown, _)| shown == Text::MaterialGraphMaterialValue.plain())
        .map(|(_, rect)| rect.center())
        .collect();
    assert_eq!(unset.len(), 6, "{:?}", ui.texts);
    unset.sort_by(|a, b| a.y.total_cmp(&b.y));
    let normal = unset[3];
    let label_y = |ui: &Driver, text: &str| {
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == text)
            .map(|(_, rect)| rect.center().y)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert!(label_y(&ui, "Metallic · Float") < label_y(&ui, "Normal · Color"));
    assert!(label_y(&ui, "Normal · Color") < label_y(&ui, "Opacity · Blend or Mask only"));
    ui.frame(&mut editor, vec![egui::Event::PointerMoved(normal)]);
    for pressed in [true, false] {
        ui.frame(
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: normal,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, "Color · tilt");
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    let applied = &editor.session.scene().materials["lit"];
    let output = applied
        .material_graph
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == "output")
        .unwrap();
    assert_eq!(
        output.kind.input(rot_scene::MaterialPort::Normal),
        Some("tilt")
    );
    let source = applied.surface_shader.as_deref().unwrap();
    assert!(source.contains("fn normal(base: vec3<f32>"), "{source}");
    assert!(source.contains("tangent_to_world(base, "), "{source}");
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);

    // Base Color in the Normal chain: Apply names the node and changes
    // nothing.
    normal_draft(&mut editor, Some("base"));
    let (position, _) = editor.session.history_position();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position);
    assert!(
        ui.texts
            .iter()
            .any(|(shown, _)| shown.contains("Normal cannot use a Base Color node")),
        "{:?}",
        ui.texts
    );
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn material_graph_noise_group_adds_gradient_noise_and_voronoi_as_one_undo_step() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph::default()));
    let (position, _) = editor.session.history_position();
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    // Noise has its own group, after Maths and before Texture.
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    for text in [
        Text::MaterialGraphNoise,
        Text::MaterialGraphGradientNoise,
        Text::MaterialGraphVoronoi,
    ] {
        assert!(ui.shows(text.plain()), "{text:?}: {:?}", ui.texts);
    }
    let y = |ui: &Driver, text: Text| {
        ui.texts
            .iter()
            .find(|(shown, _)| shown == text.plain())
            .unwrap_or_else(|| panic!("{text:?}: {:?}", ui.texts))
            .1
            .center()
            .y
    };
    assert!(y(&ui, Text::MaterialGraphMix) < y(&ui, Text::MaterialGraphNoise));
    assert!(y(&ui, Text::MaterialGraphNoise) < y(&ui, Text::MaterialGraphGradientNoise));
    assert!(y(&ui, Text::MaterialGraphGradientNoise) < y(&ui, Text::MaterialGraphVoronoi));
    assert!(y(&ui, Text::MaterialGraphVoronoi) < y(&ui, Text::MaterialGraphTexture));
    ui.click(&mut editor, Text::MaterialGraphGradientNoise.plain());
    // The new node is selected: U and V read the mesh UV until connected,
    // and its Scale is a number.
    for text in ["U · Float", "V · Float", "Mesh UV", "Scale"] {
        assert!(ui.shows(text), "{text} is drawn: {:?}", ui.texts);
    }
    assert_eq!(
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == Text::MaterialGraphMeshUv.plain())
            .count(),
        2,
        "U and V: {:?}",
        ui.texts
    );
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.click(&mut editor, Text::MaterialGraphVoronoi.plain());
    assert!(ui.shows("Scale"), "{:?}", ui.texts);
    assert_eq!(
        editor.session.history_position().0,
        position,
        "the draft changes nothing before Apply"
    );
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    let applied = &editor.session.scene().materials["lit"];
    let graph = applied.material_graph.as_ref().unwrap();
    for kind in [
        MaterialNodeKind::GradientNoise {
            u: None,
            v: None,
            scale: rot_scene::DEFAULT_NOISE_SCALE,
        },
        MaterialNodeKind::Voronoi {
            u: None,
            v: None,
            scale: rot_scene::DEFAULT_NOISE_SCALE,
        },
    ] {
        assert!(
            graph.nodes.iter().any(|node| node.kind == kind),
            "{kind:?} in {graph:?}"
        );
    }
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn noise_and_normal_from_height_graphs_are_set_through_mcp_and_refused_in_vertex_offset() {
    let directory = project();
    let mut editor = editor(directory.path());
    let graph = json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"x","position":[0.0,100.0],"kind":{"type":"world_x"}},
        {"id":"time","position":[0.0,200.0],"kind":{"type":"time"}},
        {"id":"scroll","position":[150.0,100.0],"kind":{"type":"add","a":"x","b":"time"}},
        {"id":"ripple","position":[300.0,100.0],"kind":{"type":"gradient_noise","u":"scroll","scale":4.0}},
        {"id":"cells","position":[300.0,200.0],"kind":{"type":"voronoi","scale":6.0}},
        {"id":"bump","position":[450.0,100.0],"kind":{"type":"normal_from_height","height":"ripple","default_strength":0.5}},
        {"id":"output","position":[600.0,0.0],"kind":{"type":"output","color":"base","roughness":"cells","normal":"bump"}}
    ]});
    let reply = set_graph(&mut editor, &graph);
    assert_eq!(reply["ok"], true, "{reply}");
    let source = editor.session.scene().materials["lit"]
        .surface_shader
        .clone()
        .unwrap();
    for call in [
        "fn normal(",
        "surface_point(world, ",
        "gradient_noise(",
        "cell_noise(",
    ] {
        assert!(source.contains(call), "{call}: {source}");
    }
    rot_render::validate_surface_shader(&source).unwrap();
    let inspect = editor.ai_command(
        "scene",
        "material_inspect",
        &json!({"graph_material_id":"lit"}),
    );
    assert!(
        inspect.to_string().contains("normal_from_height"),
        "{inspect}"
    );
    // Normal From Height in Vertex Offset: the refusal names the node and
    // nothing changes.
    let before = editor.session.scene().materials["lit"].clone();
    let mut moving = graph.clone();
    moving["nodes"][7]["kind"]["vertex_offset"] = json!("bump");
    let reply = set_graph(&mut editor, &moving);
    assert_ne!(reply["ok"], true, "{reply}");
    assert!(
        reply
            .to_string()
            .contains("Vertex Offset cannot use a Normal From Height node"),
        "{reply}"
    );
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn material_graph_normals_group_adds_normal_from_height_wired_to_a_noise() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    let graph: rot_scene::MaterialGraph = serde_json::from_value(json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"ripple","position":[0.0,120.0],"kind":{"type":"gradient_noise","scale":8.0}},
        {"id":"output","position":[260.0,0.0],"kind":{"type":"output","color":"base"}}
    ]}))
    .unwrap();
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(graph));
    let (position, _) = editor.session.history_position();
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    // Normals has its own group, after Noise and before Texture.
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    let y = |ui: &Driver, text: Text| {
        ui.texts
            .iter()
            .find(|(shown, _)| shown == text.plain())
            .unwrap_or_else(|| panic!("{text:?}: {:?}", ui.texts))
            .1
            .center()
            .y
    };
    assert!(y(&ui, Text::MaterialGraphVoronoi) < y(&ui, Text::MaterialGraphNormals));
    assert!(y(&ui, Text::MaterialGraphNormals) < y(&ui, Text::MaterialGraphNormalFromHeight));
    assert!(y(&ui, Text::MaterialGraphNormalFromHeight) < y(&ui, Text::MaterialGraphTexture));
    ui.click(&mut editor, Text::MaterialGraphNormalFromHeight.plain());
    // Height needs a source; Strength reads Default Strength, a number,
    // until connected.
    for text in ["Height · Float", "Strength · Float"] {
        assert!(ui.shows(text), "{text} is drawn: {:?}", ui.texts);
    }
    assert_eq!(
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == Text::MaterialGraphDefaultStrength.plain())
            .count(),
        2,
        "the unconnected Strength and its number: {:?}",
        ui.texts
    );
    ui.click(&mut editor, Text::MaterialGraphNoSource.plain());
    ui.click(&mut editor, "Gradient Noise · ripple");
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    let applied = &editor.session.scene().materials["lit"];
    let graph = applied.material_graph.as_ref().unwrap();
    assert!(
        graph.nodes.iter().any(|node| node.kind
            == MaterialNodeKind::NormalFromHeight {
                height: Some("ripple".into()),
                strength: None,
                default_strength: rot_scene::DEFAULT_NORMAL_STRENGTH,
            }),
        "{graph:?}"
    );
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}
