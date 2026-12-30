//! On-demand Game capture with the dock and its input left alone.
use super::super::component_game::GameCaptureFrame;
use super::{capture_commands, runtime_identity, CancelOnDrop, ComponentWorkspace, State};
use crate::behavior_worker::RunKey;
use crate::strings::Text;
use crate::workspace::GameViewSize;
use eframe::egui;
use rot_app::creation::PlayerWindowSize;
use serde_json::{json, Map, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;

const SIZE_LIMIT: [u32; 2] = [512, 512];
const POLL: Duration = Duration::from_millis(16);

#[derive(Clone, PartialEq)]
pub(super) struct GameCaptureStamp {
    scene_revision: u64,
    asset_revision: Option<u64>,
    font_revision: u64,
    document_epoch: u64,
    display_epoch: u64,
    runtime: Option<(RunKey, u64, u64)>,
    runtime_run_id: Option<String>,
    runtime_stale: bool,
    timeline: Option<(String, u64)>,
    aspect: GameViewSize,
    project_size: Option<PlayerWindowSize>,
    visible_canvas_layout: Option<rot_render::GameCaptureOverlayLayout>,
}

impl GameCaptureStamp {
    pub(super) fn describe(&self, view_revision: u64) -> Map<String, Value> {
        let mode = if self.runtime.is_some() {
            "runtime"
        } else if self.timeline.is_some() {
            "timeline_preview"
        } else {
            "authored"
        };
        let Value::Object(mut metadata) = json!({
            "view": "game",
            "view_revision": view_revision.to_string(),
            "view_mode": "player",
            "display_mode": mode,
            "capture_source": "offscreen_game",
            "excluded_overlays": ["editor_chrome"],
            "can_control": false,
            "runtime_visible": self.runtime.is_some(),
            "runtime_run_id": self.runtime_run_id,
            "runtime_tick": self.runtime.map(|(_, tick, _)| tick.to_string()),
            "runtime_commit_revision": self.runtime.map(|(_, _, rev)| rev.to_string()),
            "runtime_authored_revision": self.runtime.map(|(key, _, _)| key.authored_revision.to_string()),
            "runtime_stale": self.runtime_stale,
            "asset_revision": self.asset_revision.map(|revision| revision.to_string()),
            "grounding": {
                "status": "unsupported",
                "reason": "player_view_grounding_unsupported",
                "pixel_provenance_guaranteed": false
            }
        }) else {
            unreachable!()
        };
        if let Some((component, seconds)) = &self.timeline {
            metadata.insert(
                "timeline_preview".into(),
                json!({"component_id": component, "seconds": f64::from_bits(*seconds)}),
            );
        }
        metadata
    }
}

pub(super) struct GameCaptureSource {
    pub(super) stamp: GameCaptureStamp,
    pub(super) view_revision: u64,
    frame: Option<GameCaptureFrame>,
}

impl GameCaptureSource {
    pub(super) fn new(stamp: GameCaptureStamp, view_revision: u64) -> Self {
        Self {
            stamp,
            view_revision,
            frame: None,
        }
    }

    pub(super) fn release_frame(&mut self) {
        self.frame = None;
    }
}

impl ComponentWorkspace {
    pub(super) fn wants_offscreen_game(&self, view: rot_render::ViewKey) -> bool {
        view == rot_render::ViewKey::Game
            && self.can_capture_offscreen_game()
            && self.screen_color_renderer.is_some()
    }

    pub(in crate::scene_editor) fn can_capture_offscreen_game(&self) -> bool {
        self.capture.game.view.is_none()
            && (!self.live_views.contains(&rot_render::ViewKey::Game)
                || self.capture.game_in_own_window
                || self.capture.visible_canvas_layout().is_some())
    }

    pub(super) fn offscreen_game_slot(&mut self) -> Result<(GameCaptureStamp, u64), &'static str> {
        self.check_offscreen_idle()?;
        self.game_capture_size(SIZE_LIMIT)?;
        let stamp = self.offscreen_game_stamp();
        match &self.capture.offscreen_game {
            Some((old, revision)) if *old == stamp => Ok((stamp, *revision)),
            _ => {
                self.capture.next_view_revision += 1;
                let revision = self.capture.next_view_revision;
                self.capture.offscreen_game = Some((stamp.clone(), revision));
                Ok((stamp, revision))
            }
        }
    }

    fn check_offscreen_idle(&self) -> Result<(), &'static str> {
        self.check_view_idle()?;
        if self.runtime.play_transition_pending() {
            return Err("view_busy");
        }
        if self.prefab_stage.is_some() {
            return Err("game_unavailable_in_prefab_mode");
        }
        let frame = self.runtime.displayed_frame();
        if self.runtime.in_play_mode() {
            let current = self.runtime.current_run();
            if frame.is_none_or(|frame| frame.draw_frame.is_none() || Some(frame.key) != current) {
                return Err("game_frame_unavailable");
            }
        }
        Ok(())
    }

    fn offscreen_game_stamp(&self) -> GameCaptureStamp {
        let frame = self.runtime.displayed_frame();
        GameCaptureStamp {
            scene_revision: self.session.revision(),
            asset_revision: self.assets.as_ref().map(rot_assets::AssetStore::revision),
            font_revision: self.game_view.font_revision,
            document_epoch: self.document_epoch,
            display_epoch: self.capture.epoch,
            runtime: runtime_identity(frame),
            runtime_run_id: frame.map(|frame| self.runtime.reported_run_id(frame.key, Some(frame))),
            runtime_stale: self.runtime.stale,
            timeline: if self.runtime.in_play_mode() || frame.is_some() {
                None
            } else {
                self.sequencer
                    .capture_sample()
                    .map(|(component, seconds)| (component.to_owned(), seconds))
            },
            aspect: self
                .workspace
                .prefs
                .game_size
                .resolve(self.game_view.project_pixel_size.flatten()),
            project_size: self.game_view.project_size,
            visible_canvas_layout: self.capture.visible_canvas_layout(),
        }
    }

    pub(super) fn check_offscreen_game(
        &self,
        source: &GameCaptureSource,
    ) -> Result<(), &'static str> {
        if !self.can_capture_offscreen_game()
            || self
                .capture
                .offscreen_game
                .as_ref()
                .is_none_or(|(stamp, revision)| {
                    stamp != &source.stamp || *revision != source.view_revision
                })
            || self.offscreen_game_stamp() != source.stamp
        {
            return Err("stale_capture");
        }
        self.check_offscreen_idle()
    }

    pub(in crate::scene_editor) fn finish_offscreen_game_capture(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        if ctx.will_discard()
            || self.capture.request.as_ref().is_none_or(|request| {
                request.offscreen.is_none() || matches!(request.state, State::Finished(_))
            })
        {
            return;
        }
        let mut request = self.capture.request.take().unwrap();
        if !request.authority.authorized() {
            return;
        }
        let game = request.offscreen.as_mut().unwrap();
        request.state = if request.started.elapsed() >= super::CAPTURE_LIFETIME {
            State::Finished(Err("capture_expired".into()))
        } else if let Err(code) = self.check_offscreen_game(game) {
            State::Finished(Err(code.into()))
        } else {
            match request.state {
                State::Queued(permit) => self.queue_offscreen_game(ui, game, permit),
                State::RetryGame => capture_commands::ReadbackPermit::acquire()
                    .map_or(State::RetryGame, |permit| {
                        self.queue_offscreen_game(ui, game, permit)
                    }),
                State::ReadingGame { receiver, cancel } => match receiver.try_recv() {
                    Ok(Err(code)) if code == "render_pending" => State::RetryGame,
                    Ok(result) => State::Finished(result),
                    // A discarded paint drops the callback and its permit.
                    // Retry only while this request's source and lifetime hold.
                    Err(mpsc::TryRecvError::Disconnected) => State::RetryGame,
                    Err(mpsc::TryRecvError::Empty) => State::ReadingGame { receiver, cancel },
                },
                other => other,
            }
        };
        if matches!(request.state, State::Finished(_)) {
            game.release_frame();
        } else {
            ctx.request_repaint_after(POLL);
        }
        self.capture.request = Some(request);
    }

    fn queue_offscreen_game(
        &mut self,
        ui: &egui::Ui,
        game: &mut GameCaptureSource,
        permit: capture_commands::ReadbackPermit,
    ) -> State {
        let frame = match game.frame.as_ref() {
            Some(frame) => frame,
            None => match self.game_capture_frame(ui.ctx(), SIZE_LIMIT) {
                Ok(frame) => game.frame.insert(frame),
                Err(code) => return State::Finished(Err(code.into())),
            },
        };
        if frame.runtime_frame != game.stamp.runtime
            || frame.runtime_run_id != game.stamp.runtime_run_id
            || frame.timeline_preview != game.stamp.timeline.is_some()
            || game.stamp.visible_canvas_layout.is_some() && frame.draws_world
        {
            return State::Finished(Err("stale_capture".into()));
        }
        let textures = self.shown_textures.for_frame(&self.textures, &frame.draw);
        let world = frame.draws_world.then(|| {
            let screen_color = self.screen_color.for_view(
                self.screen_color_renderer.as_ref(),
                ui.ctx(),
                frame.draw.scene().screen_color.as_ref(),
                |error| {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::ScreenColorShader.plain(),
                        error,
                    );
                },
            );
            let screen_colors = self.screen_color.for_sources(
                self.screen_color_renderer.as_ref(),
                ui.ctx(),
                rot_render::frame_screen_colors(&frame.draw),
                |error| {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::ScreenColorShader.plain(),
                        error,
                    );
                },
            );
            rot_render::GameCaptureWorld {
                frame: &frame.draw,
                meshes: &self.meshes,
                textures,
                camera: frame.camera,
                navigation: rot_render::NavigationOptions {
                    view_key: rot_render::ViewKey::Game,
                    player_view: true,
                    show_controls: false,
                    screen_color,
                    screen_colors,
                    quality: self.game_view.navigation.quality,
                    world_ui: {
                        let mut canvases = rot_app::GameUiWorld::default();
                        if let Some(fonts) = &frame.fonts {
                            canvases.set_fonts(fonts.clone());
                        }
                        canvases.painter(ui.ctx(), frame.draw.ui_world(), textures)
                    },
                    atlases: self.sprite_atlases.map(),
                    ..Default::default()
                },
            }
        });
        let cancelled = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel(1);
        let cancel = CancelOnDrop(cancelled.clone());
        let wake = ui.ctx().clone();
        let metadata = game.stamp.describe(game.view_revision);
        let camera = frame.camera;
        let canvas = frame.draw.ui();
        let screen_fade = frame.draw.screen_fade();
        let hud_mode = if game.stamp.runtime.is_some() && game.stamp.runtime_stale {
            rot_app::hud::HudPresentationMode::StaleCapture
        } else {
            rot_app::hud::HudPresentationMode::Committed
        };
        let mut ui_painter = rot_app::hud::GameUiPainter::default();
        if let Some(fonts) = &frame.fonts {
            ui_painter.set_fonts(fonts.clone());
        }
        let mut paint = |painter: &egui::Painter, content: egui::Rect| {
            if let Some(canvas) = canvas {
                let camera = camera.or_else(|| frame.draw.camera_pose());
                let fitted =
                    ui_painter.place_with(painter.ctx(), &frame.draw, camera.as_ref(), content);
                ui_painter.paint(
                    painter,
                    content,
                    fitted.as_ref().unwrap_or(canvas),
                    textures,
                );
            }
            if let Some((hud, rows)) = &frame.hud {
                rot_app::hud::paint_hud(painter, content, hud, rows, hud_mode);
            }
            rot_app::hud::paint_screen_fade(painter, content, screen_fade);
        };
        let overlay =
            (canvas.is_some() || frame.hud.is_some() || screen_fade.is_some()).then(|| {
                let mut fonts = ui.ctx().fonts(|fonts| fonts.definitions().clone());
                if let Some(game_fonts) = &frame.fonts {
                    game_fonts.apply(&mut fonts);
                }
                rot_render::GameCaptureOverlay {
                    fonts,
                    paint: &mut paint,
                    layout: (!frame.draws_world).then_some(frame.source_layout),
                }
            });
        let cancelled_work = cancelled.clone();
        let queued = rot_render::queue_game_capture(
            ui,
            rot_render::GameCaptureInput {
                world,
                size: frame.size,
                overlay,
            },
            cancelled,
            move |result| {
                if cancelled_work.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Err(code) => {
                        drop(permit);
                        let _ = sender.send(Err(code.into()));
                        wake.request_repaint();
                    }
                    Ok(rendered) => {
                        let _ = std::thread::Builder::new()
                            .name("game-thumbnail".into())
                            .spawn(move || {
                                let _permit = permit;
                                if !cancelled_work.load(Ordering::Acquire) {
                                    let image = encode_game_image(rendered, metadata, camera);
                                    let _ = sender.send(image);
                                    wake.request_repaint();
                                }
                            });
                    }
                }
            },
        );
        match queued {
            Ok(()) => State::ReadingGame { receiver, cancel },
            Err(code) => State::Finished(Err(code.into())),
        }
    }
}

fn encode_game_image(
    rendered: rot_render::GameCaptureImage,
    metadata: Map<String, Value>,
    camera: Option<rot_scene::component_scene::TransformCameraPose>,
) -> capture_commands::ThumbnailResult {
    let size = egui::vec2(
        rendered.image.width() as f32,
        rendered.image.height() as f32,
    );
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    let mut image = capture_commands::capture_image(&rendered.image, bounds, 1.0, false)?;
    let fields = image.as_object_mut().expect("thumbnail object");
    fields.extend(metadata);
    let Some((view, projection)) = rendered.matrices else {
        fields.insert("game_content".into(), json!("canvas_only"));
        return Ok(image);
    };
    fields.insert("view_matrix".into(), json!(view));
    fields.insert("projection_matrix".into(), json!(projection));
    fields.insert(
        "matrix_convention".into(),
        json!("column_major; right_handed; depth_zero_to_one"),
    );
    if let Some(camera) = camera {
        let mut observed = json!(camera);
        observed["type"] = json!(camera.projection.mode());
        if let Some(rect) = rendered.player_content {
            observed["content_rect"] = json!([
                rect.left() / size.x,
                rect.top() / size.y,
                rect.width() / size.x,
                rect.height() / size.y
            ]);
        }
        fields.insert("player_camera".into(), observed);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Authority;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session,
    };

    #[test]
    fn inactive_game_ticket_is_private_and_does_not_survive_a_document_change() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let (stamp, view_revision) = editor.offscreen_game_slot().unwrap();
        assert_eq!(editor.offscreen_game_slot().unwrap().1, view_revision);
        assert!(editor.capture.game.view.is_none());

        let owner = Authority::test_approved();
        let other = Authority::test_approved();
        editor.capture.request = Some(super::super::Request {
            id: 7,
            token: "first-document".into(),
            authority: owner.clone(),
            revision: editor.session.revision(),
            view_revision,
            view_key: rot_render::ViewKey::Game,
            offscreen: Some(GameCaptureSource::new(stamp, view_revision)),
            started: std::time::Instant::now(),
            state: State::Finished(Ok(
                json!({"status":"ready","capture_source":"offscreen_game"}),
            )),
        });
        let inspect = json!({"capture_id":"7"});
        let read = |workspace: &mut ComponentWorkspace, authority: &Authority| {
            workspace.capture_command(
                authority,
                "first-document",
                "viewport_capture_inspect",
                &inspect,
            )
        };
        assert_eq!(
            read(&mut editor, &other).unwrap_err().0,
            "capture_not_owned"
        );
        assert_eq!(read(&mut editor, &owner).unwrap()["capture_id"], "7");
        editor.document_epoch += 1;
        assert_eq!(read(&mut editor, &owner).unwrap_err().0, "stale_capture");
        editor.document_epoch -= 1;
        editor.capture.offscreen_game = None;
        assert_ne!(editor.offscreen_game_slot().unwrap().1, view_revision);
        assert_eq!(read(&mut editor, &owner).unwrap_err().0, "stale_capture");

        let (_sender, receiver) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        editor.capture.request.as_mut().unwrap().state = State::ReadingGame {
            receiver,
            cancel: CancelOnDrop(cancelled.clone()),
        };
        owner.revoke();
        editor.retire_ai_capture();
        assert!(editor.capture.request.is_none());
        assert!(cancelled.load(Ordering::Acquire));
    }

    #[test]
    fn canvas_visibility_and_resize_retire_offscreen_tickets() {
        use rot_render::{GameCaptureOverlayLayout, ViewKey};

        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::authored_empty("menu")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let paint = |editor: &mut ComponentWorkspace| {
            ctx.run_ui(egui::RawInput::default(), |_| {
                editor.finish_capture_frame(&ctx, [None, None]);
            })
            .textures_delta
            .clear();
        };
        let (stamp, rev) = editor.offscreen_game_slot().unwrap();
        let inactive = GameCaptureSource::new(stamp, rev);

        editor.live_views.push(ViewKey::Game);
        editor.game_view.canvas_capture_layout = Some(GameCaptureOverlayLayout {
            size_in_pixels: [850, 425],
            pixels_per_point: 1.0,
        });
        paint(&mut editor);
        assert_eq!(editor.check_offscreen_game(&inactive), Err("stale_capture"));
        assert!(editor.can_capture_offscreen_game());
        assert_eq!(editor.requested_view(&Map::new()), Ok(ViewKey::Game));
        assert_eq!(editor.game_capture_size(SIZE_LIMIT), Ok([512, 256]));
        let (stamp, rev) = editor.offscreen_game_slot().unwrap();
        let visible = GameCaptureSource::new(stamp, rev);
        paint(&mut editor);
        assert_eq!(editor.check_offscreen_game(&visible), Ok(()));

        editor.game_view.canvas_capture_layout = Some(GameCaptureOverlayLayout {
            size_in_pixels: [850, 425],
            pixels_per_point: 1.25,
        });
        paint(&mut editor);
        assert_eq!(editor.check_offscreen_game(&visible), Err("stale_capture"));
        let (stamp, rev) = editor.offscreen_game_slot().unwrap();
        let scaled = GameCaptureSource::new(stamp, rev);

        editor.game_view.canvas_capture_layout = Some(GameCaptureOverlayLayout {
            size_in_pixels: [730, 425],
            pixels_per_point: 1.25,
        });
        paint(&mut editor);
        assert_eq!(editor.check_offscreen_game(&scaled), Err("stale_capture"));
        assert_eq!(editor.game_capture_size(SIZE_LIMIT), Ok([512, 298]));
        editor.game_view.canvas_capture_layout = None;
        paint(&mut editor);
        assert!(!editor.can_capture_offscreen_game());

        editor.live_views.clear();
        paint(&mut editor);
        assert!(editor.can_capture_offscreen_game());
        assert_ne!(
            editor.offscreen_game_slot().unwrap().1,
            inactive.view_revision
        );
        assert_eq!(editor.check_offscreen_game(&inactive), Err("stale_capture"));
        assert_eq!(editor.check_offscreen_game(&visible), Err("stale_capture"));
    }

    #[test]
    fn canvas_only_metadata_has_no_camera_or_world_matrices() {
        let rendered = rot_render::GameCaptureImage {
            image: egui::ColorImage::filled([24, 16], egui::Color32::BLACK),
            matrices: None,
            player_content: None,
        };
        let image = encode_game_image(rendered, Map::new(), None).unwrap();
        assert_eq!(image["status"], "ready");
        assert_eq!(image["game_content"], "canvas_only");
        assert_eq!(image["width"], 24);
        assert_eq!(image["height"], 16);
        for key in [
            "player_camera",
            "view_matrix",
            "projection_matrix",
            "matrix_convention",
        ] {
            assert!(image.get(key).is_none(), "Canvas-only image reported {key}");
        }
    }

    #[test]
    fn offset_game_camera_reports_normalized_origin_and_extent() {
        use rot_scene::component_scene::{TransformCameraPose, TransformProjection};
        let rendered = rot_render::GameCaptureImage {
            image: egui::ColorImage::filled([100, 80], egui::Color32::BLACK),
            matrices: Some(([[0.0; 4]; 4], [[0.0; 4]; 4])),
            player_content: Some(egui::Rect::from_min_size(
                egui::pos2(25.0, 20.0),
                egui::vec2(50.0, 40.0),
            )),
        };
        let camera = TransformCameraPose {
            eye: [0.0, 0.0, 1.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            projection: TransformProjection::Perspective {
                vertical_fov_degrees: 55.0,
            },
            clip: None,
            aspect_ratio: None,
        };
        let image = encode_game_image(rendered, Map::new(), Some(camera)).unwrap();
        assert_eq!(
            image["player_camera"]["content_rect"],
            json!([0.25, 0.25, 0.5, 0.5])
        );
    }
}
