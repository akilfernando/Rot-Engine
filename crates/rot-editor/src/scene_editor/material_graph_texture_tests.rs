//! In-process checks of the graph's Sample Texture node, its Output inputs,
//! its maths nodes and the shader texture pickers a sampling graph shows in
//! the material editor.
use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::ComponentSession;
use rot_scene::{MaterialNodeKind, MaterialTextureChannel, MaterialTextureSlot, ShaderTexture};
use serde_json::json;
use std::path::Path;

/// One editor with the Unlit comparison scene and a colour texture "arrow".
fn editor(directory: &Path) -> ComponentWorkspace {
    let initial = ComponentScene::read_json(
        &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
    )
    .unwrap();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 255, 255, 255, 0, 0, 0, 255])
        .unwrap();
    std::fs::write(directory.join("arrow.png"), png).unwrap();
    let mut assets = rot_assets::AssetStore::open(directory).unwrap();
    assets
        .import_texture("arrow", "arrow.png", rot_assets::TextureRole::BaseColor)
        .unwrap();
    let mut editor = ComponentWorkspace::new(
        directory.join("graph.scene.json"),
        ComponentSession::new(initial).unwrap(),
    );
    editor.textures = assets.texture_snapshots();
    editor.assets = Some(assets);
    editor
}

fn project() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix("material-graph-texture-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// Open the material editor on "lit" through its renderer.
fn edit_lit(editor: &mut ComponentWorkspace) {
    let (owner, mesh) = editor
        .session
        .scene()
        .objects
        .iter()
        .find_map(|object| {
            object
                .components
                .iter()
                .find(|component| {
                    matches!(&component.kind,
                        Component::MeshRenderer { material: Some(id), .. } if id == "lit")
                })
                .map(|component| (object.id.clone(), component.id.clone()))
        })
        .unwrap();
    editor.select(Some(owner));
    editor.begin_material(Request {
        component: mesh,
        intent: Intent::Edit("lit".into()),
    });
}

/// Draws the material editor frame by frame and clicks drawn text.
struct Driver {
    ctx: egui::Context,
    texts: Vec<(String, egui::Rect)>,
    size: egui::Vec2,
    /// Whether the last frame asked for another at once.
    repaint: bool,
}

impl Driver {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            texts: Vec::new(),
            size: egui::vec2(1400., 2000.),
            repaint: false,
        }
    }

    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |ui| editor.show_material_draft(ui.ctx()),
        );
        output.textures_delta.clear();
        self.repaint = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|viewport| viewport.repaint_delay.is_zero());
        fn collect(shape: &egui::Shape, clip: egui::Rect, texts: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, clip, texts);
                    }
                }
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    if clip.contains(rect.center()) {
                        texts.push((text.galley.job.text.clone(), rect));
                    }
                }
                _ => {}
            }
        }
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut self.texts);
        }
    }

    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown == text)
    }

    /// Scroll the material form under `over` until `text` is drawn.
    fn scroll_to(&mut self, editor: &mut ComponentWorkspace, over: &str, text: &str) {
        let at = self
            .texts
            .iter()
            .find(|(shown, _)| shown == over)
            .unwrap_or_else(|| panic!("{over:?} is not drawn in {:?}", self.texts))
            .1
            .center();
        for _ in 0..60 {
            if self.shows(text) {
                return;
            }
            self.frame(
                editor,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -120.0),
                        modifiers: egui::Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                    },
                ],
            );
        }
        panic!("{text:?} never scrolled into view: {:?}", self.texts);
    }

    /// Click the topmost drawn `text`.
    fn click(&mut self, editor: &mut ComponentWorkspace, text: &str) {
        // The node preview comes from a thread and moves what is under it, so
        // it must not land between finding the text and the click.
        let settled = |editor: &ComponentWorkspace| {
            let draft = editor.material_draft.as_ref();
            let graph = draft.and_then(|draft| draft.graph.as_ref());
            graph.is_none_or(|graph| graph.node_preview().settled())
        };
        let started = std::time::Instant::now();
        while !settled(editor) {
            assert!(started.elapsed().as_secs() < 30, "the preview never came");
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.frame(editor, Vec::new());
        }
        let at = self
            .texts
            .iter()
            .rev()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text:?} is not drawn in {:?}", self.texts))
            .1
            .center();
        self.frame(editor, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(
                editor,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        self.frame(editor, Vec::new());
    }
}

#[test]
fn material_graph_sample_texture_node_is_added_set_and_applied_as_one_undo_step() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    assert!(before.material_graph.is_none());
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph::default()));
    let (position, _) = editor.session.history_position();
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    assert!(
        ui.shows(Text::MaterialGraphUvV.plain()),
        "Add Node lists UV V"
    );
    ui.click(&mut editor, Text::MaterialGraphSampleTexture.plain());
    // The new node is selected and its settings are shown.
    for text in [
        "Slot",
        "Channel",
        "U · Float",
        "V · Float",
        "Mesh UV",
        "Texture A",
        "RGB",
    ] {
        assert!(ui.shows(text), "{text} is drawn: {:?}", ui.texts);
    }
    ui.click(&mut editor, "Texture A");
    ui.click(&mut editor, "Texture B");
    ui.click(&mut editor, "RGB");
    ui.click(&mut editor, "A");
    assert_eq!(
        editor.session.history_position().0,
        position,
        "the draft changes nothing before Apply"
    );
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::MaterialGraphTitle.plain())
    );
    let applied = &editor.session.scene().materials["lit"];
    let graph = applied.material_graph.as_ref().unwrap();
    assert!(graph.nodes.iter().any(|node| node.kind
        == MaterialNodeKind::SampleTexture {
            slot: MaterialTextureSlot::B,
            channel: MaterialTextureChannel::A,
            u: None,
            v: None,
        }));
    // Not connected to the Output, so it samples nothing yet.
    assert_eq!(graph.texture_uses(), [false; 2]);
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn material_graph_mode_shows_the_sampled_slot_and_picking_a_texture_is_one_undo_step() {
    let directory = project();
    let mut editor = editor(directory.path());
    let graph = json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"arrow","position":[0.0,100.0],"kind":{"type":"sample_texture","slot":"a","channel":"color"}},
        {"id":"mask","position":[0.0,200.0],"kind":{"type":"sample_texture","slot":"a","channel":"a"}},
        {"id":"mix","position":[200.0,0.0],"kind":{"type":"mix","a":"base","b":"arrow","weight":"mask"}},
        {"id":"output","position":[400.0,0.0],"kind":{"type":"output","color":"mix"}}
    ]});
    let reply = editor.ai_command(
        "scene",
        "scene_material_set",
        &json!({
            "material_id":"lit","expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.material_asset_revision().to_string(),
            "material":{"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
                "address":"repeat","material_graph":graph},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let sampled = editor.session.scene().materials["lit"].clone();
    assert!(sampled.shader_textures.is_empty());
    // material_inspect reads the graph back with its slots and channels and
    // lists the slot it samples, as for a WGSL material.
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap();
    assert_eq!(row["material"]["material_graph"], graph);
    assert_eq!(row["shader_textures_used"], json!(["texture_a"]));
    edit_lit(&mut editor);
    let name = editor.material_draft.as_ref().unwrap().base_colors["arrow"].clone();
    let mut ui = Driver::new();
    // The modal grows to its full height over several frames; let it
    // settle so a click lands where the text was drawn.
    for _ in 0..40 {
        ui.frame(&mut editor, Vec::new());
    }
    ui.scroll_to(
        &mut editor,
        Text::ComponentName.plain(),
        Text::MaterialSurfaceShader.plain(),
    );
    ui.click(&mut editor, Text::MaterialSurfaceShader.plain());
    ui.scroll_to(
        &mut editor,
        Text::ComponentName.plain(),
        Text::MaterialSurfaceHdrOnly.plain(),
    );
    assert!(
        ui.shows(Text::MaterialShaderTextures.plain()),
        "{:?}",
        ui.texts
    );
    assert!(
        ui.shows("Texture A") && !ui.shows("Texture B"),
        "{:?}",
        ui.texts
    );
    let (position, _) = editor.session.history_position();
    ui.click(&mut editor, Text::ComponentNoTexture.plain());
    ui.click(&mut editor, &name);
    assert_eq!(editor.session.history_position().0, position + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::MaterialShaderTextures.plain())
    );
    let picked = &editor.session.scene().materials["lit"];
    assert_eq!(
        picked.shader_textures,
        [ShaderTexture {
            texture: Some("arrow".into()),
            linear: false
        }]
    );
    assert_eq!(picked.material_graph, sampled.material_graph);
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], sampled);
}

#[test]
fn material_graph_output_lists_eight_inputs_and_wiring_emission_is_one_undo_step() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    assert_eq!(before.alpha_mode, rot_scene::AlphaMode::Opaque);
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph::default()));
    let (position, _) = editor.session.history_position();
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    // The Output card and its Inspector list every input; an unconnected
    // optional one keeps the material's own value.
    for text in [
        "Color · Color",
        "Emission · Color",
        "Roughness · Float",
        "Metallic · Float",
        "Normal · Color",
        "Opacity · Blend or Mask only",
        "Vertex Offset · Color",
        "Coat · Float",
    ] {
        assert_eq!(
            ui.texts.iter().filter(|(shown, _)| shown == text).count(),
            2,
            "{text} on the card and in the Inspector: {:?}",
            ui.texts
        );
    }
    let unset: Vec<_> = ui
        .texts
        .iter()
        .filter(|(shown, _)| shown == Text::MaterialGraphMaterialValue.plain())
        .map(|(_, rect)| *rect)
        .collect();
    assert_eq!(unset.len(), 7, "{:?}", ui.texts);
    assert!(!ui.shows(Text::MaterialGraphMeshUv.plain()));
    // Pick Base Color for Emission, the topmost unset input.
    let emission = unset
        .iter()
        .min_by(|a, b| a.center().y.total_cmp(&b.center().y))
        .unwrap()
        .center();
    ui.frame(&mut editor, vec![egui::Event::PointerMoved(emission)]);
    for pressed in [true, false] {
        ui.frame(
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: emission,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, "Base Color · base");
    assert_eq!(
        editor.session.history_position().0,
        position,
        "the draft changes nothing before Apply"
    );
    // Opacity names its type once the material blends.
    editor.material_draft.as_mut().unwrap().value.alpha_mode = rot_scene::AlphaMode::Blend;
    ui.frame(&mut editor, Vec::new());
    assert!(ui.shows("Opacity · Float") && !ui.shows("Opacity · Blend or Mask only"));
    editor.material_draft.as_mut().unwrap().value.alpha_mode = rot_scene::AlphaMode::Opaque;
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::MaterialGraphTitle.plain())
    );
    let applied = &editor.session.scene().materials["lit"];
    let graph = applied.material_graph.as_ref().unwrap();
    let output = graph
        .nodes
        .iter()
        .find(|node| matches!(node.kind, MaterialNodeKind::Output { .. }))
        .unwrap();
    assert_eq!(
        output.kind,
        MaterialNodeKind::Output {
            color: Some("base".into()),
            emission: Some("base".into()),
            roughness: None,
            metallic: None,
            opacity: None,
            vertex_offset: None,
            coat: None,
            normal: None,
        }
    );
    let source = applied.surface_shader.as_deref().unwrap();
    assert!(source.contains("fn emission(base: vec3<f32>"), "{source}");
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

/// `scene_material_set` with a graph on "lit", as an AI app sends it.
fn set_graph(editor: &mut ComponentWorkspace, graph: &serde_json::Value) -> serde_json::Value {
    editor.ai_command(
        "scene",
        "scene_material_set",
        &json!({
            "material_id":"lit","expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.material_asset_revision().to_string(),
            "material":{"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
                "address":"repeat","material_graph":graph},
        }),
    )
}

#[test]
fn material_graph_outputs_set_through_mcp_read_back_through_inspect() {
    let directory = project();
    let mut editor = editor(directory.path());
    let graph = json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"glow","position":[0.0,100.0],"kind":{"type":"color","value":[0.0,2.0,0.0]}},
        {"id":"shine","position":[0.0,200.0],"kind":{"type":"float","value":0.25,"parameter":"shine"}},
        {"id":"output","position":[200.0,0.0],"kind":{"type":"output","color":"base",
            "emission":"glow","roughness":"shine","metallic":"shine","opacity":"shine"}}
    ]});
    let reply = set_graph(&mut editor, &graph);
    assert_eq!(reply["ok"], true, "{reply}");
    let source = editor.session.scene().materials["lit"]
        .surface_shader
        .clone()
        .unwrap();
    for function in ["surface", "emission", "roughness", "metallic", "alpha"] {
        assert!(source.contains(&format!("fn {function}(")), "{source}");
    }
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap();
    assert_eq!(row["material"]["material_graph"], graph);
    // A colour cannot drive Roughness; the refusal names the input.
    let mut wrong = graph.clone();
    wrong["nodes"][3]["kind"]["roughness"] = json!("glow");
    let reply = set_graph(&mut editor, &wrong);
    assert_ne!(reply["ok"], true, "{reply}");
    assert!(reply.to_string().contains("Roughness"), "{reply}");
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn material_graph_sine_and_smoothstep_are_added_wired_set_and_applied_as_one_undo_step() {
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
    // The menu groups its nodes once there are more than a dozen.
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    for text in [
        Text::MaterialGraphSources,
        Text::MaterialGraphMaths,
        Text::MaterialGraphTexture,
        Text::MaterialGraphWorldY,
        Text::MaterialGraphSine,
        Text::MaterialGraphSmoothstep,
        Text::MaterialGraphOneMinus,
    ] {
        assert!(ui.shows(text.plain()), "{text:?}: {:?}", ui.texts);
    }
    let y = |text: Text| {
        ui.texts
            .iter()
            .find(|(shown, _)| shown == text.plain())
            .unwrap()
            .1
            .center()
            .y
    };
    assert!(y(Text::MaterialGraphSources) < y(Text::MaterialGraphWorldY));
    assert!(y(Text::MaterialGraphWorldY) < y(Text::MaterialGraphMaths));
    assert!(y(Text::MaterialGraphMaths) < y(Text::MaterialGraphSine));
    assert!(y(Text::MaterialGraphSine) < y(Text::MaterialGraphTexture));
    ui.click(&mut editor, Text::MaterialGraphWorldY.plain());
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.click(&mut editor, Text::MaterialGraphSine.plain());
    // Sine's one input is a Float, shown on the card and in the Inspector.
    assert_eq!(
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == "Value · Float")
            .count(),
        2,
        "{:?}",
        ui.texts
    );
    ui.click(&mut editor, Text::MaterialGraphNoSource.plain());
    ui.click(&mut editor, "World Y · node-1");
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.click(&mut editor, Text::MaterialGraphSmoothstep.plain());
    for text in [Text::MaterialGraphEdge0, Text::MaterialGraphEdge1] {
        assert!(ui.shows(text.plain()), "{text:?}: {:?}", ui.texts);
    }
    ui.click(&mut editor, Text::MaterialGraphNoSource.plain());
    ui.click(&mut editor, "Sine · node-2");
    // Type 0.75 into Edge 1.
    let edge = component_field::test_field(&ui.ctx, Text::MaterialGraphEdge1).unwrap();
    ui.ctx.memory_mut(|memory| memory.request_focus(edge));
    ui.frame(&mut editor, Vec::new());
    ui.frame(
        &mut editor,
        vec![
            key(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text("0.75".into()),
        ],
    );
    ui.frame(
        &mut editor,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(
        editor.session.history_position().0,
        position,
        "the draft changes nothing before Apply"
    );
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::MaterialGraphTitle.plain())
    );
    let graph = editor.session.scene().materials["lit"]
        .material_graph
        .clone()
        .unwrap();
    let kind = |id: &str| {
        &graph
            .nodes
            .iter()
            .find(|node| node.id == id)
            .unwrap_or_else(|| panic!("{id} in {:?}", graph.nodes))
            .kind
    };
    assert_eq!(kind("node-1"), &MaterialNodeKind::WorldY);
    assert_eq!(
        kind("node-2"),
        &MaterialNodeKind::Sine {
            value: Some("node-1".into())
        }
    );
    assert_eq!(
        kind("node-3"),
        &MaterialNodeKind::Smoothstep {
            value: Some("node-2".into()),
            edge0: 0.0,
            edge1: 0.75,
        }
    );
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn material_graph_maths_nodes_set_through_mcp_read_back_through_inspect() {
    let directory = project();
    let mut editor = editor(directory.path());
    // A pulse by time over a gradient by world height.
    let graph = json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"time","position":[0.0,100.0],"kind":{"type":"time"}},
        {"id":"pulse","position":[200.0,100.0],"kind":{"type":"sine","value":"time"}},
        {"id":"height","position":[0.0,200.0],"kind":{"type":"world_y"}},
        {"id":"band","position":[200.0,200.0],"kind":{"type":"smoothstep","value":"height","edge0":0.0,"edge1":2.0}},
        {"id":"fade","position":[400.0,200.0],"kind":{"type":"one_minus","value":"band"}},
        {"id":"glow","position":[400.0,100.0],"kind":{"type":"clamp","value":"pulse","min":0.0,"max":1.0}},
        {"id":"dim","position":[400.0,0.0],"kind":{"type":"one_minus","value":"base"}},
        {"id":"output","position":[600.0,0.0],"kind":{"type":"output","color":"dim",
            "roughness":"fade","metallic":"glow"}}
    ]});
    let reply = set_graph(&mut editor, &graph);
    assert_eq!(reply["ok"], true, "{reply}");
    let source = editor.session.scene().materials["lit"]
        .surface_shader
        .clone()
        .unwrap();
    for expected in ["= world.y;", "= sin(", "vec3<f32>(1.0) - "] {
        assert!(source.contains(expected), "{expected}: {source}");
    }
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap();
    assert_eq!(row["material"]["material_graph"], graph);
    // Equal edges are refused, naming the node.
    let mut wrong = graph.clone();
    wrong["nodes"][4]["kind"]["edge1"] = json!(0.0);
    let reply = set_graph(&mut editor, &wrong);
    assert_ne!(reply["ok"], true, "{reply}");
    assert!(
        reply.to_string().contains("band") && reply.to_string().contains("must differ"),
        "{reply}"
    );
}

#[test]
fn material_graph_fresnel_is_found_in_a_scrolling_menu_and_cuts_a_mask() {
    let directory = project();
    let mut editor = editor(directory.path());
    let before = editor.session.scene().materials["lit"].clone();
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph::default()));
    let (position, _) = editor.session.history_position();
    // A window too short for the whole Add Node list.
    let mut ui = Driver::new();
    ui.size = egui::vec2(1400., 640.);
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    // On an Opaque material Opacity has no effect.
    assert!(ui.shows("Opacity · Blend or Mask only"), "{:?}", ui.texts);
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    assert!(
        ui.shows(Text::MaterialGraphFresnel.plain()),
        "{:?}",
        ui.texts
    );
    assert!(
        !ui.shows(Text::MaterialGraphSampleTexture.plain()),
        "the list is cut at the window: {:?}",
        ui.texts
    );
    ui.scroll_to(
        &mut editor,
        Text::MaterialGraphFresnel.plain(),
        Text::MaterialGraphSampleTexture.plain(),
    );
    ui.click(&mut editor, Text::MaterialGraphSampleTexture.plain());
    assert!(ui.shows("Slot"), "a scrolled-to item adds its node");
    // Search finds Fresnel and Enter adds it.
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.frame(&mut editor, vec![egui::Event::Text("fres".into())]);
    ui.frame(
        &mut editor,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    ui.frame(&mut editor, Vec::new());
    // Its Power input, on the card and in the Inspector, falls back to the
    // Default Power row below it.
    assert_eq!(
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == "Power · Float")
            .count(),
        2,
        "{:?}",
        ui.texts
    );
    assert_eq!(
        ui.texts
            .iter()
            .filter(|(shown, _)| shown == Text::MaterialGraphDefaultPower.plain())
            .count(),
        2,
        "the unconnected input and the number row: {:?}",
        ui.texts
    );
    // Wire it to Opacity on a Mask material, then apply.
    let draft = editor.material_draft.as_mut().unwrap();
    draft.value.alpha_mode = rot_scene::AlphaMode::Mask;
    let graph = &mut draft.graph.as_mut().unwrap().graph;
    let fresnel = graph
        .nodes
        .iter()
        .find(|node| matches!(node.kind, MaterialNodeKind::Fresnel { .. }))
        .unwrap()
        .id
        .clone();
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|node| node.id == fresnel)
            .unwrap()
            .kind,
        MaterialNodeKind::Fresnel {
            power: None,
            default_power: rot_scene::DEFAULT_FRESNEL_POWER
        }
    );
    graph
        .nodes
        .iter_mut()
        .find(|node| matches!(node.kind, MaterialNodeKind::Output { .. }))
        .unwrap()
        .kind
        .set_input(rot_scene::MaterialPort::Opacity, Some(fresnel));
    ui.frame(&mut editor, Vec::new());
    assert!(
        ui.shows("Opacity · Float") && !ui.shows("Opacity · Blend or Mask only"),
        "Mask uses Opacity: {:?}",
        ui.texts
    );
    assert_eq!(editor.session.history_position().0, position);
    ui.click(&mut editor, Text::MaterialGraphApply.plain());
    assert_eq!(editor.session.history_position().0, position + 1);
    let source = editor.session.scene().materials["lit"]
        .surface_shader
        .clone()
        .unwrap();
    assert!(
        source.contains("fn alpha(") && source.contains("fresnel(world, 5.0)"),
        "{source}"
    );
    rot_render::validate_surface_shader(&source).unwrap();
    editor.material_draft = None;
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn a_rim_and_a_mask_dissolve_are_set_through_mcp_alone() {
    let directory = project();
    let mut editor = editor(directory.path());
    // Hand-written WGSL: a rim light, and holes in Mask mode.
    let source = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, rim: vec3<f32>) -> vec3<f32> { return base + rim * fresnel(world, 3.0); }\n\
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32) -> f32 { return step(fract(time * 0.1), dot(view_direction(world), vec3(0.0, 0.0, 1.0))); }";
    let set = |editor: &mut ComponentWorkspace, material: serde_json::Value| {
        editor.ai_command(
            "scene",
            "scene_material_set",
            &json!({
                "material_id":"lit","expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.material_asset_revision().to_string(),
                "material":material,
            }),
        )
    };
    let reply = set(
        &mut editor,
        json!({"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
            "address":"repeat","alpha_mode":"mask","alpha_cutoff":0.5,
            "surface_shader":source,"shader_parameters":{"rim":[0.2,0.8,2.0]}}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let material = &editor.session.scene().materials["lit"];
    assert_eq!(material.alpha_mode, rot_scene::AlphaMode::Mask);
    assert_eq!(material.surface_shader.as_deref(), Some(source));
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap()
        .clone();
    assert_eq!(row["material"]["alpha_mode"], "mask", "{row}");
    assert_eq!(row["material"]["surface_shader"], source, "{row}");
    // A non-number power is refused, says how to call fresnel, and keeps
    // the last good shader.
    let bad = source.replace("fresnel(world, 3.0)", "fresnel(world, vec2(3.0))");
    let reply = set(
        &mut editor,
        json!({"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
            "address":"repeat","surface_shader":bad}),
    );
    assert_ne!(reply["ok"], true, "{reply}");
    assert!(
        reply
            .to_string()
            .contains("fresnel takes (world: vec3<f32>, power: f32)"),
        "{reply}"
    );
    assert_eq!(
        editor.session.scene().materials["lit"]
            .surface_shader
            .as_deref(),
        Some(source)
    );
    // The graph route: a Fresnel node into Emission.
    let graph = json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"rim","position":[0.0,100.0],"kind":{"type":"fresnel","default_power":3.0}},
        {"id":"blue","position":[0.0,200.0],"kind":{"type":"color","value":[0.25,0.75,2.0]}},
        {"id":"glow","position":[200.0,100.0],"kind":{"type":"mix","a":"base","b":"blue","weight":"rim"}},
        {"id":"output","position":[400.0,0.0],"kind":{"type":"output","color":"base","emission":"glow"}}
    ]});
    let reply = set_graph(&mut editor, &graph);
    assert_eq!(reply["ok"], true, "{reply}");
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap()
        .clone();
    assert_eq!(row["material"]["material_graph"], graph);
    // A Default Power of 0 is refused, naming the node.
    let mut wrong = graph.clone();
    wrong["nodes"][1]["kind"]["default_power"] = json!(0.0);
    let reply = set_graph(&mut editor, &wrong);
    assert_ne!(reply["ok"], true, "{reply}");
    assert!(
        reply.to_string().contains("rim") && reply.to_string().contains("Default Power"),
        "{reply}"
    );
}

/// A half-wired graph: U times 0.5, a One Minus with nothing connected,
/// Time, a Sample Texture of the empty slot A, and an Output of Base Color.
fn preview_graph() -> rot_scene::MaterialGraph {
    serde_json::from_value(json!({"nodes":[
        {"id":"u","position":[0.0,0.0],"kind":{"type":"uv_u"}},
        {"id":"half","position":[0.0,100.0],"kind":{"type":"float","value":0.5}},
        {"id":"scaled","position":[200.0,0.0],"kind":{"type":"multiply","a":"u","b":"half"}},
        {"id":"open","position":[200.0,100.0],"kind":{"type":"one_minus"}},
        {"id":"clock","position":[0.0,200.0],"kind":{"type":"time"}},
        {"id":"tex","position":[200.0,200.0],"kind":{"type":"sample_texture","slot":"a","channel":"color"}},
        {"id":"base","position":[0.0,300.0],"kind":{"type":"base_color"}},
        {"id":"output","position":[400.0,0.0],"kind":{"type":"output","color":"base"}}
    ]}))
    .unwrap()
}

fn graph_draft(editor: &mut ComponentWorkspace) -> &mut graph_editor::Draft {
    editor
        .material_draft
        .as_mut()
        .unwrap()
        .graph
        .as_mut()
        .unwrap()
}

fn requests() -> u32 {
    graph_editor::node_preview::REQUESTS.with(std::cell::Cell::get)
}

/// Draw frames until the node preview shows what it was last asked for.
fn settle(ui: &mut Driver, editor: &mut ComponentWorkspace) {
    for _ in 0..500 {
        ui.frame(editor, Vec::new());
        if graph_draft(editor).node_preview().settled() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the node preview never finished");
}

fn centre_pixel(editor: &mut ComponentWorkspace) -> egui::Color32 {
    let size = graph_editor::node_preview::SIZE;
    let shown = graph_draft(editor).node_preview().shown().unwrap();
    shown.image.as_ref().unwrap().pixels[size / 2 * size + size / 2]
}

#[test]
fn material_graph_node_preview_shows_the_selected_nodes_centre_pixel_and_range() {
    let directory = project();
    let mut editor = editor(directory.path());
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(preview_graph()));
    let mut ui = Driver::new();
    for _ in 0..40 {
        ui.frame(&mut editor, Vec::new());
    }
    // The Output starts selected; pick Multiply in the Node picker.
    settle(&mut ui, &mut editor);
    ui.click(&mut editor, "Output · output");
    ui.click(&mut editor, "Multiply · scaled");
    settle(&mut ui, &mut editor);
    // U at the centre pixel is 32.5 / 64; the square runs U 0.5/64 to 63.5/64.
    let centre = 32.5_f32 / 64.0 * 0.5;
    let grey = egui::ecolor::gamma_u8_from_linear_f32(centre);
    assert_eq!(
        centre_pixel(&mut editor),
        egui::Color32::from_rgb(grey, grey, grey)
    );
    for text in [
        Text::MaterialGraphNodePreview.plain(),
        Text::MaterialGraphMin.plain(),
        "0.004",
        Text::MaterialGraphMax.plain(),
        "0.496",
    ] {
        assert!(ui.shows(text), "{text} is drawn: {:?}", ui.texts);
    }
    let shown = graph_draft(&mut editor).node_preview().shown().unwrap();
    assert_eq!(
        shown.range,
        Some((
            rot_scene::MaterialValue::Float(0.5 / 64.0 * 0.5),
            rot_scene::MaterialValue::Float(63.5 / 64.0 * 0.5)
        ))
    );
    assert!(shown.notes.is_empty() && !shown.uses_time);
}

#[test]
fn material_graph_node_preview_computes_only_for_a_selected_node_whose_inputs_change() {
    let directory = project();
    let mut editor = editor(directory.path());
    let mut ui = Driver::new();
    // The material form alone, then the graph with nothing selected.
    edit_lit(&mut editor);
    for _ in 0..10 {
        ui.frame(&mut editor, Vec::new());
    }
    assert_eq!(requests(), 0);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(preview_graph()));
    graph_draft(&mut editor).select(None);
    for _ in 0..10 {
        ui.frame(&mut editor, Vec::new());
    }
    assert_eq!(requests(), 0, "nothing selected, nothing computed");
    assert!(!ui.shows(Text::MaterialGraphNodePreview.plain()));
    graph_draft(&mut editor).select(Some(2));
    settle(&mut ui, &mut editor);
    assert_eq!(requests(), 1);
    // Frames, and moving a card, compute nothing again.
    for _ in 0..5 {
        ui.frame(&mut editor, Vec::new());
    }
    graph_draft(&mut editor).graph.nodes[1].position[0] += 50.0;
    settle(&mut ui, &mut editor);
    assert_eq!(requests(), 1, "same inputs, same preview");
    assert!(ui.shows(Text::MaterialGraphNodePreview.plain()));
    // An upstream value changes it.
    graph_draft(&mut editor).graph.nodes[1].kind = rot_scene::MaterialNodeKind::Float {
        value: 0.25,
        parameter: None,
    };
    settle(&mut ui, &mut editor);
    assert_eq!(requests(), 2);
    let shown = graph_draft(&mut editor).node_preview().shown().unwrap();
    assert_eq!(
        shown.range.unwrap().1,
        rot_scene::MaterialValue::Float(63.5 / 64.0 * 0.25)
    );
    // Closed, the graph computes nothing.
    ui.click(&mut editor, Text::ComponentCancel.plain());
    assert!(editor.material_draft.as_ref().unwrap().graph.is_none());
    for _ in 0..10 {
        ui.frame(&mut editor, Vec::new());
    }
    assert_eq!(requests(), 2);
    assert!(!ui.shows(Text::MaterialGraphNodePreview.plain()));
}

#[test]
fn material_graph_node_preview_follows_time_only_with_animate_materials() {
    let directory = project();
    let mut editor = editor(directory.path());
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(preview_graph()));
    graph_draft(&mut editor).select(Some(4));
    let mut ui = Driver::new();
    for _ in 0..40 {
        ui.frame(&mut editor, Vec::new());
    }
    settle(&mut ui, &mut editor);
    let shown = graph_draft(&mut editor).node_preview().shown().unwrap();
    assert!(shown.uses_time);
    // Animate Materials off: time stays at 0, nothing repaints for it.
    assert_eq!(
        shown.range,
        Some((
            rot_scene::MaterialValue::Float(0.0),
            rot_scene::MaterialValue::Float(0.0)
        ))
    );
    let still = requests();
    for _ in 0..5 {
        ui.frame(&mut editor, Vec::new());
    }
    assert_eq!(requests(), still);
    assert!(!ui.repaint, "a stopped clock asks for no frames");
    // On: the Time node follows the clock and keeps repainting.
    editor.view.animate_materials =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
    for _ in 0..10 {
        ui.frame(&mut editor, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(ui.repaint);
    assert!(requests() >= still + 3, "{} after {still}", requests());
    let shown = graph_draft(&mut editor).node_preview().shown().unwrap();
    let rot_scene::MaterialValue::Float(seconds) = shown.range.unwrap().0 else {
        panic!("Time is a Float");
    };
    assert!(seconds >= 2.0, "{seconds}");
    // A node that does not use time is not computed again as it runs.
    graph_draft(&mut editor).select(Some(2));
    settle(&mut ui, &mut editor);
    let moving = requests();
    for _ in 0..10 {
        ui.frame(&mut editor, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(requests(), moving);
}

#[test]
fn material_graph_node_preview_names_an_open_input_output_and_an_empty_slot() {
    let directory = project();
    let mut editor = editor(directory.path());
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph = Some(graph_editor::Draft::new(preview_graph()));
    let mut ui = Driver::new();
    for _ in 0..40 {
        ui.frame(&mut editor, Vec::new());
    }
    let mut shows = |editor: &mut ComponentWorkspace, index: usize, text: &str| {
        graph_draft(editor).select(Some(index));
        settle(&mut ui, editor);
        assert!(ui.shows(text), "{text} is drawn: {:?}", ui.texts);
    };
    shows(
        &mut editor,
        3,
        "Node \"open\" / Value: Connect a Float or Color input.",
    );
    assert!(graph_draft(&mut editor)
        .node_preview()
        .shown()
        .unwrap()
        .image
        .is_none());
    shows(&mut editor, 7, Text::MaterialGraphPreviewOutput.plain());
    // An empty slot reads white and says so.
    shows(&mut editor, 5, "Texture A is empty and reads white.");
    assert_eq!(centre_pixel(&mut editor), egui::Color32::WHITE);
}

#[test]
fn material_inspect_returns_a_graph_nodes_value_range_on_request() {
    let directory = project();
    let mut editor = editor(directory.path());
    let reply = editor.ai_command(
        "scene",
        "scene_material_set",
        &json!({
            "material_id":"lit","expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.material_asset_revision().to_string(),
            "material":{"tint":[1,0.5,0.25],"base_color_texture":null,"filter":"linear",
                "address":"repeat","material_graph":preview_graph()},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let inspect = |editor: &mut ComponentWorkspace, node: &str| {
        editor.ai_command(
            "scene",
            "material_inspect",
            &json!({"graph_material_id":"lit","graph_node_id":node,"limit":"1"}),
        )
    };
    let scaled = inspect(&mut editor, "scaled");
    assert_eq!(
        scaled["result"]["node_range"],
        json!({"node_id":"scaled","type":"float","min":[0.00390625],"max":[0.49609375],
            "uses_time":false,"notes":[]}),
        "{scaled}"
    );
    // Nodes still page as before.
    assert_eq!(scaled["result"]["nodes"].as_array().unwrap().len(), 1);
    let base = inspect(&mut editor, "base");
    assert_eq!(base["result"]["node_range"]["type"], "color");
    assert_eq!(base["result"]["node_range"]["min"], json!([1.0, 0.5, 0.25]));
    let clock = inspect(&mut editor, "clock");
    assert_eq!(clock["result"]["node_range"]["uses_time"], true);
    let open = inspect(&mut editor, "open");
    assert_eq!(
        open["result"]["node_range"]["error"],
        "Node \"open\" / Value: Connect a Float or Color input."
    );
    let texture = inspect(&mut editor, "tex");
    assert_eq!(
        texture["result"]["node_range"]["notes"],
        json!(["Texture A is empty and reads white."])
    );
    // Without the request there is no range; an unknown node is refused.
    let plain = editor.ai_command(
        "scene",
        "material_inspect",
        &json!({"graph_material_id":"lit"}),
    );
    assert!(plain["result"].get("node_range").is_none(), "{plain}");
    let missing = inspect(&mut editor, "nope");
    assert_eq!(missing["error"]["code"], "node_unavailable", "{missing}");
    let alone = editor.ai_command("scene", "material_inspect", &json!({"graph_node_id":"u"}));
    assert_ne!(alone["ok"], true, "{alone}");
}

#[path = "material_graph_noise_editor_tests.rs"]
mod noise_editor_tests;

#[path = "material_graph_color_editor_tests.rs"]
mod color_editor_tests;

#[path = "material_graph_variant_editor_tests.rs"]
mod variant_editor_tests;
