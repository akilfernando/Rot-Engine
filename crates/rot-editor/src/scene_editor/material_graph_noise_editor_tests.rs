//! In-process checks of the graph's Noise group and the Output's Normal
//! input in the material editor.
use super::*;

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
