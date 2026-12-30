//! Several Scene views (P5B-298): each is drawn by the dock test rig, with
//! pointer and key events as egui gets them. No test opens a window.
use super::dock_popout_tests::{
    cube_and_floor, install, key, settle_windows, viewport_id_of, Windows,
};
use super::tests::{button, pane_rect, Rig};
use super::*;
use rot_render::{CameraState, ShadingMode, ViewKey};
use std::cell::RefCell;
use std::rc::Rc;

const SIZE: egui::Vec2 = egui::vec2(1920.0, 1200.0);

fn frame(rig: &mut Rig, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
    rig.frame_at(editor, SIZE, true, events);
}

fn settle(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    for _ in 0..3 {
        frame(rig, editor, vec![]);
    }
}

/// The cube and the floor in Four Views.
fn four() -> (Rig, ComponentWorkspace) {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    settle(&mut rig, &mut editor);
    editor.command(Action::FourViews);
    settle(&mut rig, &mut editor);
    (rig, editor)
}

fn camera(editor: &ComponentWorkspace, pane: Pane) -> CameraState {
    editor.slot_camera(pane.scene_view().unwrap()).unwrap()
}

/// Where `world` shows in `pane`, through that view's own camera.
fn on_screen(editor: &ComponentWorkspace, pane: Pane, world: [f32; 3]) -> egui::Pos2 {
    let rect = pane_rect(editor, pane);
    let (view, projection) = camera(editor, pane)
        .matrices(rect.width() / rect.height())
        .unwrap();
    let clip = glam::Mat4::from_cols_array_2d(&projection)
        * glam::Mat4::from_cols_array_2d(&view)
        * glam::Vec4::new(world[0], world[1], world[2], 1.0);
    let ndc = clip.truncate() / clip.w;
    egui::pos2(
        rect.center().x + ndc.x * rect.width() / 2.0,
        rect.center().y - ndc.y * rect.height() / 2.0,
    )
}

fn moved(at: egui::Pos2) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(at)]
}

fn click(rig: &mut Rig, editor: &mut ComponentWorkspace, at: egui::Pos2) {
    frame(rig, editor, moved(at));
    frame(rig, editor, vec![button(at, true)]);
    frame(rig, editor, vec![button(at, false)]);
    frame(rig, editor, vec![]);
}

fn wheel(at: egui::Pos2) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(at),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        },
    ]
}

/// A clear spot near a view's bottom edge: no object, control or handle.
fn clear_spot(editor: &ComponentWorkspace, pane: Pane) -> egui::Pos2 {
    pane_rect(editor, pane).center_bottom() - egui::vec2(0.0, 14.0)
}

fn cube(editor: &ComponentWorkspace) -> [f32; 3] {
    editor.session.scene().objects[0].transform.translation
}

/// Select the cube, choose Move and press the X arrow in `pane`. Returns the
/// grip and the direction of X on screen.
fn grab(rig: &mut Rig, editor: &mut ComponentWorkspace, pane: Pane) -> (egui::Pos2, egui::Vec2) {
    editor.select(Some("cube".into()));
    editor.command(Action::Move);
    settle(rig, editor);
    let center = on_screen(editor, pane, cube(editor));
    let along = (on_screen(editor, pane, [1.0, 0.0, 0.0]) - center).normalized();
    let grip = center + along * 45.0;
    frame(rig, editor, moved(grip));
    frame(rig, editor, vec![button(grip, true)]);
    frame(rig, editor, moved(grip + along * 10.0));
    assert!(
        editor.viewport_edit_active(),
        "the arrow in {pane:?} is held"
    );
    (grip, along)
}

#[test]
fn one_scene_view_draws_as_before() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    settle(&mut rig, &mut editor);
    assert_eq!(editor.live_views, [ViewKey::Scene]);
    assert!(
        !editor.view.navigation.keep_still,
        "always drawn, as before"
    );
    assert!(!editor.views.several());
    assert_eq!(editor.view.navigation.view_key, ViewKey::Scene);
}

#[test]
fn four_views_shows_top_front_and_right_around_the_first_view_and_ends_again() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    settle(&mut rig, &mut editor);
    let first = editor.view.navigation.camera.unwrap();
    let before = pane_rect(&editor, Pane::Scene);
    let revision = editor.session.revision();

    editor.command(Action::FourViews);
    settle(&mut rig, &mut editor);
    assert!(editor.four_views());
    assert_eq!(editor.live_views.len(), 4, "{:?}", editor.live_views);
    let [scene, top, front, side] = Pane::SCENES.map(|pane| pane_rect(&editor, pane));
    assert!(top.right() < scene.left() && front.right() < side.left());
    assert!(top.bottom() < front.top() && scene.bottom() < side.top());
    for rect in [scene, top, front, side] {
        assert!(
            before.expand(2.0).contains_rect(rect),
            "{rect:?} {before:?}"
        );
    }
    assert_eq!(camera(&editor, Pane::Scene), first, "the first view stays");
    let quarter = std::f32::consts::FRAC_PI_2;
    for (pane, yaw, pitch) in [
        (Pane::Scene2, 0.0, quarter),
        (Pane::Scene3, 0.0, 0.0),
        (Pane::Scene4, quarter, 0.0),
    ] {
        let camera = camera(&editor, pane);
        assert_eq!((camera.yaw, camera.pitch), (yaw, pitch), "{pane:?}");
        assert!(camera.orthographic);
        assert_eq!(camera.target, first.target, "{pane:?} looks at the same");
        assert_eq!(camera.distance, first.distance);
    }
    assert_eq!(editor.scene_key(), ViewKey::Scene, "the first is in use");

    editor.command(Action::FourViews);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.live_views, [ViewKey::Scene]);
    assert!(!editor.views.several(), "the closed views hold nothing");
    let after = pane_rect(&editor, Pane::Scene);
    assert!(
        (after.min - before.min).length() < 2.0 && (after.max - before.max).length() < 2.0,
        "the room is back: {after:?} {before:?}"
    );
    assert_eq!(camera(&editor, Pane::Scene), first);
    assert_eq!(editor.session.revision(), revision, "nothing is an edit");
    assert_eq!(editor.error, None);
}

#[test]
fn add_scene_view_opens_up_to_four_and_a_closed_tab_is_gone() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    settle(&mut rig, &mut editor);
    for open in 2..=4 {
        editor.command(Action::AddSceneView);
        settle(&mut rig, &mut editor);
        assert_eq!(editor.live_views.len(), open);
        assert_eq!(editor.error, None);
    }
    editor.command(Action::AddSceneView);
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::SceneViewLimit.plain()),
        "a fifth says why not"
    );
    // The tab's close button asks this way.
    let tile = tile_of(editor.dock.as_ref().unwrap(), Pane::Scene3).unwrap();
    editor.closing_tabs.push(tile);
    settle(&mut rig, &mut editor);
    assert!(!editor.view_docked(2));
    assert_eq!(editor.live_views.len(), 3);
    assert!(editor.slot_camera(2).is_none(), "its state is dropped");
    // The next one takes the free number.
    editor.command(Action::AddSceneView);
    settle(&mut rig, &mut editor);
    assert!(editor.view_docked(2));
}

#[test]
fn each_view_has_its_own_camera_draw_mode_and_switches() {
    let (mut rig, mut editor) = four();
    let before = Pane::SCENES.map(|pane| camera(&editor, pane));
    let at = clear_spot(&editor, Pane::Scene2);
    for _ in 0..3 {
        frame(&mut rig, &mut editor, wheel(at));
    }
    settle(&mut rig, &mut editor);
    let after = Pane::SCENES.map(|pane| camera(&editor, pane));
    assert_ne!(after[1], before[1], "the wheel zooms the view under it");
    assert_eq!(
        [after[0], after[2], after[3]],
        [before[0], before[2], before[3]]
    );
    assert_eq!(editor.scene_key(), ViewKey::Scene2, "and it is in use");

    // A menu command changes the view in use alone.
    editor.command(Action::ShadingWireframe);
    editor.view.navigation.show_colliders = true;
    editor.view.navigation.flat_view = true;
    settle(&mut rig, &mut editor);
    let modes: Vec<_> = editor
        .open_navigations()
        .map(|(slot, view)| (slot, view.shading_mode, view.show_colliders, view.flat_view))
        .collect();
    assert_eq!(modes.len(), 4);
    for (slot, shading, colliders, flat) in modes {
        let used = slot == 1;
        assert_eq!(shading == ShadingMode::Wireframe, used, "view {slot}");
        assert_eq!((colliders, flat), (used, used), "view {slot}");
    }
    assert!(!editor.workspace.prefs.scene_2d, "the first view's setting");
    editor.view.navigation.flat_view = false;
    editor.command(Action::Projection);
    settle(&mut rig, &mut editor);
    assert!(!camera(&editor, Pane::Scene2).orthographic);
    assert!(camera(&editor, Pane::Scene3).orthographic);
}

#[test]
fn only_the_views_nobody_uses_may_keep_an_image() {
    let (mut rig, mut editor) = four();
    let at = clear_spot(&editor, Pane::Scene4);
    click(&mut rig, &mut editor, at);
    let still: Vec<_> = editor
        .open_navigations()
        .map(|(slot, view)| (slot, view.keep_still))
        .collect();
    for (slot, still) in still {
        assert_eq!(still, slot != 3, "view {slot}");
    }
}

#[test]
fn a_click_in_another_view_picks_through_its_own_camera() {
    let (mut rig, mut editor) = four();
    for pane in [Pane::Scene2, Pane::Scene3, Pane::Scene4, Pane::Scene] {
        for (world, id) in [([0.0, 0.0, 0.0], "cube"), ([4.0, -1.0, 4.0], "floor")] {
            editor.select(None);
            let at = on_screen(&editor, pane, world);
            assert!(pane_rect(&editor, pane).contains(at), "{pane:?} {at:?}");
            click(&mut rig, &mut editor, at);
            assert_eq!(
                editor.selection,
                HashSet::from([id.to_owned()]),
                "{pane:?}: the selection is one for all"
            );
            assert_eq!(Some(editor.views.used), pane.scene_view());
        }
    }
}

#[test]
fn a_box_in_another_view_selects_what_it_covers_there() {
    let (mut rig, mut editor) = four();
    editor.select(None);
    // From the front, a box around the cube alone starts beside it.
    let corner = on_screen(&editor, Pane::Scene3, [-1.2, 1.4, 0.0]);
    let end = on_screen(&editor, Pane::Scene3, [1.2, -0.7, 0.0]);
    frame(&mut rig, &mut editor, moved(corner));
    frame(&mut rig, &mut editor, vec![button(corner, true)]);
    for step in 1..=4 {
        let at = corner + (end - corner) * (step as f32 / 4.0);
        frame(&mut rig, &mut editor, moved(at));
    }
    frame(&mut rig, &mut editor, vec![button(end, false)]);
    frame(&mut rig, &mut editor, vec![]);
    assert!(editor.selection.contains("cube"), "{:?}", editor.selection);
}

#[test]
fn a_gizmo_drag_in_another_view_is_one_undo_step_and_ends_where_it_began() {
    for pane in [Pane::Scene2, Pane::Scene3, Pane::Scene] {
        let (mut rig, mut editor) = four();
        let before = editor.session.scene().clone();
        let cameras = Pane::SCENES.map(|pane| camera(&editor, pane));
        let (history, _) = editor.session.history_position();
        let (grip, along) = grab(&mut rig, &mut editor, pane);
        assert_eq!(Some(editor.views.used), pane.scene_view());
        // The pointer leaves for a view on the other side and comes back.
        let other = if pane == Pane::Scene {
            Pane::Scene2
        } else {
            Pane::Scene
        };
        let there = pane_rect(&editor, other).center();
        frame(&mut rig, &mut editor, moved(there));
        assert!(editor.viewport_edit_active(), "{pane:?} still drags");
        assert!(editor.selection.contains("cube"));
        let end = grip + along * 40.0;
        frame(&mut rig, &mut editor, moved(end));
        frame(&mut rig, &mut editor, vec![button(end, false)]);
        settle(&mut rig, &mut editor);
        let at = cube(&editor);
        assert!(at[0] > 0.1, "{pane:?} moved along X: {at:?}");
        assert!(at[1].abs() < 1e-4 && at[2].abs() < 1e-4, "{at:?}");
        assert_eq!(editor.session.history_position().0, history + 1);
        assert_eq!(
            Pane::SCENES.map(|pane| camera(&editor, pane)),
            cameras,
            "no camera moved"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before);
    }
}

#[test]
fn a_shortcut_acts_in_the_view_under_the_pointer() {
    let (mut rig, mut editor) = four();
    editor.select(Some("cube".into()));
    let before = Pane::SCENES.map(|pane| camera(&editor, pane));
    let at = clear_spot(&editor, Pane::Scene3);
    frame(&mut rig, &mut editor, moved(at));
    // Frame Selected.
    frame(
        &mut rig,
        &mut editor,
        key(egui::Key::F, egui::Modifiers::NONE),
    );
    settle(&mut rig, &mut editor);
    let after = Pane::SCENES.map(|pane| camera(&editor, pane));
    assert_ne!(after[2], before[2], "the view under the pointer frames it");
    assert_eq!(
        [after[0], after[1], after[3]],
        [before[0], before[1], before[3]]
    );
    // Top, with the pointer in the first view.
    let at = clear_spot(&editor, Pane::Scene);
    frame(&mut rig, &mut editor, moved(at));
    frame(
        &mut rig,
        &mut editor,
        key(egui::Key::Num7, egui::Modifiers::NONE),
    );
    settle(&mut rig, &mut editor);
    assert!(camera(&editor, Pane::Scene).orthographic, "Top is flat");
    assert_eq!(camera(&editor, Pane::Scene3), after[2]);
    // Away from every view, the last one used.
    let hierarchy = pane_rect(&editor, Pane::Hierarchy).center_bottom() - egui::vec2(0.0, 8.0);
    frame(&mut rig, &mut editor, moved(hierarchy));
    frame(&mut rig, &mut editor, vec![]);
    assert_eq!(editor.views.pointer_in, None);
    assert_eq!(editor.scene_key(), ViewKey::Scene);
}

#[test]
fn measure_reads_points_in_any_view() {
    let (mut rig, mut editor) = four();
    editor.select(None);
    editor.command(Action::Measure);
    let from = on_screen(&editor, Pane::Scene2, [4.0, 0.0, 4.0]);
    click(&mut rig, &mut editor, from);
    let to = on_screen(&editor, Pane::Scene2, [-4.0, 0.0, 4.0]);
    click(&mut rig, &mut editor, to);
    let points = editor.measure.points().to_vec();
    assert_eq!(points.len(), 2, "both clicks landed in the Top view");
    assert!(
        (points[0].distance(points[1]) - 8.0).abs() < 0.1,
        "{points:?}"
    );
    assert!(editor.selection.is_empty(), "the clicks select nothing");
}

#[test]
fn a_tile_brush_paints_in_another_view() {
    use rot_scene::component_scene::Component;
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    editor.command(Action::CreateTilemap);
    settle(&mut rig, &mut editor);
    editor.command(Action::FourViews);
    settle(&mut rig, &mut editor);
    editor.command(Action::PaintTiles);
    assert!(editor.can_paint_tiles());
    let map = editor.session.scene().objects.last().unwrap().clone();
    let revision = editor.session.revision();
    // The map faces the Front view; its middle is inside the grid.
    let [x, y, z] = map.transform.translation;
    let at = on_screen(&editor, Pane::Scene3, [x + 0.3, y + 0.3, z]);
    frame(&mut rig, &mut editor, moved(at));
    frame(&mut rig, &mut editor, vec![button(at, true)]);
    assert!(editor.viewport_edit_active(), "a stroke is held");
    frame(&mut rig, &mut editor, vec![button(at, false)]);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.session.revision(), revision + 1, "one edit");
    let Component::Tilemap(tilemap) =
        &editor.session.scene().objects.last().unwrap().components[0].kind
    else {
        panic!("a Tilemap")
    };
    assert_eq!(
        tilemap.layers[0]
            .cells
            .as_slice()
            .iter()
            .filter(|cell| **cell != 0)
            .count(),
        1
    );
}

#[test]
fn an_asset_dropped_on_another_view_lands_under_the_pointer_there() {
    let mut rig = Rig::new();
    std::fs::create_dir_all(rig.dir.path().join("Assets")).unwrap();
    std::fs::write(
        rig.dir.path().join("Assets/Crate.obj"),
        "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0 0 0.5\nv 0 1 0\nf 1 2 3\nf 1 2 4\nf 2 3 4\nf 3 1 4\n",
    )
    .unwrap();
    let mut editor = rig.editor_with(cube_and_floor());
    let (store, diagnostics) = rot_assets::AssetStore::open_project(rig.dir.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let id = store.infos().next().unwrap().id.clone();
    editor.meshes = store.mesh_snapshots();
    editor.assets = Some(store);
    editor.refresh();
    settle(&mut rig, &mut editor);
    editor.command(Action::FourViews);
    settle(&mut rig, &mut editor);
    let count = editor.session.scene().objects.len();

    let at = on_screen(&editor, Pane::Scene2, [3.0, -0.9, 4.0]);
    let drag = AssetDrag::for_test(&id, editor.assets.as_ref().unwrap(), false);
    egui::DragAndDrop::set_payload(&rig.ctx, drag);
    frame(&mut rig, &mut editor, moved(at));
    frame(&mut rig, &mut editor, vec![button(at, false)]);
    settle(&mut rig, &mut editor);
    let objects = &editor.session.scene().objects;
    assert_eq!(objects.len(), count + 1, "placed once");
    let placed = objects.last().unwrap().transform.translation;
    assert!(
        (placed[0] - 3.0).abs() < 0.1 && (placed[2] - 4.0).abs() < 0.1,
        "{placed:?}"
    );
}

/// Close, pop out or cover the view a drag is in: the drag ends without an
/// edit and the next press works.
#[test]
fn a_drag_whose_view_closes_or_pops_out_ends_without_an_edit() {
    for change in ["close", "pop out", "four views off", "maximize another"] {
        let mut rig = Rig::new();
        let mut editor = rig.editor_with(cube_and_floor());
        let windows = install(&rig.ctx);
        settle(&mut rig, &mut editor);
        editor.command(Action::FourViews);
        settle(&mut rig, &mut editor);
        let revision = editor.session.revision();
        let (grip, along) = grab(&mut rig, &mut editor, Pane::Scene2);
        match change {
            "close" => editor.hide_pane(Pane::Scene2),
            "pop out" => editor.pop_out(Pane::Scene2),
            "four views off" => editor.toggle_four_views(),
            _ => editor.maximize_pane(Pane::Scene3),
        }
        let end = grip + along * 40.0;
        frame(&mut rig, &mut editor, moved(end));
        assert!(!editor.viewport_edit_active(), "{change}");
        frame(&mut rig, &mut editor, vec![button(end, false)]);
        settle(&mut rig, &mut editor);
        assert_eq!(editor.session.revision(), revision, "{change}: no edit");
        assert_eq!(cube(&editor), [0.0; 3], "{change}");
        if change == "maximize another" {
            editor.restore_pane();
        }
        settle(&mut rig, &mut editor);
        // The next drag is whole.
        let pane = if editor.view_docked(2) {
            Pane::Scene3
        } else {
            Pane::Scene
        };
        let (grip, along) = grab(&mut rig, &mut editor, pane);
        frame(&mut rig, &mut editor, moved(grip + along * 40.0));
        frame(
            &mut rig,
            &mut editor,
            vec![button(grip + along * 40.0, false)],
        );
        settle(&mut rig, &mut editor);
        assert_eq!(editor.session.revision(), revision + 1, "{change}");
        drop(windows);
    }
}

fn in_window(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    pane: Pane,
    events: Vec<egui::Event>,
) {
    windows.borrow_mut().send(viewport_id_of(pane), events);
    settle_windows_once(rig, editor);
}

fn settle_windows_once(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    frame(rig, editor, vec![]);
}

#[test]
fn a_second_view_works_in_its_own_window_and_docks_back() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    editor.command(Action::AddSceneView);
    settle(&mut rig, &mut editor);
    editor.pop_out(Pane::Scene2);
    settle(&mut rig, &mut editor);
    assert!(editor.popped.contains(Pane::Scene2));
    assert!(editor.live_views.contains(&ViewKey::Scene2), "still drawn");
    windows
        .borrow_mut()
        .focus_window(viewport_id_of(Pane::Scene2));

    // The window's own rectangle, from the view in use there.
    let anywhere = egui::pos2(200.0, 500.0);
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        moved(anywhere),
    );
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        vec![button(anywhere, true)],
    );
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        vec![button(anywhere, false)],
    );
    settle_windows_once(&mut rig, &mut editor);
    assert_eq!(editor.scene_key(), ViewKey::Scene2);
    let rect = editor.test_view_rect(ViewKey::Scene).unwrap();
    editor.select(None);
    let (view, projection) = camera(&editor, Pane::Scene2)
        .matrices(rect.width() / rect.height())
        .unwrap();
    let clip = glam::Mat4::from_cols_array_2d(&projection)
        * glam::Mat4::from_cols_array_2d(&view)
        * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
    let ndc = clip.truncate() / clip.w;
    let at = egui::pos2(
        rect.center().x + ndc.x * rect.width() / 2.0,
        rect.center().y - ndc.y * rect.height() / 2.0,
    );
    in_window(&mut rig, &mut editor, &windows, Pane::Scene2, moved(at));
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        vec![button(at, true)],
    );
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        vec![button(at, false)],
    );
    settle_windows_once(&mut rig, &mut editor);
    assert_eq!(editor.selection, HashSet::from(["cube".to_owned()]));

    // A shortcut in the window acts in its view.
    let before = Pane::SCENES[..2]
        .iter()
        .map(|pane| camera(&editor, *pane))
        .collect::<Vec<_>>();
    in_window(
        &mut rig,
        &mut editor,
        &windows,
        Pane::Scene2,
        key(egui::Key::Num1, egui::Modifiers::NONE),
    );
    settle(&mut rig, &mut editor);
    assert_eq!(camera(&editor, Pane::Scene), before[0]);
    assert_ne!(camera(&editor, Pane::Scene2), before[1]);

    let kept = camera(&editor, Pane::Scene2);
    windows
        .borrow_mut()
        .close_window(viewport_id_of(Pane::Scene2));
    settle(&mut rig, &mut editor);
    assert!(!editor.popped.contains(Pane::Scene2));
    assert!(editor.pane_drawn(Pane::Scene2), "docked again");
    assert_eq!(camera(&editor, Pane::Scene2), kept);
}

fn layout(rig: &Rig) -> serde_json::Value {
    let bytes = std::fs::read(rig.dir.path().join("layout.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn layouts_keep_the_views_beside_what_an_older_editor_reads() {
    let (mut rig, mut editor) = four();
    editor.save_named_layout("Quad").unwrap();
    editor.pop_out(Pane::Scene4);
    settle(&mut rig, &mut editor);
    editor.write_layout();
    let mut file = layout(&rig);
    // What today's editor reads has the panes it knows and no other.
    let known = serde_json::json!([file["layouts"], file["custom"], file["popped"]]);
    assert!(!known.to_string().contains("Scene2"), "{known}");
    assert!(!known.to_string().contains("Scene4"));
    for tree in [&file["layouts"]["default"], &file["custom"][0]["tree"]] {
        let tree: Tree<Pane> = serde_json::from_value(tree.clone()).unwrap();
        assert!(complete(&tree));
        assert!(view_visible(&tree, Pane::Scene), "the Scene view is there");
    }

    let path = rig.dir.path().join("layout.json");
    let (saved, warning) = load_layouts(Some(&path));
    assert_eq!(warning, None);
    for pane in Pane::SCENES {
        assert!(tile_of(&saved.default, pane).is_some(), "{pane:?}");
        assert!(tile_of(&saved.custom[0].tree, pane).is_some(), "{pane:?}");
        assert_eq!(
            tile_of(&saved.side_by_side, pane).is_some(),
            pane == Pane::Scene
        );
    }
    assert_eq!(saved.popped.len(), 1);
    assert_eq!(saved.popped[0].pane, Pane::Scene4);

    // An older editor drops the key it does not know: one view, no warning.
    file.as_object_mut().unwrap().remove("views");
    std::fs::write(&path, file.to_string()).unwrap();
    let (saved, warning) = load_layouts(Some(&path));
    assert_eq!(warning, None);
    assert!(tile_of(&saved.default, Pane::Scene2).is_none());
    assert!(saved.popped.is_empty());

    // Damaged views leave the layout with one.
    file["views"] = serde_json::json!({"layouts": {"default": 7}, "popped": "x", "custom": {}});
    std::fs::write(&path, file.to_string()).unwrap();
    let (saved, warning) = load_layouts(Some(&path));
    assert_eq!(warning, None);
    assert!(complete(&saved.default));
}

#[test]
fn a_layout_with_one_view_is_written_as_before() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    settle(&mut rig, &mut editor);
    editor.write_layout();
    let file = layout(&rig);
    let mut keys: Vec<_> = file.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["active", "format", "layouts", "version"]);
    let tree = serde_json::to_value(editor.dock.as_ref().unwrap()).unwrap();
    assert_eq!(file["layouts"]["default"], tree);
}

#[test]
fn a_restart_and_the_other_layout_keep_the_views() {
    let (mut rig, mut editor) = four();
    let at = clear_spot(&editor, Pane::Scene2);
    for _ in 0..3 {
        frame(&mut rig, &mut editor, wheel(at));
    }
    settle(&mut rig, &mut editor);
    let cameras = Pane::SCENES.map(|pane| camera(&editor, pane));
    editor.write_layout();
    let path = editor.path.clone();
    let workspace = editor.take_workspace();
    drop(editor);

    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(workspace);
    settle(&mut rig, &mut editor);
    assert!(editor.four_views());
    assert_eq!(
        Pane::SCENES.map(|pane| camera(&editor, pane)),
        cameras,
        "each view looks where it did"
    );

    // Side by Side has its own arrangement: one view, and back to four.
    editor.command(Action::LayoutSideBySide);
    settle(&mut rig, &mut editor);
    assert!(!editor.extra_view_docked());
    assert_eq!(editor.live_views, [ViewKey::Scene]);
    editor.command(Action::LayoutDefault);
    settle(&mut rig, &mut editor);
    assert!(editor.four_views());
    assert_eq!(Pane::SCENES.map(|pane| camera(&editor, pane)), cameras);
    editor.command(Action::ResetLayout);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.live_views, [ViewKey::Scene]);
}

#[test]
fn a_view_in_its_own_window_stays_through_the_other_layout() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    let _windows = install(&rig.ctx);
    settle(&mut rig, &mut editor);
    editor.command(Action::AddSceneView);
    settle(&mut rig, &mut editor);
    editor.pop_out(Pane::Scene2);
    editor.command(Action::LayoutSideBySide);
    settle(&mut rig, &mut editor);
    assert!(editor.popped.contains(Pane::Scene2));
    assert!(editor.live_views.contains(&ViewKey::Scene2));
    editor.dock_in(Pane::Scene2);
    settle(&mut rig, &mut editor);
    assert!(editor.pane_drawn(Pane::Scene2), "it has a place here too");
}

#[test]
fn agents_and_play_from_scene_view_use_the_view_last_used() {
    let (mut rig, mut editor) = four();
    for pane in [Pane::Scene4, Pane::Scene2] {
        let at = clear_spot(&editor, pane);
        click(&mut rig, &mut editor, at);
        // The pointer goes away; the view stays the one in use.
        let away = pane_rect(&editor, Pane::Inspector).center();
        frame(&mut rig, &mut editor, moved(away));
        settle(&mut rig, &mut editor);
        let captured = editor.test_view_rect(ViewKey::Scene).unwrap();
        let drawn = pane_rect(&editor, pane);
        // The picture is on whole pixels.
        assert!(
            captured.expand(1.0).contains_rect(drawn) && drawn.expand(1.0).contains_rect(captured),
            "a capture is of {pane:?}: {captured:?} {drawn:?}"
        );
        assert_eq!(editor.view.navigation.camera, Some(camera(&editor, pane)));
        editor.select(Some("cube".into()));
        let others: Vec<_> = Pane::SCENES
            .into_iter()
            .filter(|other| *other != pane)
            .map(|other| camera(&editor, other))
            .collect();
        editor.command(Action::Frame);
        settle(&mut rig, &mut editor);
        let after: Vec<_> = Pane::SCENES
            .into_iter()
            .filter(|other| *other != pane)
            .map(|other| camera(&editor, other))
            .collect();
        assert_eq!(others, after, "Frame Selected moves {pane:?} alone");
    }
    // The view in use closes: another that is shown takes its place.
    editor.hide_pane(Pane::Scene2);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.scene_key(), ViewKey::Scene);
    let captured = editor.test_view_rect(ViewKey::Scene).unwrap();
    let drawn = pane_rect(&editor, Pane::Scene);
    assert!(captured.expand(1.0).contains_rect(drawn));
}

#[test]
fn hidden_views_are_not_live_and_a_tab_choice_uses_its_view() {
    let (mut rig, mut editor) = four();
    // Scene 2 joins the first view's dock: one of the two is behind.
    let tree = editor.dock.as_mut().unwrap();
    let dock = tree
        .tiles
        .parent_of(tile_of(tree, Pane::Scene).unwrap())
        .unwrap();
    let tile = tile_of(tree, Pane::Scene2).unwrap();
    tree.move_tile_to_container(tile, dock, 9, false);
    activate_view(tree, Pane::Scene);
    settle(&mut rig, &mut editor);
    assert!(!editor.live_views.contains(&ViewKey::Scene2), "behind");
    assert_eq!(editor.live_views.len(), 3);
    editor.show_pane(Pane::Scene2, true);
    settle(&mut rig, &mut editor);
    assert!(editor.live_views.contains(&ViewKey::Scene2));
    assert!(!editor.live_views.contains(&ViewKey::Scene));
    assert_eq!(editor.scene_key(), ViewKey::Scene2, "chosen by its tab");
}

#[test]
fn the_views_have_names_and_the_commands_are_registered() {
    let (_rig, editor) = four();
    assert_eq!(
        Pane::SCENES.map(Pane::title),
        ["Scene", "Scene 2", "Scene 3", "Scene 4"]
    );
    // Both commands are registered, and unbound by default.
    for action in [Action::AddSceneView, Action::FourViews] {
        assert!(Action::ALL.contains(&action));
        assert_eq!(editor.workspace.shortcut_hint(action), "");
    }
}

/// The interface's own work for one, two and four views of 5,000 objects,
/// without a GPU; `several_views_frame_cost` in rot-render has the rest.
#[test]
#[ignore = "prints frame costs; run alone on a quiet machine"]
fn several_views_editor_cost() {
    for count in [1, 2, 4] {
        let mut rig = Rig::new();
        let mut editor = rig.editor_with(rot_render::benchmark::scene(5_000).unwrap());
        settle(&mut rig, &mut editor);
        if count > 1 {
            editor.command(if count == 2 {
                Action::AddSceneView
            } else {
                Action::FourViews
            });
        }
        settle(&mut rig, &mut editor);
        assert_eq!(editor.live_views.len(), count);
        for (what, moves) in [("nothing changes", false), ("an object moves", true)] {
            let mut times = Vec::new();
            for index in 0..60 {
                if moves {
                    let mut object = editor.session.scene().objects[2_550].clone();
                    object.transform.translation[1] = (index % 2) as f32;
                    let revision = editor.session.revision();
                    editor.session.put_object(revision, object).unwrap();
                    editor.refresh();
                }
                let start = std::time::Instant::now();
                frame(&mut rig, &mut editor, vec![]);
                if index >= 10 {
                    times.push(start.elapsed().as_secs_f64() * 1_000.0);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{count} views, {what}: median {:.1} ms, p95 {:.1} ms",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
            );
        }
    }
}
