//! Real paused worker and capture dispatch, synthetic thumbnail geometry.
//! No window, pixel readback, clipboard or external adapter.
use super::super::super::mcp::prefab_material_tests::guards;
use super::super::{Authority, Request, State};
use super::*;
use crate::workspace::{Action, Workspace};
use rot_render::ViewKey;
use std::time::{Duration, Instant};

fn step(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    let tick = editor.live_inspector_frame().map_or(0, |f| f.tick);
    editor.command(Action::Step);
    let start = Instant::now();
    loop {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
        if editor
            .live_inspector_frame()
            .is_some_and(|frame| frame.tick > tick)
            && !editor.runtime.play_transition_pending()
        {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no paused tick: {:?}",
            editor.error
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn paused_game_pick_resolves_the_exact_coat_and_expires_on_step() {
    let (dir, mut editor) = guards();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    editor.adopt_workspace(Workspace::at_for_test(dir.path().join("workspace.json")));
    step(&mut editor, &ctx);
    let frame = editor.live_inspector_frame().unwrap();
    let camera = frame
        .draw_frame
        .as_ref()
        .unwrap()
        .shaken_transform_camera()
        .unwrap();
    let lens = rot_render::transform_camera_projection(camera, 2.0).unwrap();
    let rect = egui::Rect::from_min_size(egui::pos2(20., 30.), egui::vec2(400., 200.));
    let view = View {
        rect,
        viewport_rect: rect,
        screen: rect,
        dpi: 1.,
        matrices: (lens.view, lens.projection),
        camera: None,
        player_content: Some(rect),
        transform_camera: Some(camera),
        animation_preview: false,
        scene_revision: editor.session.revision(),
        asset_revision: editor.assets.as_ref().map(rot_assets::AssetStore::revision),
        epoch: editor.capture.epoch,
        runtime_frame: runtime_identity(Some(frame)),
        runtime_stale: false,
        player_view: true,
    };
    let mut stale = view;
    stale.runtime_frame.as_mut().unwrap().2 += 1;
    assert_eq!(editor.game_pick_frame(stale).err(), Some("stale_capture"));
    let no_camera = View {
        transform_camera: None,
        ..view
    };
    assert_eq!(
        editor.game_pick_frame(no_camera).err(),
        Some("player_view_grounding_unsupported")
    );
    let tick = frame.tick.to_string();
    let commit = frame.commit_revision.to_string();
    let run = editor.runtime.reported_run_id(frame.key, Some(frame));
    let selection = editor.selection.clone();
    let revision = editor.session.revision();
    let authority = Authority::test_approved();
    editor.capture.update(ViewKey::Game, Some(view));
    editor.capture.request = Some(Request {
        id: 1,
        token: "test".into(),
        authority: authority.clone(),
        revision,
        view_revision: editor.capture.game.view_revision,
        view_key: ViewKey::Game,
        offscreen: None,
        started: Instant::now(),
        state: State::Finished(super::super::capture_commands::capture_image(
            &egui::ColorImage::filled([440, 260], egui::Color32::BLACK),
            rect,
            view.dpi,
            false,
        )),
    });
    let ready = editor
        .capture_command(
            &authority,
            "test",
            "viewport_capture_inspect",
            &json!({"capture_id":"1"}),
        )
        .unwrap();
    assert_eq!(
        ready["grounding"]["status"], "available",
        "{}",
        ready["grounding"]
    );
    let pick = |e: &mut ComponentWorkspace, owner: &Authority, u: f64| {
        e.capture_command(
            owner,
            "test",
            "viewport_capture_pick",
            &json!({"capture_id":"1","u":u,"v":0.5}),
        )
    };
    assert_eq!(
        pick(&mut editor, &Authority::test_approved(), 0.5)
            .unwrap_err()
            .0,
        "capture_not_owned"
    );
    for (u, root) in [(0.5, "twin"), (0.2, "guard")] {
        let got = pick(&mut editor, &authority, u).unwrap_or_else(|err| panic!("u={u}: {err:?}"));
        let coat = &editor.session.scene().prefabs[root].parts["coat"];
        assert_eq!(got["object_id"], coat.object);
        assert_eq!(got["component_id"], coat.components["coat-mesh"]);
        assert_eq!(got["runtime_run_id"], run);
        assert_eq!(got["runtime_tick"], tick);
        assert_eq!(got["runtime_commit_revision"], commit);
        assert_eq!(got["grounding"]["domain"], "game_geometry");
        assert!(got.get("image_base64").is_none());
    }
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.session.revision(), revision);
    step(&mut editor, &ctx);
    assert_eq!(
        pick(&mut editor, &authority, 0.5).unwrap_err().0,
        "stale_capture"
    );
}

#[test]
fn paused_game_pick_refuses_runtime_only_and_ambiguous_renderers() {
    let (_dir, editor) = guards();
    let scene = editor.session.scene();
    let mut live = scene.clone();
    let draw =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).unwrap();
    assert_eq!(
        authored_renderer(scene, &live, &draw, "coat"),
        Ok("coat-mesh")
    );
    let coat = live.objects.iter_mut().find(|o| o.id == "coat").unwrap();
    let mut extra = coat.components[0].clone();
    extra.id = "added".into();
    coat.components.push(extra);
    assert_eq!(
        authored_renderer(scene, &live, &draw, "coat"),
        Err("ambiguous_game_renderer")
    );
    live.objects
        .iter_mut()
        .find(|o| o.id == "coat")
        .unwrap()
        .components
        .remove(0);
    assert_eq!(
        authored_renderer(scene, &live, &draw, "coat"),
        Err("runtime_target_unavailable")
    );
    let mut spawned = scene
        .objects
        .iter()
        .find(|o| o.id == "coat")
        .unwrap()
        .clone();
    spawned.id = "spawn".into();
    spawned.components[0].id = "spawn-mesh".into();
    spawned.components[0].kind = scene
        .objects
        .iter()
        .find(|o| o.id == "head")
        .unwrap()
        .components[0]
        .kind
        .clone();
    let mut runtime = scene.clone();
    runtime.objects.push(spawned);
    let draw = rot_scene::ComponentDrawPlan::build_initial_frame(&runtime, 0, &Default::default())
        .unwrap();
    assert_eq!(
        authored_renderer(scene, &runtime, &draw, "spawn"),
        Err("runtime_target_unavailable")
    );
}

#[test]
fn paused_game_pick_refuses_coincident_surfaces_without_changing_measure() {
    let mut scene = rot_scene::Scene::empty("coincident");
    for id in ["first", "second"] {
        let mut cube = rot_scene::Object::cube(id, None);
        cube.transform.translation[2] = 0.75;
        scene.objects.push(cube);
    }
    let frame = rot_scene::SceneDrawFrame::new(scene.clone(), None);
    let meshes = Default::default();
    let identity = glam::Mat4::IDENTITY.to_cols_array_2d();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 100.));
    let matrices = (identity, identity);
    use rot_render::component_preview::{surface_at_in_frame, unique_surface_at_in_frame};
    assert_eq!(
        surface_at_in_frame(&frame, &meshes, matrices, rect, rect.center())
            .unwrap()
            .object_id,
        "first"
    );
    assert!(unique_surface_at_in_frame(&frame, &meshes, matrices, rect, rect.center()).is_none());

    // The outer pair are distinct but both neighbours are within tolerance.
    // A tie flag tied to the first encountered row would accept the front
    // cube when walking back to front.
    scene.objects.push(rot_scene::Object::cube("third", None));
    for (cube, z) in scene.objects.iter_mut().zip([0.7500015, 0.7500007, 0.75]) {
        cube.transform.translation[2] = z;
    }
    for _ in 0..2 {
        let frame = rot_scene::SceneDrawFrame::new(scene.clone(), None);
        assert!(
            unique_surface_at_in_frame(&frame, &meshes, matrices, rect, rect.center()).is_none()
        );
        scene.objects.reverse();
    }
    scene.objects[2].transform.translation[2] = 0.7;
    let frame = rot_scene::SceneDrawFrame::new(scene, None);
    assert_eq!(
        unique_surface_at_in_frame(&frame, &meshes, matrices, rect, rect.center())
            .unwrap()
            .object_id,
        "third"
    );
}
