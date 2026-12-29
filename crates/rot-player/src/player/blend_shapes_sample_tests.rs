//! The Blend Shapes sample: a face its model's clip moves beside one a
//! script moves.
use super::{game, play, ticks, Run};
use rot_scene::component_scene::Component;

/// The weights of Smile, Blink and Surprise a renderer draws with.
fn weights(run: &Run, component: &str) -> [f32; 3] {
    let game = game(run);
    let row = game
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|part| matches!(part.kind, Component::MeshRenderer { .. }))
        .position(|part| part.id == component)
        .unwrap();
    let draw = game.draw_frame().hierarchy().unwrap();
    let shown = draw.shape_rows().row(row).cloned().unwrap_or_default();
    ["Smile", "Blink", "Surprise"].map(|name| shown.get(name))
}

#[test]
fn blend_shapes_sample_plays_its_clip_and_its_script_the_same_each_time() {
    let watch = || {
        let mut run = play("blend-shapes", "blend-shapes.scene.json");
        let mut seen = Vec::new();
        for _ in 0..ticks(8.0) {
            run.step().unwrap();
            seen.push((
                weights(&run, "clip-face-mesh"),
                weights(&run, "script-face-mesh"),
            ));
        }
        seen
    };
    let seen = watch();
    assert_eq!(watch(), seen, "two runs");
    let at = |seconds: f64| seen[ticks(seconds) as usize - 1];
    let close = |got: [f32; 3], wanted: [f32; 3]| {
        let near = got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(near, "{got:?}, not {wanted:?}");
    };
    // The clip blinks, smiles, blinks again and is surprised, then loops.
    close(at(0.3).0, [0.0, 0.0, 0.0]);
    close(at(0.5).0, [0.0, 1.0, 0.0]);
    close(at(1.5).0, [1.0, 0.0, 0.0]);
    close(at(2.1).0, [0.9, 1.0, 0.0]);
    close(at(3.25).0, [0.0, 0.0, 1.0]);
    close(at(5.5).0, [1.0, 0.0, 0.0]);
    // The script blinks every three seconds and is all smile at the third.
    close(at(0.1).1, [0.00274, 1.0, 0.0]);
    close(at(3.0).1, [1.0, 0.0, 0.0]);
    close(at(3.1).1, [0.99726, 1.0, 0.0]);
    close(at(6.0).1, [0.0, 0.0, 0.0]);
}
