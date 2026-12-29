//! Shape Terrain on a real project folder: what it shows, writes and leaves.
use super::super::component_terrain::tests::{create, editor};
use super::super::terrain_pictures::Shipped;
use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::Component;

const FILE: &str = "Assets/Terrain.terrain";

/// Turn the editor's frames until something is so.
fn wait(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    what: &str,
    done: impl Fn(&ComponentWorkspace) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(editor) {
        assert!(Instant::now() < deadline, "{what}: {}", state_of(editor));
        editor.asset_import_frame(ctx, false);
        editor.poll_assets(ctx);
        editor.update_terrain_shape(ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Where the window and the asset worker are, for a wait that ran out.
fn state_of(editor: &ComponentWorkspace) -> String {
    let window = editor.terrain_shape.open.as_ref().map(|open| {
        let made = open.made.as_ref().map(|(_, made)| made.is_ok());
        (open.applying, open.read.is_some(), made, open.error.clone())
    });
    format!(
        "window (applying, read, made, error) {window:?}, asset worker {}, {:?}, {:?}",
        editor.terrain_worker_busy(),
        editor.asset_import_error,
        editor.error
    )
}

fn settings(editor: &mut ComponentWorkspace) -> &mut Settings {
    &mut editor
        .terrain_shape
        .settings
        .as_mut()
        .expect("the file is read")
        .1
}

/// The preview is of the settings as they are now.
fn previewed(editor: &ComponentWorkspace) -> bool {
    let (Some(open), Some((_, settings))) =
        (&editor.terrain_shape.open, &editor.terrain_shape.settings)
    else {
        return false;
    };
    matches!(&open.made, Some((input, Ok(_))) if input.settings == *settings)
}

fn show(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    wait(editor, ctx, "the preview never came", previewed);
}

fn apply(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    show(editor, ctx);
    let wanted = editor.update_terrain_shape(ctx);
    editor.apply_terrain_shape(wanted.as_ref());
}

/// Apply, and wait until the written mesh is the one that is shown.
fn write(editor: &mut ComponentWorkspace, ctx: &egui::Context, asset: &str) {
    apply(editor, ctx);
    wait(editor, ctx, "Apply never landed", |editor| {
        editor.terrain_shape.open.is_none() && imported(editor, asset)
    });
}

/// Undo or Redo. While the project is being read again they are refused with
/// a message and change nothing, so the step is asked for again.
fn step(editor: &mut ComponentWorkspace, action: Action) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        editor.command(action);
        match &editor.error {
            Some(error) if error.contains("catalog Busy") && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(2));
            }
            error => return assert_eq!(*error, None),
        }
    }
}

fn imported(editor: &ComponentWorkspace, asset: &str) -> bool {
    let store = editor.assets.as_ref().unwrap();
    Arc::ptr_eq(&editor.meshes[asset], &store.mesh_snapshots()[asset])
}

/// An editor on a new terrain with the window open, and its mesh asset.
fn opened(root: &Path, ctx: &egui::Context) -> (ComponentWorkspace, String) {
    let mut editor = editor(root);
    let asset = create(&mut editor, ctx);
    editor.command(Action::ShapeTerrain);
    assert_eq!(editor.error, None);
    (editor, asset)
}

#[test]
fn a_preview_leaves_the_file_the_scene_and_undo_alone_and_cancel_takes_it_down() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    let before = std::fs::read(dir.path().join(FILE)).unwrap();
    let (scene, history) = (
        editor.session.scene().clone(),
        editor.session.history_position(),
    );
    show(&mut editor, &ctx);
    assert!(!imported(&editor, &asset), "the preview is shown");
    let heights = |editor: &ComponentWorkspace| {
        let mesh = &editor.meshes[&asset];
        let heights = mesh.vertices.iter().map(|vertex| vertex.position[1]);
        (
            heights.clone().fold(9.0, f32::min),
            heights.fold(0.0, f32::max),
        )
    };
    let (low, high) = heights(&editor);
    assert!(
        low >= 1.99 && high <= 6.01 && high - low > 1.5,
        "{low} {high}"
    );

    // Each kind shows something else, and a new one follows the settings.
    settings(&mut editor).kind = Kind::Stamp;
    show(&mut editor, &ctx);
    let stamped = heights(&editor);
    assert!(stamped != (low, high) && stamped.1 > 5.0, "{stamped:?}");
    settings(&mut editor).picture = Choice::Shipped(Shipped::Crater);
    show(&mut editor, &ctx);
    settings(&mut editor).kind = Kind::Erosion;
    settings(&mut editor).passes = 1;
    show(&mut editor, &ctx);
    let open = editor.terrain_shape.open.as_ref().unwrap();
    assert!(
        matches!(&open.made, Some((_, Ok(made))) if made.after.is_none()),
        "level ground does not wear, so there is nothing to apply"
    );
    settings(&mut editor).kind = Kind::Noise;
    show(&mut editor, &ctx);
    assert_eq!(
        heights(&editor),
        (low, high),
        "the same seed, the same hills"
    );

    assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), before);
    assert_eq!(editor.session.scene(), &scene);
    assert_eq!(editor.session.history_position(), history);
    editor.close_terrain_shape();
    assert!(imported(&editor, &asset), "the imported mesh is back");
    assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), before);
}

#[test]
fn apply_is_one_undo_step_and_undo_and_redo_give_the_bytes_back() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    let file = dir.path().join(FILE);
    let flat = std::fs::read(&file).unwrap();
    let steps = editor.session.history_position().0;
    write(&mut editor, &ctx, &asset);
    let hills = std::fs::read(&file).unwrap();
    assert_ne!(hills, flat);
    assert_eq!(editor.session.history_position(), (steps + 1, steps + 1));
    assert_eq!(editor.session.history_label(true), Some("Shape Terrain"));

    // The settings stay for the next time, so wearing the hills is Erosion
    // and Apply.
    editor.command(Action::ShapeTerrain);
    settings(&mut editor).kind = Kind::Erosion;
    settings(&mut editor).passes = 2;
    write(&mut editor, &ctx, &asset);
    let worn = std::fs::read(&file).unwrap();
    assert_ne!(worn, hills);

    // Paint has a name of its own on Undo.
    editor.command(Action::ShapeTerrain);
    let paint = settings(&mut editor);
    paint.kind = Kind::Paint;
    (paint.rules.steep, paint.rules.steep_from) = (1, 10.0);
    // The material has no layers to choose, so the rules are set here.
    let read = |editor: &ComponentWorkspace| {
        let open = editor.terrain_shape.open.as_ref();
        open.is_some_and(|open| open.read.is_some())
    };
    wait(&mut editor, &ctx, "the file was never read", read);
    write(&mut editor, &ctx, &asset);
    assert_eq!(editor.session.history_label(true), Some("Paint Terrain"));
    let painted = Terrain::parse(&std::fs::read(&file).unwrap()).unwrap();
    assert!(painted.weights.is_some());

    for bytes in [&worn, &hills, &flat] {
        step(&mut editor, Action::Undo);
        assert_eq!(&std::fs::read(&file).unwrap(), bytes);
    }
    step(&mut editor, Action::Redo);
    assert_eq!(std::fs::read(&file).unwrap(), hills);
}

#[test]
fn a_road_follows_the_preview_and_plants_stay_where_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut editor = editor(dir.path());
    let asset = create(&mut editor, &ctx);
    let terrain = editor.selection.iter().next().unwrap().clone();
    editor.command(Action::CreateFoliage);
    assert_eq!(editor.error, None);
    let plants = editor.selection.iter().next().unwrap().clone();
    editor.command(Action::CreateRoad);
    assert_eq!(editor.error, None);
    let road = editor.selection.iter().next().unwrap().clone();
    let top = |editor: &ComponentWorkspace| {
        let objects = &editor.session.scene().objects;
        let row = objects.iter().position(|object| object.id == road).unwrap();
        let made = editor.preview.as_ref().unwrap().path_mesh(row).unwrap();
        let heights = made.mesh.vertices.iter().map(|vertex| vertex.position[1]);
        heights.fold(f32::MIN, f32::max)
    };
    let level = top(&editor);
    let foliage = |editor: &ComponentWorkspace| {
        let scene = editor.session.scene();
        let object = scene.objects.iter().find(|object| object.id == plants);
        let parts = &object.unwrap().components;
        parts
            .iter()
            .find(|part| matches!(part.kind, Component::Foliage(_)))
            .unwrap()
            .clone()
    };
    let group = foliage(&editor).id;
    let brush = rot_scene::foliage::Brush {
        mode: rot_scene::foliage::BrushMode::Paint,
        center: [0.0, 0.0],
        radius: 10.0,
        count: 20,
        seed: 1,
    };
    let revisions = (
        editor.session.revision(),
        editor.assets.as_ref().unwrap().revision(),
    );
    let (changed, count) = editor
        .stamp_foliage(&plants, &group, brush, revisions.0, revisions.1)
        .unwrap();
    assert!(changed && count > 0);
    let planted = foliage(&editor);
    editor.select(Some(terrain));
    editor.command(Action::ShapeTerrain);
    show(&mut editor, &ctx);
    let raised = top(&editor);
    assert!(raised > level + 0.5, "{raised} from {level}");
    editor.close_terrain_shape();
    assert!((top(&editor) - level).abs() < 1e-3, "back on level ground");

    editor.command(Action::ShapeTerrain);
    write(&mut editor, &ctx, &asset);
    assert!((top(&editor) - raised).abs() < 1e-3);
    assert_eq!(foliage(&editor), planted);
}

#[test]
fn work_is_stopped_by_a_closed_window_and_by_a_closed_project() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, _) = opened(dir.path(), &ctx);
    let file = dir.path().join(FILE);
    let before = std::fs::read(&file).unwrap();
    show(&mut editor, &ctx);
    let running = |editor: &mut ComponentWorkspace, seed| {
        let settings = settings(editor);
        settings.kind = Kind::Erosion;
        settings.passes = MAX_TERRAIN_EROSION_PASSES;
        settings.erosion.seed = seed;
        wait(editor, &ctx, "the work never began", |editor| {
            let work = &editor.terrain_shape.open.as_ref().unwrap().work;
            work.as_ref()
                .is_some_and(|work| work.input.settings.kind == Kind::Erosion)
        });
        let open = editor.terrain_shape.open.as_ref().unwrap();
        let work = open.work.as_ref().unwrap();
        assert!(open.ready(Some(&work.input)).is_none(), "not done yet");
        Arc::downgrade(&work.progress)
    };
    let ended = |progress: std::sync::Weak<AtomicU32>| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while progress.upgrade().is_some() {
            assert!(Instant::now() < deadline, "the thread went on");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let progress = running(&mut editor, 1);
    editor.close_terrain_shape();
    ended(progress);
    editor.command(Action::ShapeTerrain);
    let progress = running(&mut editor, 2);
    drop(editor);
    ended(progress);
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn a_file_changed_elsewhere_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    let file = dir.path().join(FILE);
    let steps = editor.session.history_position();
    show(&mut editor, &ctx);
    let mut other = Terrain::parse(&std::fs::read(&file).unwrap()).unwrap();
    other.heights[0] = 0;
    let bytes = other.to_bytes().unwrap();

    // Another program writes between the last look at the file and Apply.
    let wanted = editor.update_terrain_shape(&ctx);
    std::fs::write(&file, &bytes).unwrap();
    editor.apply_terrain_shape(wanted.as_ref());
    assert!(editor.terrain_shape.applying());
    assert!(!editor.can_open_prefab_stage(), "Apply is on its way");
    let settled = |editor: &ComponentWorkspace| editor.asset_import.is_none();
    wait(&mut editor, &ctx, "Apply never answered", settled);
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert_eq!(editor.session.history_position(), steps);
    assert!(editor.terrain_shape.open.is_some(), "the window says why");

    // The preview is made again from the new ground, and then applies.
    let reread = |editor: &ComponentWorkspace| {
        let open = editor.terrain_shape.open.as_ref().unwrap();
        previewed(editor) && open.read.as_ref().is_some_and(|(_, read)| **read == *bytes)
    };
    wait(&mut editor, &ctx, "the new ground was never read", reread);
    write(&mut editor, &ctx, &asset);
    assert_eq!(editor.session.history_position().0, steps.0 + 1);

    // The file goes away: the window goes with it and writes nothing.
    editor.command(Action::ShapeTerrain);
    show(&mut editor, &ctx);
    std::fs::remove_file(&file).unwrap();
    wait(&mut editor, &ctx, "the window stayed", |editor| {
        let open = editor.terrain_shape.open.as_ref();
        open.is_none_or(|open| open.error.is_some() && open.made.is_none())
    });
    assert!(!file.exists());
}

#[test]
fn the_newest_settings_win_and_other_tools_put_the_window_away() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    show(&mut editor, &ctx);
    settings(&mut editor).kind = Kind::Erosion;
    settings(&mut editor).passes = MAX_TERRAIN_EROSION_PASSES;
    editor.update_terrain_shape(&ctx);
    for seed in 2..6 {
        settings(&mut editor).kind = Kind::Noise;
        settings(&mut editor).noise.seed = seed;
        editor.update_terrain_shape(&ctx);
    }
    show(&mut editor, &ctx);
    let open = editor.terrain_shape.open.as_ref().unwrap();
    let (input, _) = open.made.as_ref().unwrap();
    assert_eq!(input.settings.noise.seed, 5);

    // The brush reads the file, so it and the preview do not mix.
    editor.toggle_terrain_tool();
    assert!(editor.terrain_tool.active(), "{:?}", editor.error);
    assert!(editor.terrain_shape.open.is_none() && imported(&editor, &asset));
    // Either one keeps the collider's outline off the ground it works on.
    let ground = editor.selection.iter().next().cloned();
    assert_eq!(editor.terrain_being_shaped(), ground.as_deref());
    editor.command(Action::ShapeTerrain);
    assert!(!editor.terrain_tool.active());
    assert_eq!(editor.terrain_being_shaped(), ground.as_deref());
    show(&mut editor, &ctx);
    // So does deleting the object.
    editor.command(Action::Delete);
    editor.update_terrain_shape(&ctx);
    assert!(editor.terrain_shape.open.is_none());
    assert_eq!(editor.terrain_being_shaped(), None);
}

#[test]
fn an_image_that_cannot_be_a_stamp_says_so_in_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, _) = opened(dir.path(), &ctx);
    std::fs::write(dir.path().join("Assets/Broken.png"), b"not a picture").unwrap();
    show(&mut editor, &ctx);
    let choose = settings(&mut editor);
    choose.kind = Kind::Stamp;
    choose.picture = Choice::Image("Assets/Broken.png".into());
    wait(&mut editor, &ctx, "nothing was said", |editor| {
        let open = editor.terrain_shape.open.as_ref().unwrap();
        open.picture_error.is_some()
    });
    let wanted = editor.update_terrain_shape(&ctx);
    assert!(wanted.is_none());
    let open = editor.terrain_shape.open.as_ref().unwrap();
    assert!(open.ready(wanted.as_ref()).is_none(), "nothing to apply");
    settings(&mut editor).picture = Choice::Shipped(Shipped::Ridge);
    show(&mut editor, &ctx);
    let open = editor.terrain_shape.open.as_ref().unwrap();
    assert_eq!(open.picture_error, None);
}

#[test]
fn every_kind_of_shape_fits_a_small_window() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    let (mut editor, _) = opened(dir.path(), &ctx);
    show(&mut editor, &ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0));
    for kind in [Kind::Noise, Kind::Stamp, Kind::Erosion, Kind::Paint] {
        settings(&mut editor).kind = kind;
        settings(&mut editor).paint = true;
        settings(&mut editor).passes = 1;
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                editor.show_terrain_shape(&ctx);
            });
            output.textures_delta.clear();
        }
        let window = egui::Id::unique("shape_terrain");
        let area = ctx
            .memory(|memory| memory.area_rect(window))
            .expect("the window is drawn");
        assert!(screen.contains_rect(area), "{kind:?}: {area:?}");
        assert!(area.width() < 360.0, "{kind:?}: {area:?}");
    }
}

#[test]
fn play_puts_the_window_away_and_a_renamed_file_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    show(&mut editor, &ctx);
    let assets = dir.path().join("Assets");
    for end in ["terrain", "terrain.rotmeta"] {
        std::fs::rename(
            assets.join(format!("Terrain.{end}")),
            assets.join(format!("Moor.{end}")),
        )
        .unwrap();
    }
    wait(&mut editor, &ctx, "the new name never came", |editor| {
        let open = editor.terrain_shape.open.as_ref().unwrap();
        open.source == Path::new("Assets/Moor.terrain") && previewed(editor)
    });
    write(&mut editor, &ctx, &asset);
    let written = std::fs::read(assets.join("Moor.terrain")).unwrap();
    assert!(!assets.join("Terrain.terrain").exists());

    editor.command(Action::ShapeTerrain);
    settings(&mut editor).noise.seed += 1;
    show(&mut editor, &ctx);
    let frame = |editor: &mut ComponentWorkspace| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(2));
    };
    let play = |editor: &mut ComponentWorkspace, playing: bool| {
        editor.command(Action::Play);
        let deadline = Instant::now() + Duration::from_secs(60);
        while editor.runtime.in_play_mode() != playing {
            assert!(Instant::now() < deadline, "{}", editor.runtime.status);
            frame(editor);
        }
        frame(editor);
    };
    frame(&mut editor);
    assert!(editor.terrain_shape.open.is_some() && !imported(&editor, &asset));
    play(&mut editor, true);
    assert!(editor.terrain_shape.open.is_none() && imported(&editor, &asset));
    editor.command(Action::ShapeTerrain);
    assert!(editor.terrain_shape.open.is_none(), "not during Play");
    play(&mut editor, false);
    assert_eq!(std::fs::read(assets.join("Moor.terrain")).unwrap(), written);
}

/// The written file's snapshot can come before the asset worker's answer.
#[test]
fn the_imported_mesh_is_shown_when_its_snapshot_comes_before_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut editor, asset) = opened(dir.path(), &ctx);
    let old = editor.imported_mesh(&asset).unwrap();
    apply(&mut editor, &ctx);
    assert!(editor.terrain_shape.applying());
    // Only snapshots are taken in, never the answer.
    let deadline = Instant::now() + Duration::from_secs(60);
    while Arc::ptr_eq(&old, &editor.imported_mesh(&asset).unwrap()) {
        assert!(Instant::now() < deadline, "the written file never came");
        editor.poll_assets(&ctx);
        editor.update_terrain_shape(&ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!imported(&editor, &asset), "the preview stays until then");
    wait(&mut editor, &ctx, "Apply never landed", |editor| {
        editor.terrain_shape.open.is_none()
    });
    assert!(imported(&editor, &asset));
}
