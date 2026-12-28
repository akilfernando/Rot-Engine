//! Pixel Size in Project Settings and the Game view, and Snap to Pixels on
//! the Camera card: each edit is one Undo step, the Game view shows the
//! project's size in whole-number steps, and the snap shows for
//! orthographic cameras only.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::project_settings::ProjectPage;
use crate::strings::Text;
use crate::workspace::{Action, GameAspect, GameViewSize};
use eframe::egui;
use rot_app::creation::{PlayerWindow, PlayerWindowSize};
use rot_scene::component_scene::{
    CameraView, Component, ComponentSession, OrthographicClip, TransformLens, TransformOrthographic,
};

fn pixel_size(rig: &Rig) -> Option<PlayerWindowSize> {
    rig.editor
        .startup_project
        .as_ref()
        .unwrap()
        .observe()
        .unwrap()
        .player_window()
        .unwrap()
        .pixel_size
}

fn type_and_enter(rig: &mut Rig, field: Text, typed: &str) {
    rig.type_in(field, typed);
    if typed.is_empty() {
        // Typing nothing leaves the selected text; delete it.
        rig.key(egui::Key::Backspace);
    }
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn pixel_size_fields_set_the_project_size_one_undo_step_at_a_time() {
    let mut rig = Rig::new(|_| {});
    rig.editor.project_settings = Some(ProjectPage::Player);
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(pixel_size(&rig), None);
    let size = |width, height| Some(PlayerWindowSize { width, height });

    // One edge of an unset size gives the other at 16:9.
    type_and_enter(&mut rig, Text::PlayerPixelWidth, "320");
    assert_eq!(pixel_size(&rig), size(320, 180));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerPixelSize.plain())
    );
    type_and_enter(&mut rig, Text::PlayerPixelHeight, "200");
    assert_eq!(pixel_size(&rig), size(320, 200));
    assert_eq!(rig.editor.session.revision(), 2);

    // Out of range is refused and changes nothing.
    type_and_enter(&mut rig, Text::PlayerPixelHeight, "9");
    assert_eq!(pixel_size(&rig), size(320, 200));
    assert_eq!(rig.editor.session.revision(), 2);

    // Clearing an edge turns it off.
    type_and_enter(&mut rig, Text::PlayerPixelWidth, "");
    assert_eq!(pixel_size(&rig), None);
    assert_eq!(rig.editor.session.revision(), 3);

    rig.editor.command(Action::Undo);
    assert_eq!(pixel_size(&rig), size(320, 200));
    rig.editor.command(Action::Undo);
    assert_eq!(pixel_size(&rig), size(320, 180));
    rig.editor.command(Action::Redo);
    assert_eq!(pixel_size(&rig), size(320, 200));
}

/// Draw only the Game view at `screen` points and `dpi`.
fn game_frame(rig: &mut Rig, screen: egui::Vec2, dpi: f32) {
    rig.ctx.set_pixels_per_point(dpi);
    for _ in 0..2 {
        rig.ctx
            .run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                    ..Default::default()
                },
                |ui| {
                    rig.editor.game_viewport(ui, false);
                },
            )
            .textures_delta
            .clear();
    }
}

#[test]
fn the_game_view_offers_the_pixel_size_and_shows_it_in_whole_steps() {
    let mut rig = Rig::new(|_| {});
    let choice = GameViewSize::aspect(GameAspect::PixelSize);
    rig.editor.workspace.prefs.game_size = choice;
    // With no Pixel Size in the project the choice is the whole pane.
    game_frame(&mut rig, egui::vec2(1001.0, 703.0), 1.0);
    assert_eq!(rig.editor.game_view.navigation.fixed_resolution, None);
    assert!(!rig.editor.game_view.navigation.pixel_perfect);

    rig.editor
        .startup_project
        .as_ref()
        .unwrap()
        .observe()
        .unwrap()
        .set_player_window(PlayerWindow {
            pixel_size: Some(PlayerWindowSize {
                width: 320,
                height: 180,
            }),
            ..Default::default()
        })
        .unwrap();
    rig.editor.player_settings_changed();
    assert_eq!(
        choice
            .resolve(Some([320, 180]))
            .label(rot_app::creation::DEFAULT_WINDOW_SIZE)
            .text(),
        "Pixel Size (320 × 180)"
    );
    // An odd window at 100% and at 125%: the picture is a whole multiple
    // of 320 x 180 physical pixels, centred in the pane.
    for (screen, dpi) in [
        (egui::vec2(1001.0, 703.0), 1.0),
        (egui::vec2(1001.0, 703.0), 1.25),
    ] {
        game_frame(&mut rig, screen, dpi);
        let navigation = &rig.editor.game_view.navigation;
        assert_eq!(navigation.fixed_resolution, Some([320, 180]));
        assert!(navigation.pixel_perfect);
        let picture = rig.editor.game_view.picture.unwrap();
        let pixels = [picture.width() * dpi, picture.height() * dpi];
        let scale = pixels[0] / 320.0;
        assert!(
            scale >= 1.0 && scale.fract().abs() < 1e-3,
            "{pixels:?} at {dpi}"
        );
        assert!(
            (pixels[1] / 180.0 - scale).abs() < 1e-3,
            "{pixels:?} at {dpi}"
        );
        assert!(picture.min.x >= 0.0 && picture.max.x <= screen.x);
    }
    // Captures are the game's own pixels.
    assert_eq!(rig.editor.game_capture_size([4096, 4096]), Ok([320, 180]));
}

fn camera_rig(orthographic: bool) -> Rig {
    Rig::new(|scene| {
        let mut camera = AddComponent::Camera.instance("pixel-camera".into());
        if let Component::Camera { view, .. } = &mut camera.kind {
            if orthographic {
                *view =
                    CameraView::Transform(TransformLens::Orthographic(TransformOrthographic::new(
                        18.0,
                        None,
                        OrthographicClip {
                            near: 0.1,
                            far: 100.0,
                        },
                    )));
            }
        }
        scene.objects[0].components.push(camera);
        scene.gameplay_camera = Some("pixel-camera".into());
    })
}

fn snaps(rig: &Rig) -> bool {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            ..
        } => lens.snap_to_pixels,
        _ => unreachable!(),
    }
}

#[test]
fn snap_to_pixels_shows_for_orthographic_cameras_and_is_one_undo_step() {
    let perspective = camera_rig(false);
    assert!(
        component_field::test_field(&perspective.ctx, Text::CameraVerticalFov).is_some(),
        "the perspective Camera card is drawn"
    );
    assert!(component_field::test_field(&perspective.ctx, Text::CameraSnapToPixels).is_none());

    let mut rig = camera_rig(true);
    let before = rig.editor.session.scene().clone();
    let id = component_field::test_field(&rig.ctx, Text::CameraSnapToPixels)
        .expect("Snap to Pixels is drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    assert!(snaps(&rig));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraSnapToPixels.plain())
    );
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"snap_to_pixels\": true"), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn mcp_sets_both_through_the_existing_project_and_component_edits() {
    use serde_json::json;
    let mut rig = camera_rig(true);
    let inspect = rig.editor.ai_command("scene", "scene_inspect", &json!({}))["result"].clone();
    let edit = |rig: &mut Rig, profile| {
        rig.editor.ai_command(
            "scene",
            "project_player_edit",
            &json!({
                "expected_session_token":"scene",
                "expected_revision":rig.editor.session.revision().to_string(),
                "expected_player_fingerprint":inspect["project_player"]["fingerprint"],
                "profile":profile,
            }),
        )
    };
    let refused = edit(&mut rig, json!({"pixel_size":{"width":8,"height":180}}));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(pixel_size(&rig), None);
    let reply = edit(&mut rig, json!({"pixel_size":{"width":320,"height":180}}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        pixel_size(&rig),
        Some(PlayerWindowSize {
            width: 320,
            height: 180
        })
    );
    let read = rig.editor.ai_command("scene", "scene_inspect", &json!({}))["result"].clone();
    assert_eq!(
        read["project_player"]["profile"]["pixel_size"],
        json!({"width":320,"height":180})
    );

    let object = rig.editor.session.scene().objects[0].id.clone();
    let mut camera =
        serde_json::to_value(&rig.editor.session.scene().objects[0].components[0]).unwrap();
    camera["view"]["snap_to_pixels"] = json!(true);
    let reply = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &json!({
            "expected_session_token":"scene",
            "expected_revision":rig.editor.session.revision().to_string(),
            "edits":[{"operation":"replace","object_id":object,"component":camera}]
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(snaps(&rig));
}
