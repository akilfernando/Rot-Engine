//! Noise, Stamp and Erode under the brush, from the drag to the file.
use super::super::super::component_terrain::tests::{create, editor, settle, wait};
use super::super::super::terrain_pictures::Shipped;
use super::tests::stroke_tool;
use super::*;
use crate::workspace::Action;

fn mountain() -> Arc<TerrainPicture> {
    Arc::new(Shipped::Mountain.picture().unwrap())
}

#[test]
fn a_drag_sizes_and_turns_one_stamp_and_the_next_click_repeats_it() {
    let mut tool = stroke_tool(TerrainBrushMode::Stamp(TerrainStamp::DEFAULT));
    assert!(
        !tool.press([0.0, 0.0], false, 0.0) && !tool.stroking(),
        "nothing to press while the picture is read"
    );
    tool.picture = Some(mountain());
    let ground = tool.target.as_ref().unwrap().terrain.clone().unwrap();
    let copy = |tool: &Tool| tool.target.as_ref().unwrap().terrain.clone().unwrap();

    assert!(tool.press([1.0, 0.0], false, 0.0));
    assert!(copy(&tool) != ground);
    // The picture's right side follows the pointer. Up on the ground's plan
    // is toward negative Z, a turn of 90 degrees as Rotation Y counts.
    assert!(tool.drag([7.0, 0.0], 0.1));
    assert_eq!((tool.radius, tool.stamp.turn), (6.0, 0.0));
    assert!(tool.drag([1.0, -5.0], 0.2));
    assert_eq!((tool.radius, tool.stamp.turn), (5.0, 90.0));
    assert!(!tool.drag([1.0, -5.0], 9.0), "holding still adds nothing");
    assert!(!tool.drag([1.1, 0.0], 9.1), "less than a sample is no size");
    assert_eq!(tool.anchor(), Some([1.0, 0.0]));
    let shown = copy(&tool);
    let brushes = tool.release().unwrap();
    assert_eq!(brushes.len(), 1);
    assert_eq!((brushes[0].center, brushes[0].radius), ([1.0, 0.0], 5.0));
    let mut once = ground.clone();
    once.sculpt_stroke_with(&brushes, Some(&mountain()))
        .unwrap();
    assert!(once == shown, "the drag left no trace of the sizes before");

    // Shift digs with the same picture, size and turn.
    tool.press([0.0, 0.0], true, 10.0);
    let dug = tool.release().unwrap();
    let stamp = TerrainStamp {
        turn: 90.0,
        join: TerrainJoin::Subtract,
        ..TerrainStamp::DEFAULT
    };
    assert_eq!(dug[0].mode, TerrainBrushMode::Stamp(stamp));
    assert_eq!(dug[0].radius, 5.0);
    // Escape drops the stamp that is being dragged.
    tool.press([0.0, 0.0], false, 11.0);
    assert!(tool.cancel_stroke());
    assert!(tool.anchor().is_none() && tool.release().is_none());
}

#[test]
fn each_shape_brush_writes_what_the_view_showed_and_undo_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut editor = editor(dir.path());
    let asset = create(&mut editor, &ctx);
    let file = dir.path().join("Assets/Terrain.terrain");
    editor.toggle_terrain_tool();
    assert!(editor.terrain_tool.active(), "{:?}", editor.error);
    for mode in [
        TerrainBrushMode::Noise(TerrainNoise::DEFAULT),
        TerrainBrushMode::Erode(TerrainErosion::DEFAULT),
        TerrainBrushMode::Stamp(TerrainStamp::DEFAULT),
    ] {
        let before = std::fs::read(&file).unwrap();
        let store = editor.assets.as_ref().unwrap();
        let (root, revision) = (store.root().to_owned(), store.revision());
        editor.terrain_tool.sync(&root, revision);
        editor.terrain_tool.mode = mode;
        editor.terrain_tool.picture = is_stamp(mode).then(mountain);
        (editor.terrain_tool.radius, editor.terrain_tool.strength) = (12.0, 3.0);
        editor.terrain_tool.blend = 1.0;
        let steps = editor.session.history_position().0;
        editor.begin_terrain_stroke([0.0, 0.0], false, 0.0);
        editor.drag_terrain_stroke([10.0, 0.0], 0.05);
        editor.drag_terrain_stroke([10.0, 4.0], 0.2);
        assert_eq!(std::fs::read(&file).unwrap(), before, "{mode:?}");
        let shown = Arc::clone(&editor.meshes[&asset]);
        editor.finish_terrain_stroke();
        wait(&mut editor, &ctx, "the stroke never landed", &|editor| {
            let store = editor.assets.as_ref().unwrap();
            editor.asset_import.is_none()
                && editor.terrain_tool.committed.is_none()
                && Arc::ptr_eq(&editor.meshes[&asset], &store.mesh_snapshots()[&asset])
        });
        assert_eq!(editor.asset_import_error, None, "{mode:?}");
        let written = std::fs::read(&file).unwrap();
        assert_ne!(written, before, "{mode:?}");
        assert!(
            editor.meshes[&asset].vertices == shown.vertices,
            "{mode:?}: the file is what the view showed"
        );
        assert_eq!(editor.session.history_position().0, steps + 1);
        editor.command(Action::Undo);
        assert_eq!(std::fs::read(&file).unwrap(), before, "{mode:?}");
        editor.command(Action::Redo);
        assert_eq!(std::fs::read(&file).unwrap(), written, "{mode:?}");
        // The next brush starts from the imported ground.
        settle(&mut editor, &ctx);
        let terrain = Terrain::parse(&written).unwrap().to_mesh().unwrap();
        assert!(editor.meshes[&asset].vertices == terrain.vertices);
    }
}

#[test]
fn the_bar_has_each_shape_brush_s_settings() {
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    let viewport = egui::Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(700.0, 400.0));
    for mode in TerrainBrushMode::ALL
        .into_iter()
        .filter(|mode| mode.shapes())
    {
        let mut tool = stroke_tool(mode);
        let mut bar = egui::Rect::NOTHING;
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                bar = tool.bar(ui, viewport, None, &[], None).response.rect;
            });
            output.textures_delta.clear();
        }
        assert!(viewport.contains_rect(bar), "{mode:?}: {bar:?}");
    }
}

/// What the editor does on the CPU from the button or the pointer to the mesh
/// it hands to the view, on the largest terrain with hills and paint. Run
/// alone in release:
/// `cargo test --release -p rot-editor bench_largest_terrain_stroke -- --ignored --nocapture`.
#[test]
#[ignore = "release timing: the first and the next stamps of a stroke on the largest terrain"]
fn bench_largest_terrain_stroke() {
    use std::time::Instant;
    const SOURCE: &str = "Assets/Terrain.terrain";
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut editor = editor(dir.path());
    let asset = create(&mut editor, &ctx);
    let side = rot_assets::MAX_TERRAIN_SAMPLES;
    let mut ground = Terrain::flat([512.0; 2], 60.0, side, side).unwrap();
    for (index, height) in ground.heights.iter_mut().enumerate() {
        let (x, z) = ((index % side) as f32, (index / side) as f32);
        *height = (((x * 0.05).sin() + (z * 0.04).cos()) * 8_000.0 + 30_000.0) as u16;
    }
    ground.weights = Some(
        (0..side * side)
            .map(|at| [(at % 200) as u8, 0, 9])
            .collect(),
    );
    let before = std::fs::read(dir.path().join(SOURCE)).unwrap();
    let after = ground.to_bytes().unwrap();
    rot_assets::publish_project_terrain(dir.path(), SOURCE, &before, &after).unwrap();
    wait(&mut editor, &ctx, "the terrain never imported", &|editor| {
        let mesh = editor.meshes.get(&asset);
        mesh.is_some_and(|mesh| mesh.vertices.len() == side * side)
    });
    settle(&mut editor, &ctx);
    let time = |editor: &mut ComponentWorkspace, work: &dyn Fn(&mut ComponentWorkspace)| {
        let shown = Arc::clone(&editor.meshes[&asset]);
        let start = Instant::now();
        work(editor);
        let time = start.elapsed().as_secs_f64() * 1_000.0;
        assert!(!Arc::ptr_eq(&shown, &editor.meshes[&asset]), "no stamp");
        time
    };
    for mode in TerrainBrushMode::ALL {
        let (mut firsts, mut nexts) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            // The brush is taken up anew, so nothing is left of a last stroke.
            editor.toggle_terrain_tool();
            assert!(editor.terrain_tool.active(), "{:?}", editor.error);
            let store = editor.assets.as_ref().unwrap();
            let (root, revision) = (store.root().to_owned(), store.revision());
            editor.terrain_tool.sync(&root, revision);
            editor.terrain_tool.mode = mode;
            editor.terrain_tool.layer = 1;
            editor.terrain_tool.picture = is_stamp(mode).then(mountain);
            (editor.terrain_tool.radius, editor.terrain_tool.strength) = (32.0, 3.0);
            firsts.push(time(&mut editor, &|editor| {
                editor.begin_terrain_stroke([-100.0, 0.0], false, 0.0)
            }));
            for stamp in 1..=20 {
                // Far enough on, and late enough, that each one stamps.
                let center = [stamp as f32 * 10.0 - 100.0, stamp as f32 + 20.0];
                nexts.push(time(&mut editor, &|editor| {
                    editor.drag_terrain_stroke(center, f64::from(stamp))
                }));
            }
            editor.cancel_terrain_stroke();
            editor.toggle_terrain_tool();
            assert!(!editor.terrain_tool.active());
        }
        for (name, times) in [("first", &mut firsts), ("next", &mut nexts)] {
            times.sort_by(f64::total_cmp);
            println!(
                "{} {name} stamp at {side} by {side}: median {:.1} ms, worst {:.1} ms, {} of {} over 33 ms",
                mode.name(),
                times[times.len() / 2],
                times[times.len() - 1],
                times.iter().filter(|time| **time > 33.0).count(),
                times.len()
            );
        }
    }
    // The selected terrain's collider outline, in view as a whole.
    assert!(!editor.terrain_tool.active() && !editor.selection.is_empty());
    editor.preview_world = editor.session.scene().world_matrices().unwrap();
    let mut times = Vec::new();
    let mut shapes = 0;
    for _ in 0..50 {
        let start = Instant::now();
        let output = super::super::outlines::bound_tests::frame(
            &ctx,
            &mut editor,
            glam::Vec3::new(0.0, 500.0, 0.0),
            glam::Vec3::ZERO,
        );
        shapes = output.shapes.len();
        std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        times.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    assert!(shapes > 500, "the outline is painted");
    let first = times.remove(0);
    times.sort_by(f64::total_cmp);
    println!(
        "collider outline at {side} by {side}: {shapes} shapes, first frame {first:.1} ms, then median {:.1} ms, worst {:.1} ms",
        times[times.len() / 2],
        times[times.len() - 1],
    );
}
