//! Guarded MCP observations of the editor and Game view.
use super::super::{
    capture_commands::{self, CancelOnDrop, ReadbackFrame, ReadbackPermit, ThumbnailResult},
    view_commands::number,
};
use super::ComponentWorkspace;
use crate::behavior_worker::{Frame, RunKey};
use crate::bridge::Authority;
use eframe::egui;
use rot_render::ViewKey;
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use std::time::{Duration, Instant};

#[path = "component_game_pick.rs"]
mod game_pick;

#[path = "component_offscreen_capture.rs"]
mod offscreen;
use offscreen::{GameCaptureSource, GameCaptureStamp};

#[cfg(test)]
#[path = "collider_polygon_tests.rs"]
mod polygon_tests;

type CaptureResult = Result<Value, (String, String)>;
const CAPTURE_LIFETIME: Duration = Duration::from_secs(5);

fn fail(code: &str) -> (String, String) {
    (code.into(), code.into())
}

/// A view refusal; an unshown Game view says what the creator does to show it.
fn view_fail(key: ViewKey) -> impl Fn(&str) -> (String, String) {
    move |code| {
        if key == ViewKey::Game && code == "viewport_unavailable" {
            (
                code.into(),
                crate::strings::Text::GameViewNotShowing.plain().into(),
            )
        } else {
            fail(code)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    rect: egui::Rect,
    viewport_rect: egui::Rect,
    screen: egui::Rect,
    dpi: f32,
    matrices: rot_render::CameraMatrices,
    camera: Option<rot_render::CameraState>,
    player_content: Option<egui::Rect>,
    transform_camera: Option<rot_scene::component_scene::TransformCameraPose>,
    animation_preview: bool,
    scene_revision: u64,
    asset_revision: Option<u64>,
    epoch: u64,
    runtime_frame: Option<(RunKey, u64, u64)>,
    runtime_stale: bool,
    player_view: bool,
}

impl View {
    fn grounding_refusal(self) -> Option<&'static str> {
        if self.player_view {
            Some("player_view_grounding_unsupported")
        } else if self.runtime_frame.is_some() {
            Some("runtime_grounding_unsupported")
        } else {
            None
        }
    }
}

fn runtime_identity(frame: Option<&Frame>) -> Option<(RunKey, u64, u64)> {
    frame.map(|frame| (frame.key, frame.tick, frame.commit_revision))
}

pub(super) struct PaintedViewport {
    view: View,
    receipt: rot_render::FrameReceipt,
    /// The native window the view was drawn in.
    window: egui::ViewportId,
}

#[derive(Default)]
pub(super) struct ComponentCapture {
    pub(super) epoch: u64,
    scene: ViewSlot,
    game: ViewSlot,
    offscreen_game: Option<(GameCaptureStamp, u64)>,
    visible_canvas_layout: Option<rot_render::GameCaptureOverlayLayout>,
    next_view_revision: u64,
    input_active: bool,
    camera_pending: bool,
    request: Option<Request>,
    /// The Game view was drawn in a window of its own: captures draw it
    /// off screen, as for a Game view that is not showing.
    game_in_own_window: bool,
}

#[derive(Default)]
struct ViewSlot {
    view_revision: u64,
    view: Option<View>,
}

impl ComponentCapture {
    pub(super) fn visible_canvas_layout(&self) -> Option<rot_render::GameCaptureOverlayLayout> {
        self.visible_canvas_layout
    }

    fn update_visible_canvas(&mut self, layout: Option<rot_render::GameCaptureOverlayLayout>) {
        if self.visible_canvas_layout != layout {
            self.visible_canvas_layout = layout;
            self.offscreen_game = None;
        }
    }

    fn slot(&self, key: ViewKey) -> &ViewSlot {
        match key {
            ViewKey::Scene | ViewKey::Scene2 | ViewKey::Scene3 | ViewKey::Scene4 => &self.scene,
            ViewKey::Game => &self.game,
            ViewKey::CameraPreview | ViewKey::MaterialPreview | ViewKey::ModelPreview => {
                unreachable!("previews are not MCP views")
            }
        }
    }

    fn update(&mut self, key: ViewKey, view: Option<View>) {
        let slot = match key {
            ViewKey::Scene | ViewKey::Scene2 | ViewKey::Scene3 | ViewKey::Scene4 => &mut self.scene,
            ViewKey::Game => &mut self.game,
            ViewKey::CameraPreview | ViewKey::MaterialPreview | ViewKey::ModelPreview => {
                unreachable!("previews are not MCP views")
            }
        };
        if view != slot.view {
            self.next_view_revision += 1;
            slot.view_revision = self.next_view_revision;
            slot.view = view;
        }
    }
}

fn view_name(key: ViewKey) -> &'static str {
    match key {
        ViewKey::Scene | ViewKey::Scene2 | ViewKey::Scene3 | ViewKey::Scene4 => "scene",
        ViewKey::Game => "game",
        ViewKey::CameraPreview | ViewKey::MaterialPreview | ViewKey::ModelPreview => {
            unreachable!("previews are not MCP views")
        }
    }
}

struct Request {
    id: u64,
    token: String,
    authority: Authority,
    revision: u64,
    view_revision: u64,
    view_key: ViewKey,
    offscreen: Option<GameCaptureSource>,
    started: Instant,
    state: State,
}

enum State {
    Queued(ReadbackPermit),
    Reading {
        receiver: mpsc::Receiver<ThumbnailResult>,
        frame: ReadbackFrame,
        cancel: CancelOnDrop,
    },
    ReadingGame {
        receiver: mpsc::Receiver<ThumbnailResult>,
        cancel: CancelOnDrop,
    },
    RetryGame,
    Finished(ThumbnailResult),
}

pub(super) enum CaptureCamera {
    Scene(Option<rot_render::CameraState>),
    Game {
        rect: egui::Rect,
        content: egui::Rect,
        camera: Option<rot_scene::component_scene::TransformCameraPose>,
    },
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn clear_ai_capture(&mut self) {
        self.capture.request = None;
    }

    pub(in crate::scene_editor) fn retire_ai_capture(&mut self) {
        if let Some(request) = &mut self.capture.request {
            if !request.authority.authorized() {
                self.clear_ai_capture();
            } else if request.started.elapsed() >= CAPTURE_LIFETIME
                && !matches!(request.state, State::Finished(_))
            {
                request.state = State::Finished(Err("capture_expired".into()));
                if let Some(game) = &mut request.offscreen {
                    game.release_frame();
                }
            }
        }
    }

    pub(super) fn invalidate_display_capture(&mut self) {
        self.capture.epoch += 1;
        self.capture.update(ViewKey::Scene, None);
        self.capture.update(ViewKey::Game, None);
        self.capture.offscreen_game = None;
    }

    pub(super) fn capture_viewport(
        &self,
        ui: &egui::Ui,
        frame: Option<&Frame>,
        viewport: &rot_render::ViewportInteraction,
        camera: CaptureCamera,
    ) -> PaintedViewport {
        let (rect, camera, player_content, transform_camera) = match camera {
            CaptureCamera::Scene(camera) => (viewport.rect, camera, None, None),
            CaptureCamera::Game {
                rect,
                content,
                camera,
            } => (rect, None, Some(content), camera),
        };
        let player_view = player_content.is_some();
        PaintedViewport {
            view: View {
                rect: rect.intersect(ui.clip_rect()),
                viewport_rect: viewport.rect,
                screen: ui.ctx().viewport_rect(),
                dpi: ui.ctx().pixels_per_point(),
                matrices: (viewport.view, viewport.projection),
                camera,
                player_content,
                transform_camera,
                animation_preview: !player_view
                    && frame.is_none()
                    && self.current_animation_preview().is_some(),
                scene_revision: self.session.revision(),
                asset_revision: self.assets.as_ref().map(rot_assets::AssetStore::revision),
                epoch: self.capture.epoch,
                runtime_frame: runtime_identity(frame),
                runtime_stale: self.runtime.stale,
                player_view,
            },
            receipt: viewport.receipt.clone(),
            window: ui.ctx().viewport_id(),
        }
    }

    pub(super) fn finish_capture_frame(
        &mut self,
        ctx: &egui::Context,
        [mut scene, mut game]: [Option<PaintedViewport>; 2],
    ) {
        if ctx.will_discard() {
            return;
        }
        self.capture.input_active = ctx.input(|input| input.pointer.any_down());
        // Agents see the Scene view in use.
        let scene_key = self.scene_key();
        scene = scene.filter(|painted| painted.receipt.view_key() == scene_key);
        game = game.filter(|painted| painted.receipt.view_key() == ViewKey::Game);
        // eframe cannot take a screenshot of a popped-out window.
        let game_in_own_window = game
            .as_ref()
            .map_or(self.game_in_own_window(ctx), |painted| {
                painted.window != ctx.viewport_id()
            });
        if game_in_own_window {
            game = None;
        }
        self.capture.game_in_own_window = game_in_own_window;
        self.capture
            .update(ViewKey::Scene, scene.as_ref().map(|painted| painted.view));
        self.capture
            .update(ViewKey::Game, game.as_ref().map(|painted| painted.view));
        let game_visible = self.live_views.contains(&ViewKey::Game) && !game_in_own_window;
        let visible_canvas = if game_visible && game.is_none() {
            self.game_view.canvas_capture_layout
        } else {
            None
        };
        self.capture.update_visible_canvas(visible_canvas);
        if game.is_some() || game_visible && visible_canvas.is_none() {
            self.capture.offscreen_game = None;
        }
        if scene.is_some() || !self.live_views.contains(&scene_key) {
            self.capture.camera_pending = false;
        }
        if self
            .capture
            .request
            .as_ref()
            .is_some_and(|request| request.offscreen.is_some())
        {
            return;
        }
        let Some(mut request) = self.capture.request.take() else {
            return;
        };
        if !request.authority.authorized() {
            return;
        }
        // A material shader that is still compiling draws as the plain
        // material. Hold the capture until it is ready, so a screenshot
        // taken right after an edit shows that edit.
        if matches!(request.state, State::Queued(_))
            && self
                .screen_color_renderer
                .as_ref()
                .is_some_and(rot_render::surface_shaders_pending)
        {
            self.capture.request = Some(request);
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        let in_own_window = request.view_key == ViewKey::Scene
            && scene
                .as_ref()
                .is_some_and(|painted| painted.window != ctx.viewport_id());
        // A Scene view in its own window has no screenshot to crop.
        let rejection = if in_own_window {
            Some("viewport_in_own_window")
        } else if !capture_commands::viewport_uncovered(ctx) {
            Some("viewport_occluded")
        } else if !capture_commands::readback_size_ok(ctx) {
            Some("capture_size_limit")
        } else {
            self.check_capture(&request).err()
        };
        let painted = match request.view_key {
            ViewKey::Scene | ViewKey::Scene2 | ViewKey::Scene3 | ViewKey::Scene4 => scene,
            ViewKey::Game => game,
            ViewKey::CameraPreview | ViewKey::MaterialPreview | ViewKey::ModelPreview => {
                unreachable!("previews are not MCP views")
            }
        };
        request.state = if let Some(code) = rejection {
            State::Finished(Err(code.into()))
        } else {
            match request.state {
                State::Queued(permit) => {
                    let painted = painted.expect("capture requires a visible viewport");
                    let frame = ReadbackFrame::default();
                    let cancel = CancelOnDrop(Arc::new(AtomicBool::new(false)));
                    let receiver =
                        permit.request(ctx, painted.view.rect, frame.clone(), false, &cancel);
                    ctx.request_repaint_after(Duration::from_millis(50));
                    State::Reading {
                        receiver,
                        frame,
                        cancel,
                    }
                }
                State::Reading {
                    receiver,
                    frame,
                    cancel,
                } => {
                    let painted = painted.expect("capture requires a visible viewport");
                    let _ = frame.set(painted.receipt);
                    match receiver.try_recv() {
                        Ok(result) => State::Finished(result),
                        Err(mpsc::TryRecvError::Disconnected) => {
                            State::Finished(Err("capture_worker_unavailable".into()))
                        }
                        Err(mpsc::TryRecvError::Empty) => {
                            ctx.request_repaint_after(Duration::from_millis(50));
                            State::Reading {
                                receiver,
                                frame,
                                cancel,
                            }
                        }
                    }
                }
                finished => finished,
            }
        };
        self.capture.request = Some(request);
    }

    /// Where the view was drawn last, for tests.
    #[cfg(test)]
    pub(super) fn test_view_rect(&self, key: ViewKey) -> Option<egui::Rect> {
        self.capture.slot(key).view.map(|view| view.viewport_rect)
    }

    fn requested_view(
        &self,
        args: &serde_json::Map<String, Value>,
    ) -> Result<ViewKey, &'static str> {
        match args.get("view") {
            None => {
                let focused = self.focused_view;
                let visible_canvas = self.capture.visible_canvas_layout().is_some();
                if self.capture.slot(focused).view.is_some()
                    || focused == ViewKey::Scene && self.capture.camera_pending
                    || focused == ViewKey::Game && visible_canvas
                {
                    Ok(focused)
                } else if self.capture.scene.view.is_some() || self.capture.camera_pending {
                    Ok(ViewKey::Scene)
                } else if self.capture.game.view.is_some() || visible_canvas {
                    Ok(ViewKey::Game)
                } else {
                    Ok(ViewKey::Scene)
                }
            }
            Some(value) => match value.as_str() {
                Some("scene") => Ok(ViewKey::Scene),
                Some("game") => Ok(ViewKey::Game),
                _ => Err("invalid_arguments"),
            },
        }
    }

    fn capture_view(&self, key: ViewKey) -> Result<View, &'static str> {
        if key == ViewKey::Scene && self.capture.camera_pending {
            return Err("viewport_pending");
        }
        self.capture
            .slot(key)
            .view
            .filter(|view| view.rect.is_positive() && view.rect.is_finite())
            .ok_or("viewport_unavailable")
    }

    fn check_view_idle(&self) -> Result<(), &'static str> {
        if self.ai_transition_pending()
            || self.runtime.is_playing()
            || self.runtime.input_owned()
            || self.capture.input_active
            || self.authored_edit_pending()
        {
            return Err("view_busy");
        }
        Ok(())
    }

    fn capture_status(&self, key: ViewKey) -> Result<View, &'static str> {
        self.check_view_idle()?;
        let view = self.capture_view(key)?;
        if view.scene_revision != self.session.revision()
            || view.asset_revision != self.assets.as_ref().map(rot_assets::AssetStore::revision)
            || view.epoch != self.capture.epoch
            || view.runtime_frame != runtime_identity(self.runtime.displayed_frame())
            || view.runtime_stale != self.runtime.stale
        {
            return Err("stale_view");
        }
        Ok(view)
    }

    pub(super) fn capture_orthographic_camera(
        &mut self,
        revision: u64,
        expected_view_revision: u64,
    ) -> Result<u64, (&'static str, String)> {
        if expected_view_revision != self.capture.scene.view_revision {
            return Err(("stale_view", "Inspect the current viewport again.".into()));
        }
        let view = self
            .capture_status(ViewKey::Scene)
            .map_err(|code| (code, code.into()))?;
        if view.runtime_frame.is_some() || view.player_view {
            return Err((
                "play_active",
                "Open the Scene view before setting the Game Camera.".into(),
            ));
        }
        if view.animation_preview || self.current_animation_preview().is_some() {
            return Err((
                "view_busy",
                crate::strings::Text::CameraCapturePreview.plain().into(),
            ));
        }
        if view.camera.is_none_or(|camera| !camera.orthographic) {
            return Err((
                "invalid_player_view",
                crate::strings::Text::CameraCaptureOrthographic
                    .plain()
                    .into(),
            ));
        }
        self.create_camera_from_painted_orthographic(revision, view.viewport_rect, view.matrices)
    }

    fn check_capture(&self, request: &Request) -> Result<(), &'static str> {
        if request.started.elapsed() >= CAPTURE_LIFETIME {
            return Err("capture_expired");
        }
        if let Some(source) = &request.offscreen {
            return self.check_offscreen_game(source);
        }
        if request.revision != self.session.revision()
            || request.view_revision != self.capture.slot(request.view_key).view_revision
        {
            return Err("stale_capture");
        }
        match self.capture_status(request.view_key) {
            Err("stale_view") => Err("stale_capture"),
            result => result.map(|_| ()),
        }
    }

    pub(in crate::scene_editor) fn ai_capture_command(
        &mut self,
        authority: &Authority,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Value {
        let result = self.capture_command(authority, token, op, args);
        let response = self.ai_response(token, result);
        #[cfg(any(target_os = "linux", windows))]
        if op == "viewport_capture_inspect" {
            // The completed response has already passed the ticket and view checks.
            let result = &response["result"];
            if result["status"] == "ready"
                && result["view"] == "game"
                && result["runtime_stale"] != true
                && result["image_base64"]
                    .as_str()
                    .is_some_and(|image| !image.is_empty())
            {
                if let Some(owner) = authority.client_name() {
                    self.agent_panel.record_game_capture(&owner, result);
                }
            }
        }
        response
    }

    fn capture_command(
        &mut self,
        authority: &Authority,
        token: &str,
        op: &str,
        args: &Value,
    ) -> CaptureResult {
        let map = args.as_object().ok_or_else(|| fail("invalid_arguments"))?;
        if (self.viewport_edit_active() || self.display_draft.is_some())
            && op != "viewport_capture_inspect"
        {
            return Err(fail("view_busy"));
        }
        match op {
            "viewport_inspect" => {
                if map.len() > usize::from(map.contains_key("view")) {
                    return Err(fail("invalid_arguments"));
                }
                let key = self.requested_view(map).map_err(fail)?;
                if self.wants_offscreen_game(key) {
                    let (stamp, view_revision) =
                        self.offscreen_game_slot().map_err(view_fail(key))?;
                    return Ok(Value::Object(stamp.describe(view_revision)));
                }
                let view = self.capture_view(key).map_err(view_fail(key))?;
                if key == ViewKey::Scene
                    && (view.animation_preview != self.current_animation_preview().is_some()
                        || view.animation_preview && view.epoch != self.capture.epoch)
                {
                    return Err(fail("stale_view"));
                }
                Ok(Value::Object(self.capture_metadata(
                    key,
                    view,
                    &Value::Null,
                )))
            }
            "viewport_frame" => {
                let saved_view = map.contains_key("saved_view");
                if map.len() != if saved_view { 3 } else { 4 }
                    || !map.contains_key("expected_session_token")
                    || !map.contains_key("expected_revision")
                {
                    return Err(fail("invalid_arguments"));
                }
                if args["expected_session_token"].as_str() != Some(token) {
                    return Err(fail("stale_session"));
                }
                if number(&args["expected_revision"]) != Some(self.session.revision()) {
                    return Err(fail("stale_revision"));
                }
                if saved_view {
                    let name = args["saved_view"]
                        .as_str()
                        .ok_or_else(|| fail("invalid_arguments"))?;
                    self.check_view_idle().map_err(fail)?;
                    let index = self
                        .saved_view_index(name)
                        .map_err(|message| ("no_saved_view".to_owned(), message))?;
                    let camera = self
                        .go_to_view(index)
                        .map_err(|message| ("no_saved_view".to_owned(), message))?;
                    self.capture.update(ViewKey::Scene, None);
                    self.focused_view = ViewKey::Scene;
                    self.capture.camera_pending = true;
                    return Ok(json!({"saved_view":name,"target":camera.target,
                        "distance":camera.distance,"orthographic":camera.orthographic}));
                }
                let id = args["object_id"]
                    .as_str()
                    .ok_or_else(|| fail("invalid_arguments"))?;
                let direction = match args["direction"].as_str() {
                    Some("front") => rot_render::ViewPreset::Front,
                    Some("side") => rot_render::ViewPreset::Right,
                    Some("top") => rot_render::ViewPreset::Top,
                    _ => return Err(fail("invalid_arguments")),
                };
                self.check_view_idle().map_err(fail)?;
                let camera = self
                    .frame_objects(Some(id), Some(direction))
                    .map_err(|message| ("cannot_frame".into(), message.into()))?;
                // The previous framebuffer cannot describe the new camera.
                self.capture.update(ViewKey::Scene, None);
                self.focused_view = ViewKey::Scene;
                self.capture.camera_pending = true;
                Ok(
                    json!({"object_id":id,"direction":args["direction"],"target":camera.target,
                    "distance":camera.distance,"orthographic":camera.orthographic}),
                )
            }
            "viewport_capture_start" => {
                if map.len() != 3 + usize::from(map.contains_key("view"))
                    || !map.contains_key("expected_session_token")
                    || !map.contains_key("expected_revision")
                    || !map.contains_key("expected_view_revision")
                {
                    return Err(fail("invalid_arguments"));
                }
                if args["expected_session_token"].as_str() != Some(token) {
                    return Err(fail("stale_session"));
                }
                let revision = self.session.revision();
                if number(&args["expected_revision"]) != Some(revision) {
                    return Err(fail("stale_revision"));
                }
                let key = self.requested_view(map).map_err(fail)?;
                let offscreen = if self.wants_offscreen_game(key) {
                    let (stamp, view_revision) =
                        self.offscreen_game_slot().map_err(view_fail(key))?;
                    if number(&args["expected_view_revision"]) != Some(view_revision) {
                        return Err(fail("stale_view"));
                    }
                    Some(GameCaptureSource::new(stamp, view_revision))
                } else {
                    if number(&args["expected_view_revision"])
                        != Some(self.capture.slot(key).view_revision)
                    {
                        return Err(fail("stale_view"));
                    }
                    self.capture_status(key).map_err(view_fail(key))?;
                    None
                };
                let view_revision = offscreen
                    .as_ref()
                    .map_or(self.capture.slot(key).view_revision, |source| {
                        source.view_revision
                    });
                if self.capture.request.as_ref().is_some_and(|request| {
                    !request.authority.authorized() || request.started.elapsed() >= CAPTURE_LIFETIME
                }) {
                    self.clear_ai_capture();
                }
                if self.capture.request.as_ref().is_some_and(|request| {
                    !request.authority.same_authorized(authority)
                        || !matches!(request.state, State::Finished(_))
                }) {
                    return Err(fail("capture_busy"));
                }
                let permit = ReadbackPermit::acquire().ok_or_else(|| fail("capture_busy"))?;
                let id = capture_commands::next_capture_id()?;
                self.capture.request = Some(Request {
                    id,
                    token: token.into(),
                    authority: authority.clone(),
                    revision,
                    view_revision,
                    view_key: key,
                    offscreen,
                    started: Instant::now(),
                    state: State::Queued(permit),
                });
                Ok(json!({"capture_id":id.to_string(),"status":"pending","view":view_name(key)}))
            }
            "viewport_capture_inspect" | "viewport_capture_pick" => {
                let picking = op == "viewport_capture_pick";
                let id = number(&args["capture_id"])
                    .filter(|_| map.len() == if picking { 3 } else { 1 })
                    .ok_or_else(|| fail("invalid_arguments"))?;
                let coordinates = if picking {
                    let coordinate = |key: &str| {
                        args[key]
                            .as_f64()
                            .filter(|value| (0.0..1.0).contains(value))
                            .ok_or_else(|| fail("invalid_coordinates"))
                    };
                    let (u, v) = (coordinate("u")?, coordinate("v")?);
                    Some((u, v))
                } else {
                    None
                };
                let request = self
                    .capture
                    .request
                    .as_ref()
                    .ok_or_else(|| fail("capture_not_found"))?;
                if request.token != token || !request.authority.same_authorized(authority) {
                    return Err(fail("capture_not_owned"));
                }
                if request.id != id {
                    return Err(fail("capture_not_found"));
                }
                if request.started.elapsed() >= CAPTURE_LIFETIME {
                    self.clear_ai_capture();
                    return Err(fail("capture_expired"));
                }
                if picking && request.offscreen.is_some() {
                    return Err(fail("player_view_grounding_unsupported"));
                }
                if picking || !matches!(request.state, State::Finished(Err(_))) {
                    self.check_capture(request).map_err(fail)?;
                }
                match &request.state {
                    State::Finished(Ok(image)) if request.offscreen.is_some() => {
                        let mut image = image.clone();
                        image["capture_id"] = json!(id.to_string());
                        Ok(image)
                    }
                    State::Finished(Ok(image)) => {
                        let key = request.view_key;
                        let view = self.capture.slot(key).view.expect("checked capture view");
                        let metadata =
                            self.capture_metadata(key, view, &image["source_pixel_rect"]);
                        let mut image = image.clone();
                        image
                            .as_object_mut()
                            .expect("thumbnail object")
                            .extend(metadata);
                        image["capture_id"] = json!(id.to_string());
                        if let Some((u, v)) = coordinates {
                            if view.player_view && view.runtime_frame.is_some() {
                                let position = capture_commands::sample_position(&image, u, v)?;
                                return self.pick_game_capture(view, position, image);
                            }
                            if let Some(reason) = view.grounding_refusal() {
                                return Err(fail(reason));
                            }
                            let position = capture_commands::sample_position(&image, u, v)?;
                            if !view.viewport_rect.contains(position) {
                                return Err(fail("invalid_geometry"));
                            }
                            let preview = self
                                .current_animation_preview()
                                .map(|preview| &preview.projection)
                                .or_else(|| self.preview.as_ref().ok())
                                .ok_or_else(|| fail("invalid_geometry"))?;
                            let picked = preview.capture_pick_at(
                                &self.meshes,
                                view.matrices,
                                view.viewport_rect,
                                position,
                            );
                            image
                                .as_object_mut()
                                .expect("thumbnail object")
                                .remove("image_base64");
                            image["status"] = json!(if picked.is_some() { "hit" } else { "miss" });
                            // An ID of another open scene could name an object
                            // of this one: say whose it is instead.
                            let other = picked
                                .as_ref()
                                .and_then(|(id, _)| self.other_scene_file(id))
                                .map(str::to_owned);
                            image["object_id"] = json!(picked
                                .as_ref()
                                .map(|(id, _)| id)
                                .filter(|_| other.is_none()));
                            if let Some(file) = other {
                                image["open_scene"] = json!(file);
                            }
                            if let Some((_, Some(surface))) = picked {
                                image["world_point"] = json!(surface.position);
                                image["world_normal"] = json!(surface.normal);
                            }
                            image["domain"] = json!("scene_geometry");
                        }
                        Ok(image)
                    }
                    _ if picking => Err(fail("capture_unavailable")),
                    State::Finished(Err(reason)) => Ok(json!({
                        "capture_id":id.to_string(),"status":"failed","reason":reason,
                        "view":view_name(request.view_key),
                    })),
                    _ => Ok(json!({
                        "capture_id":id.to_string(),"status":"pending","view":view_name(request.view_key),
                    })),
                }
            }
            _ => Err(fail("unsupported_operation")),
        }
    }

    fn capture_metadata(
        &self,
        key: ViewKey,
        view: View,
        source: &Value,
    ) -> serde_json::Map<String, Value> {
        let camera = view.camera.map(|state| {
            json!({
                "target":state.target,"yaw":state.yaw,"pitch":state.pitch,
                "distance":state.distance,"orthographic":state.orthographic
            })
        });
        let game = view.player_view.then(|| self.game_pick_frame(view));
        let reason = match game {
            Some(result) => result.err(),
            None => view.grounding_refusal(),
        };
        let Value::Object(mut fields) = json!({
            "view":view_name(key),
            "view_revision":self.capture.slot(key).view_revision.to_string(),
            "camera":camera,
            "view_matrix":view.matrices.0,
            "projection_matrix":view.matrices.1,
            "matrix_convention":"column_major; right_handed; depth_zero_to_one",
            "can_control":false,
            "display_mode":if view.runtime_frame.is_some() {"runtime"} else {"authored"},
            "runtime_visible":view.runtime_frame.is_some(),
            "runtime_authored_revision":view.runtime_frame.map(|(key, _, _)| key.authored_revision.to_string()),
            "runtime_tick":view.runtime_frame.map(|(_, tick, _)| tick.to_string()),
            "runtime_stale":view.runtime_stale,
            "asset_revision":view.asset_revision.map(|revision| revision.to_string()),
            "view_mode":if view.player_view {"player"} else {"scene"},
            "grounding":{"status":if reason.is_some() {"unsupported"} else {"available"},
                "reason":reason, "domain":"scene_geometry",
                "excluded":["gizmos","HUD","outlines","light_icons","camera_icons","audio_icons","grid"],
                "surface_fields":{"position":"world_point","normal":"world_normal","optional":true},
                "pixel_provenance_guaranteed":false}
        }) else {
            unreachable!()
        };
        if let Some(Ok(frame)) = game {
            fields.insert(
                "runtime_run_id".into(),
                json!(self.runtime.reported_run_id(frame.key, Some(frame))),
            );
            fields.insert(
                "runtime_commit_revision".into(),
                json!(frame.commit_revision.to_string()),
            );
            fields.get_mut("grounding").expect("grounding metadata")["domain"] =
                json!("game_geometry");
        }
        let metrics = match key {
            ViewKey::Scene | ViewKey::Scene2 | ViewKey::Scene3 | ViewKey::Scene4 => {
                self.view.navigation.metrics.as_ref()
            }
            ViewKey::Game => self.game_view.navigation.metrics.as_ref(),
            ViewKey::CameraPreview | ViewKey::MaterialPreview | ViewKey::ModelPreview => None,
        };
        if let Some(metrics) = metrics
            .and_then(|metrics| metrics.lock().ok())
            .filter(|metrics| metrics.frames > 0)
        {
            fields.insert(
                "draw_calls".into(),
                json!({"scene":metrics.draw_calls,"shadow":metrics.shadow_draw_calls}),
            );
        }
        if key == ViewKey::Scene && self.views_refusal().is_none() {
            fields.insert("saved_views".into(), json!(self.saved_view_names()));
        }
        if let Some(preview) = self
            .current_animation_preview()
            .filter(|_| view.animation_preview)
        {
            fields.insert("animation_preview".into(), preview.observation());
            fields.insert("display_mode".into(), json!("animation_preview"));
        }
        if let (Some(camera), Some(content)) = (view.transform_camera, view.player_content) {
            let crop_axis = |origin: &str, extent: &str, min: f32, max: f32| {
                let origin = source[origin].as_u64().unwrap_or(0) as f32;
                let size = source[extent].as_u64().unwrap_or(1).max(1) as f32;
                let edge =
                    |point: f32| (((point * view.dpi).round() - origin) / size).clamp(0., 1.);
                let start = edge(min);
                (start, edge(max) - start)
            };
            let (x, w) = crop_axis("x", "width", content.min.x, content.max.x);
            let (y, h) = crop_axis("y", "height", content.min.y, content.max.y);
            let mut observed = json!(camera);
            observed["type"] = json!(camera.projection.mode());
            if !source.is_null() {
                observed["content_rect"] = json!([x, y, w, h]);
            }
            fields.insert("player_camera".into(), observed);
        }
        fields
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};

    #[test]
    fn animator_preview_samples_loop_endpoint_and_does_not_relabel_a_stale_view() {
        use rot_assets::fixtures::{animated_glb, AnimatedFixture};
        use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let model_path = folder.path().join("rig.glb");
        ComponentScene::from_legacy(&Session::new(Scene::empty("preview")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        std::fs::write(&model_path, animated_glb(AnimatedFixture::default())).unwrap();
        let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
        assets.import_glb_at(0, "rig", "rig.glb").unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.meshes = assets.mesh_snapshots();
        editor.textures = assets.texture_snapshots();
        editor.assets = Some(assets.project_snapshot());
        let first = editor.place_model("rig", Some("First"), None).unwrap();
        let second = editor.place_model("rig", Some("Second"), None).unwrap();
        editor.save();
        let original = editor.session.scene().clone();
        let file = std::fs::read(&path).unwrap();
        let animator = |owner: &str| {
            let object = original
                .objects
                .iter()
                .find(|object| object.id == owner)
                .unwrap();
            let component = object
                .components
                .iter()
                .find(|component| matches!(component.kind, Component::Animator { .. }))
                .unwrap();
            let Component::Animator { binding, .. } = &component.kind else {
                unreachable!()
            };
            assert!(binding.looping);
            (component.id.clone(), binding.targets["Rig/Arm"].clone())
        };
        let (component, arm) = animator(&first);
        let (_, other_arm) = animator(&second);
        let projection = editor.preview.as_ref().unwrap();
        let draw_for = |id: &str| {
            projection
                .scene()
                .objects
                .iter()
                .position(|object| object.id == id)
                .unwrap()
        };
        let first_draw = draw_for(&arm);
        let second_draw = draw_for(&other_arm);
        let committed = projection.draw_matrices().to_vec();
        let mut request = json!({"expected_session_token":"scene", "expected_revision":"2",
            "expected_asset_revision":"1", "owner_id":first, "component_id":component,
            "preview_seconds":2.0});
        let mut step = request.clone();
        step.as_object_mut().unwrap().remove("preview_seconds");
        step["preview_key"] = json!("next");
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &step)["error"]["code"],
            "stale_preview"
        );
        let reply = editor.ai_command("scene", "scene_animation_set", &request);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["revision"], "2");
        assert_eq!(reply["result"]["animation_preview"]["seconds"], 2.0);
        let preview = editor.current_animation_preview().unwrap();
        let matrices = preview.projection.draw_matrices();
        assert_eq!(
            matrices[first_draw].w_axis.x - committed[first_draw].w_axis.x,
            2.0
        );
        assert_eq!(matrices[second_draw], committed[second_draw]);
        assert_eq!(editor.session.scene(), &original);
        assert_eq!(std::fs::read(&path).unwrap(), file);
        let detail = editor.ai_command(
            "scene",
            "scene_components_inspect",
            &json!({
                "object_id":first, "component_id":component
            }),
        );
        assert_eq!(
            detail["result"]["animation_preview"],
            reply["result"]["animation_preview"]
        );

        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 200.));
        let painted = View {
            rect,
            viewport_rect: rect,
            screen: rect,
            dpi: 1.0,
            matrices: Default::default(),
            camera: None,
            player_content: None,
            transform_camera: None,
            animation_preview: true,
            scene_revision: editor.session.revision(),
            asset_revision: Some(1),
            epoch: editor.capture.epoch,
            runtime_frame: None,
            runtime_stale: false,
            player_view: false,
        };
        editor.capture.scene.view = Some(painted);
        let authority = Authority::test_approved();
        let viewport = |editor: &mut ComponentWorkspace| {
            editor.ai_capture_command(&authority, "scene", "viewport_inspect", &json!({}))
        };
        assert_eq!(
            viewport(&mut editor)["result"]["display_mode"],
            "animation_preview"
        );

        request["preview_seconds"] = json!(3.0);
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &request)["ok"],
            false
        );
        assert_eq!(editor.current_animation_preview().unwrap().seconds, 2.0);
        let epoch = editor.capture.epoch;
        request["preview_seconds"] = json!(2.0);
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &request)["result"]["changed"],
            false
        );
        assert_eq!(editor.capture.epoch, epoch);
        let endpoint = editor.ai_command("scene", "scene_animation_set", &step);
        assert_eq!(endpoint["result"]["changed"], false);
        assert_eq!(
            endpoint["result"]["animation_preview"]["next_key_seconds"],
            Value::Null
        );
        assert_eq!(editor.capture.epoch, epoch);

        step["preview_key"] = json!("previous");
        let previous = editor.ai_command("scene", "scene_animation_set", &step);
        assert_eq!(previous["result"]["animation_preview"]["seconds"], 1.0);
        assert_eq!(
            previous["result"]["animation_preview"]["previous_key_seconds"],
            0.0
        );
        assert_eq!(previous["result"]["changed"], true);
        assert_eq!(previous["result"]["revision"], "2");
        step["preview_key"] = json!("next");
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &step)["result"]["animation_preview"]
                ["seconds"],
            2.0
        );
        assert_eq!(editor.session.scene(), &original);

        editor.capture.scene.view = Some(View {
            epoch: editor.capture.epoch,
            ..painted
        });
        assert_eq!(
            viewport(&mut editor)["result"]["display_mode"],
            "animation_preview"
        );

        std::fs::write(
            &model_path,
            animated_glb(AnimatedFixture {
                end_x: 6.0,
                ..Default::default()
            }),
        )
        .unwrap();
        assets.refresh_glb_at(1, "rig").unwrap();
        editor.assets = Some(assets.project_snapshot());
        assert_eq!(viewport(&mut editor)["error"]["code"], "stale_view");
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &request)["error"]["code"],
            "stale_asset_revision"
        );
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &step)["error"]["code"],
            "stale_asset_revision"
        );
        step["expected_revision"] = json!("1");
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &step)["error"]["code"],
            "stale_revision"
        );
        editor.validate_animation_preview();
        request["expected_asset_revision"] = json!("2");
        let reply = editor.ai_command("scene", "scene_animation_set", &request);
        assert_eq!(reply["ok"], true, "{reply}");
        let matrices = editor
            .current_animation_preview()
            .unwrap()
            .projection
            .draw_matrices();
        assert_eq!(
            matrices[first_draw].w_axis.x - committed[first_draw].w_axis.x,
            6.0
        );
        assert_eq!(matrices[second_draw], committed[second_draw]);
        editor.select(Some(second));
        assert!(editor.current_animation_preview().is_none());
        request["preview_seconds"] = json!(1.0);
        assert_eq!(
            editor.ai_command("scene", "scene_animation_set", &request)["ok"],
            true
        );
        editor.command(crate::workspace::Action::Undo);
        assert!(editor.current_animation_preview().is_none());
        assert_eq!(editor.session.revision(), 3);
        assert_eq!(std::fs::read(&path).unwrap(), file);
    }

    #[test]
    fn sphere_collider_radius_drag_uses_the_grouped_world_scale_and_preserves_center() {
        use crate::workspace::Action;
        use glam::{DMat4, DVec3};
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentSession, ObjectNode,
        };
        use rot_scene::{ColliderRole, ColliderShape, Transform};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("radius.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner = &mut scene.objects[0];
        let id = owner.id.clone();
        owner.parent = Some("stand".into());
        owner.transform.translation = [0.5, 0.0, 0.0];
        owner.components.push(ComponentInstance {
            id: "probe-sphere".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.25, 0.1, 0.0],
                shape: ColliderShape::Sphere { radius: 0.5 },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "stand".into(),
            name: "Stand".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [0., 2., 0.],
                rotation: [0., 0., std::f32::consts::FRAC_PI_2],
                scale: [2.; 3],
            },
            components: Vec::new(),
        });
        scene.save_new(&path).unwrap();

        for orthographic in [false, true] {
            let mut editor =
                ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
            editor.select(Some(id.clone()));
            editor.toggle_collider_mode("probe-sphere".into());
            let inspect = |editor: &mut ComponentWorkspace| {
                editor.ai_command(
                    "scene",
                    "scene_components_inspect",
                    &json!({
                        "object_id": id, "component_id": "probe-sphere",
                    }),
                )["result"]["collider_world"]
                    .clone()
            };
            let reference = inspect(&mut editor);
            assert_eq!(reference["radius"], 1.0);
            assert_eq!(reference["effective_enabled"], true);
            let center =
                DVec3::from_array(serde_json::from_value(reference["center"].clone()).unwrap());
            assert!(center.abs_diff_eq(DVec3::new(-0.2, 3.5, 0.0), 1e-6));
            editor.view.navigation.camera = Some(rot_render::CameraState {
                target: center.as_vec3().to_array(),
                yaw: 0.6,
                pitch: 0.3,
                distance: 6.0,
                orthographic,
            });
            editor.view.navigation.reset = false;
            let ctx = egui::Context::default();
            let draw = |editor: &mut ComponentWorkspace, events| {
                ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        editor.show_workspace(ui, true);
                    },
                )
                .textures_delta
                .clear();
            };
            draw(&mut editor, vec![]);
            let view = editor.capture.scene.view.unwrap();
            let matrix = view.matrices.0;
            let right = DVec3::new(
                matrix[0][0].into(),
                matrix[1][0].into(),
                matrix[2][0].into(),
            )
            .normalize();
            let view_projection =
                DMat4::from_cols_array_2d(&view.matrices.1.map(|c| c.map(f64::from)))
                    * DMat4::from_cols_array_2d(&matrix.map(|c| c.map(f64::from)));
            let screen_at = |radius| {
                let ndc = view_projection.project_point3(center + right * radius);
                view.viewport_rect.center()
                    + egui::vec2(
                        ndc.x as f32 * view.viewport_rect.width() * 0.5,
                        -ndc.y as f32 * view.viewport_rect.height() * 0.5,
                    )
            };
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let press = |editor: &mut ComponentWorkspace| {
                draw(editor, vec![egui::Event::PointerMoved(screen_at(1.0))]);
                draw(editor, vec![button(screen_at(1.0), true)]);
                assert!(editor.collider_tool.active());
            };
            press(&mut editor);
            draw(&mut editor, vec![egui::Event::PointerMoved(screen_at(1.6))]);
            assert_eq!(inspect(&mut editor), reference);
            assert_eq!(editor.session.revision(), 0);
            draw(&mut editor, vec![button(screen_at(1.6), false)]);
            assert_eq!(editor.session.revision(), 1);
            let after = inspect(&mut editor);
            assert!((after["radius"].as_f64().unwrap() - 1.6).abs() < 1e-5);
            assert_eq!(after["center"], reference["center"]);
            assert_eq!(after["local_offset"], reference["local_offset"]);
            assert_eq!(
                editor.session.scene().objects[0].transform,
                scene.objects[0].transform
            );
            editor.command(Action::Undo);
            assert_eq!(editor.session.scene(), &scene);
            press(&mut editor);
            draw(&mut editor, vec![egui::Event::PointerMoved(screen_at(1.8))]);
            draw(
                &mut editor,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            draw(&mut editor, vec![button(screen_at(1.8), false)]);
            assert!(!editor.collider_tool.active());
            assert_eq!(editor.session.revision(), 2);
            assert_eq!(editor.session.scene(), &scene);
        }
    }

    #[test]
    fn collider_face_drag_owns_the_viewport_and_commits_one_exact_component() {
        use crate::workspace::Action;
        use glam::{DMat4, DVec3};
        use rot_scene::component_scene::{Component, ComponentInstance, ComponentSession};
        use rot_scene::{ColliderRole, ColliderShape};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collider.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let object = &mut scene.objects[0];
        object.transform.scale = [2.0, 0.8, 1.25];
        object.transform.rotation[1] = 0.3;
        for (id, role, center) in [
            ("edited-box", ColliderRole::Blocker, [0.25, 0.0, 0.0]),
            ("other-box", ColliderRole::Sensor, [0.0, 0.0, 3.0]),
        ] {
            object.components.push(ComponentInstance {
                id: id.into(),
                enabled: true,
                kind: Component::Collider {
                    role,
                    offset: center,
                    shape: ColliderShape::Box {
                        half_extents: [0.5; 3],
                    },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            });
        }
        let object_id = object.id.clone();
        scene.save_new(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(Some(object_id.clone()));
        editor.toggle_collider_mode("edited-box".into());
        let authored = &scene.objects[0].components[1];
        let local = super::super::component_collider::collider_component(authored).unwrap();
        let Ok(super::super::component_collider::WorldCollider::Box(world)) =
            editor.collider_for_viewport(0, local)
        else {
            panic!("fixture box must resolve");
        };
        editor.view.navigation.camera = Some(rot_render::CameraState {
            target: world.center.as_vec3().to_array(),
            yaw: 0.54,
            pitch: 0.38,
            distance: 6.0,
            orthographic: true,
        });
        editor.view.navigation.reset = false;
        let ctx = egui::Context::default();
        let authority = Authority::test_approved();
        let draw = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, true);
                },
            );
            output.textures_delta.clear();
        };
        draw(&mut editor, vec![]);
        let view = editor.capture.scene.view.unwrap();
        let camera = DMat4::from_cols_array_2d(&view.matrices.0.map(|col| col.map(f64::from)));
        let projection = DMat4::from_cols_array_2d(&view.matrices.1.map(|col| col.map(f64::from)));
        let direction = world.rotation * DVec3::X;
        let pos = |local_delta: f64| {
            let ndc = (projection * camera).project_point3(
                world.center + direction * (world.half_extents.x + local_delta * 2.0),
            );
            view.viewport_rect.center()
                + egui::vec2(
                    ndc.x as f32 * view.viewport_rect.width() * 0.5,
                    -ndc.y as f32 * view.viewport_rect.height() * 0.5,
                )
        };
        let button = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let press = |editor: &mut ComponentWorkspace| {
            draw(editor, vec![egui::Event::PointerMoved(pos(0.0))]);
            draw(editor, vec![button(pos(0.0), true)]);
            assert!(
                editor.collider_tool.active(),
                "did not acquire the actual +X face"
            );
        };
        let inspect = |editor: &mut ComponentWorkspace| {
            editor.ai_command(
                "scene",
                "scene_components_inspect",
                &json!({
                    "object_id":object_id, "component_id":"edited-box",
                }),
            )["result"]
                .clone()
        };
        press(&mut editor);
        draw(&mut editor, vec![button(pos(0.0), false)]);
        assert_eq!(editor.session.revision(), 0);
        assert!(editor.selection.contains(&object_id));
        press(&mut editor);
        draw(&mut editor, vec![egui::Event::PointerMoved(pos(0.5))]);
        assert_eq!(inspect(&mut editor)["component"], json!(authored));
        assert_eq!(inspect(&mut editor)["collider_world"]["status"], "resolved");
        assert_eq!(
            editor.ai_capture_command(&authority, "scene", "viewport_inspect", &json!({}))["error"]
                ["code"],
            "view_busy"
        );
        assert!(!editor.save());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        draw(&mut editor, vec![button(pos(0.5), false)]);
        assert_eq!(editor.session.revision(), 1);
        assert!(!editor.collider_tool.active());
        let committed = &editor.session.scene().objects[0];
        assert_eq!(committed.components[2], scene.objects[0].components[2]);
        let resized =
            super::super::component_collider::collider_component(&committed.components[1]).unwrap();
        let ColliderShape::Box { half_extents } = resized.shape else {
            unreachable!()
        };
        assert!((resized.offset[0] - 0.5).abs() < 1e-5);
        assert!((half_extents[0] - 0.75).abs() < 1e-5);
        assert!((resized.offset[0] - half_extents[0] + 0.25).abs() < 1e-6);
        assert_eq!(committed.transform, scene.objects[0].transform);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        press(&mut editor);
        draw(&mut editor, vec![egui::Event::PointerMoved(pos(0.4))]);
        draw(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        draw(&mut editor, vec![button(pos(0.4), false)]);
        assert!(!editor.collider_tool.active());
        assert_eq!(editor.session.revision(), 2);
        assert_eq!(editor.session.scene(), &scene);
        assert!(editor.selection.contains(&object_id));
        assert_eq!(editor.collider_tool.mode(), Some("edited-box"));

        press(&mut editor);
        draw(&mut editor, vec![button(pos(0.0), false)]);
        assert_eq!(editor.session.revision(), 2);
    }

    #[test]
    fn viewport_move_handles_preview_descendants_and_cancel_without_mutating_authored_state() {
        use crate::workspace::Action;
        use glam::{DMat4, DQuat, DVec3};
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentSession, ObjectNode,
        };
        use rot_scene::{LightKind, Transform};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].parent = Some("wrapper".into());
        scene.objects[0].transform.rotation[2] = 0.45;
        scene.objects[1].parent = Some(scene.objects[0].id.clone());
        scene.objects[1].components.push(ComponentInstance {
            id: "bulb".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.; 3],
                intensity: 1.,
                kind: LightKind::Point {
                    range: 5.,
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "wrapper".into(),
            name: "Wrapper".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                rotation: [0., 0.4, 0.1],
                scale: [1.8, 0.8, 0.6],
                ..Default::default()
            },
            components: Vec::new(),
        });
        let world = scene.world_matrices().unwrap();
        assert!(Transform::try_from_affine(world[0]).is_err());
        scene.save_new(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.selection = scene.objects[..3]
            .iter()
            .map(|object| object.id.clone())
            .collect();
        editor.selection_anchor = Some(scene.objects[0].id.clone());
        editor.rebuild_draft();
        editor.set_view_flag(
            super::super::Flag::Locked,
            true,
            vec![scene.objects[2].id.clone()],
        );
        let center = (world[0].w_axis.truncate() + world[2].w_axis.truncate()) / 2.;
        editor.view.navigation.camera = Some(rot_render::CameraState {
            target: center.as_vec3().to_array(),
            yaw: 0.4,
            pitch: 0.32,
            distance: 8.,
            orthographic: true,
        });
        editor.view.navigation.reset = false;
        let ctx = egui::Context::default();
        let authority = Authority::test_approved();
        let frame = |editor: &mut ComponentWorkspace, focused, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, true);
                },
            );
            output.textures_delta.clear();
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut editor, true, vec![]);
        frame(&mut editor, true, vec![key(egui::Key::W)]);
        assert!(editor.transform_tool.enabled);
        let view = editor.capture.scene.view.unwrap();
        let rect = view.viewport_rect;
        let projection = DMat4::from_cols_array_2d(&view.matrices.1.map(|c| c.map(f64::from)));
        let camera = DMat4::from_cols_array_2d(&view.matrices.0.map(|c| c.map(f64::from)));
        let pixels_to_world = ((projection * camera * center.extend(1.)).w / projection.x_axis.x)
            * 2.
            / f64::from(rect.width());
        let coord = |axis: DVec3, pixels: f64| {
            let ndc =
                (projection * camera).project_point3(center + axis * pixels_to_world * pixels);
            rect.center()
                + egui::vec2(
                    ndc.x as f32 * rect.width() / 2.,
                    -ndc.y as f32 * rect.height() / 2.,
                )
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let press = |editor: &mut ComponentWorkspace, start| {
            frame(editor, true, vec![egui::Event::PointerMoved(start)]);
            frame(editor, true, vec![button(start, true)]);
            assert!(
                editor.transform_tool.active(),
                "failed to press actual Move handle at {start:?}"
            );
        };
        let start = coord(DVec3::X, 42.);
        let end = coord(DVec3::X, 90.);
        press(&mut editor, start);
        frame(&mut editor, true, vec![button(start, false)]);
        assert_eq!(editor.session.revision(), 0);

        press(&mut editor, start);
        frame(&mut editor, true, vec![egui::Event::PointerMoved(end)]);
        let transient = editor.transform_tool.preview().unwrap();
        let base = editor.preview.as_ref().unwrap();
        let delta =
            (transient.draw_matrices()[0].w_axis - base.draw_matrices()[0].w_axis).truncate();
        assert!(delta.x.abs() > 0.1 && delta.y.abs() < 1e-5 && delta.z.abs() < 1e-5);
        assert_eq!(
            transient.draw_matrices()[1].w_axis,
            base.draw_matrices()[1].w_axis + delta.extend(0.)
        );
        let light = |preview: &rot_render::component_preview::ComponentPreview| {
            glam::Vec3::from_array(
                preview
                    .scene()
                    .lighting
                    .light("bulb")
                    .unwrap()
                    .transform
                    .translation,
            )
        };
        assert_eq!(light(transient), light(base) + delta);
        #[cfg(target_os = "linux")]
        {
            editor.prefab_refresh_pending = true;
            editor.reconcile_prefabs();
            assert!(editor.prefab_refresh_pending);
        }
        assert!(editor.capture.scene.view.is_none());
        let report = editor.ai_command("scene", "scene_inspect", &json!({}));
        assert_eq!(report["result"]["drafts_pending"], true);
        assert_eq!(
            report["result"]["objects"][0]["transform"],
            json!(scene.objects[0].transform)
        );
        let inspect =
            editor.ai_capture_command(&authority, "scene", "viewport_inspect", &json!({}));
        assert_eq!(inspect["error"]["code"], "view_busy");
        let edit = editor.ai_command(
            "scene",
            "scene_rename",
            &json!({
                "expected_session_token":"scene","expected_revision":"0",
                "object_id":scene.objects[0].id,"name":"Ignored"
            }),
        );
        assert_eq!(edit["error"]["code"], "drafts_pending");
        editor.command(Action::CreateCube);
        assert!(!editor.save());
        assert_eq!(editor.session.scene(), &scene);

        let release = coord(DVec3::X, 110.);
        frame(&mut editor, true, vec![button(release, false)]);
        assert!(!editor.transform_tool.active());
        assert!(editor.capture.scene.view.is_none());
        assert_eq!(editor.session.revision(), 1);
        let committed = editor.session.scene().world_matrices().unwrap();
        let final_delta = committed[0].w_axis.truncate() - world[0].w_axis.truncate();
        assert!(final_delta.x > f64::from(delta.x) + 0.1);
        for index in 0..3 {
            assert!(
                (committed[index].w_axis.truncate() - world[index].w_axis.truncate())
                    .abs_diff_eq(final_delta, 1e-5)
            );
        }
        assert_eq!(
            editor.session.scene().objects[1].transform,
            scene.objects[1].transform
        );
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        assert!(matches!(
            editor.session.undo(editor.session.revision()),
            Err(rot_scene::SceneError::NoUndo)
        ));

        let revision = editor.session.revision();
        editor.transform_tool.local = true;
        let world_x = (DQuat::from_rotation_z(0.1_f32.into())
            * DQuat::from_rotation_y(0.4_f32.into())
            * DQuat::from_rotation_z(0.45_f32.into()))
            * DVec3::X;
        let start = coord(world_x, 42.);
        let end = coord(world_x, 90.);
        press(&mut editor, start);
        frame(&mut editor, true, vec![egui::Event::PointerMoved(end)]);
        let local_displacement = (editor.transform_tool.preview().unwrap().draw_matrices()[0]
            .w_axis
            - editor.preview.as_ref().unwrap().draw_matrices()[0].w_axis)
            .truncate()
            .as_dvec3();
        assert!(
            local_displacement.length() > 0.1 && local_displacement.cross(world_x).length() < 1e-5
        );
        frame(&mut editor, true, vec![key(egui::Key::Escape)]);
        frame(&mut editor, true, vec![button(end, false)]);
        assert!(!editor.transform_tool.active());
        assert_eq!(editor.session.revision(), revision);
        press(&mut editor, start);
        frame(&mut editor, true, vec![egui::Event::PointerMoved(end)]);
        frame(&mut editor, false, vec![button(end, false)]);
        assert!(!editor.transform_tool.active());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), revision);
        #[cfg(target_os = "linux")]
        assert!(!editor.prefab_refresh_pending);

        editor.set_view_flag(
            super::super::Flag::Hidden,
            true,
            vec![scene.objects[2].id.clone()],
        );
        frame(&mut editor, true, vec![egui::Event::PointerMoved(start)]);
        assert_eq!(
            editor.error.as_deref(),
            Some(crate::strings::Text::ComponentTransformHidden.plain())
        );
        frame(&mut editor, true, vec![button(start, true)]);
        assert!(!editor.transform_tool.active());
        frame(&mut editor, true, vec![button(start, false)]);
        assert_eq!(editor.session.revision(), revision);
    }

    #[test]
    fn viewport_rotate_and_scale_handles_stage_then_commit_exact_draw_and_sun() {
        use crate::{manipulation::Tool, workspace::Action};
        use glam::{DMat4, DVec3};
        use rot_scene::component_scene::{Component, ComponentInstance, ComponentSession};
        use rot_scene::{LightKind, ShadowQuality, SunShadow, Transform};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].transform = Transform::default();
        scene.objects[1].parent = Some(owner.clone());
        scene.objects[1].transform.rotation = [0.5, 0.2, 0.];
        let shadows = SunShadow {
            enabled: true,
            quality: ShadowQuality::High,
            depth_bias_texels: 0.2,
            normal_bias_texels: 1.4,
            softness: 0.0,
        };
        scene.objects[1].components.push(ComponentInstance {
            id: "child-sun".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.; 3],
                intensity: 2.,
                kind: LightKind::Directional { shadow: shadows },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        });
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.select(Some(owner.clone()));
        editor.view.navigation.camera = Some(rot_render::CameraState {
            target: [0.; 3],
            yaw: 0.4,
            pitch: 0.32,
            distance: 8.,
            orthographic: true,
        });
        editor.view.navigation.reset = false;
        editor.transform_tool.snap = true;

        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
            let release = events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerButton { pressed: false, .. }));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, true);
                    if release && ctx.current_pass_index() == 0 {
                        ctx.request_discard("repeat layout on the handle release frame");
                    }
                },
            );
            if release {
                assert_eq!(output.platform_output.num_completed_passes, 2);
            }
            output.textures_delta.clear();
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let sun = |view: &rot_render::component_preview::ComponentPreview| {
            view.scene().lighting.light("child-sun").unwrap().clone()
        };
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::E)]);
        assert!(editor.transform_tool.enabled && editor.transform_tool.tool == Tool::Rotate);
        let rect = editor.capture.scene.view.unwrap().viewport_rect;
        let press = |editor: &mut ComponentWorkspace, start| {
            frame(editor, vec![egui::Event::PointerMoved(start)]);
            frame(editor, vec![button(start, true)]);
            assert!(
                editor.transform_tool.active(),
                "handle did not take pointer at {start:?}"
            );
        };
        let before = sun(editor.preview.as_ref().unwrap());
        let start = rect.center() + egui::vec2(84., 0.);
        let end = rect.center() + egui::vec2(56., 61.);
        press(&mut editor, start);
        frame(&mut editor, vec![egui::Event::PointerMoved(end)]);
        let transient = editor.transform_tool.preview().unwrap();
        let staged_draws = transient.draw_matrices().to_vec();
        let staged_sun = sun(transient);
        assert_ne!(staged_sun.transform.rotation, before.transform.rotation);
        assert_eq!(staged_sun.kind, before.kind);
        assert_eq!(editor.session.scene(), &scene);
        frame(&mut editor, vec![button(end, false)]);
        assert_eq!(editor.session.revision(), 1);
        let drawn = editor.preview.as_ref().unwrap();
        assert_eq!(drawn.draw_matrices(), staged_draws);
        assert_eq!(sun(drawn), staged_sun);
        assert_eq!(editor.session.scene().objects[1], scene.objects[1]);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        frame(&mut editor, vec![key(egui::Key::R)]);
        assert_eq!(editor.transform_tool.tool, Tool::Scale);
        let view = editor.capture.scene.view.unwrap();
        let camera = DMat4::from_cols_array_2d(&view.matrices.0.map(|c| c.map(f64::from)));
        let projection = DMat4::from_cols_array_2d(&view.matrices.1.map(|c| c.map(f64::from)));
        let px = 2. / (projection.x_axis.x * f64::from(rect.width()));
        let point = |length| {
            let ndc = (projection * camera).project_point3(DVec3::X * px * length);
            rect.center()
                + egui::vec2(
                    ndc.x as f32 * rect.width() / 2.,
                    -ndc.y as f32 * rect.height() / 2.,
                )
        };
        let start = point(46.);
        let end = point(73.);
        press(&mut editor, start);
        frame(&mut editor, vec![egui::Event::PointerMoved(end)]);
        let staged = editor
            .transform_tool
            .preview()
            .unwrap()
            .draw_matrices()
            .to_vec();
        assert_eq!(editor.session.scene(), &scene);
        frame(&mut editor, vec![button(end, false)]);
        assert_eq!(editor.session.revision(), 3);
        assert_eq!(editor.preview.as_ref().unwrap().draw_matrices(), staged);
        let scale = editor.session.scene().objects[0].transform.scale;
        assert_eq!(scale, [1.6, 1., 1.]);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        press(&mut editor, start);
        let crossed = point(-40.);
        frame(&mut editor, vec![egui::Event::PointerMoved(crossed)]);
        assert!(!editor.transform_tool.active());
        assert_eq!(
            editor.error.as_deref(),
            Some(crate::strings::Text::ComponentScalePositive.plain())
        );
        frame(&mut editor, vec![button(crossed, false)]);
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 4);
        assert!(editor.selection.contains(&owner));
        assert_eq!(
            editor.error.as_deref(),
            Some(crate::strings::Text::ComponentScalePositive.plain())
        );
    }

    #[test]
    fn viewport_inspect_reports_the_views_scene_and_shadow_draw_calls() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.scene.json");
        let legacy = Session::new(Scene::demo()).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut workspace = ComponentWorkspace::new(
            path.clone(),
            rot_scene::component_scene::ComponentSession::open(&path).unwrap(),
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 200.));
        workspace.capture.scene.view = Some(View {
            rect,
            viewport_rect: rect,
            screen: rect,
            dpi: 1.0,
            matrices: Default::default(),
            camera: None,
            player_content: None,
            transform_camera: None,
            animation_preview: false,
            scene_revision: workspace.session.revision(),
            asset_revision: None,
            epoch: workspace.capture.epoch,
            runtime_frame: None,
            runtime_stale: false,
            player_view: false,
        });
        let metrics = rot_render::MetricsHandle::default();
        workspace.set_metrics(Some(metrics.clone()));
        let owner = Authority::test_approved();
        let inspect = |workspace: &mut ComponentWorkspace| {
            workspace
                .capture_command(&owner, "scene", "viewport_inspect", &json!({}))
                .unwrap()
        };
        assert!(
            inspect(&mut workspace).get("draw_calls").is_none(),
            "a view that has not drawn reports none"
        );
        {
            let mut metrics = metrics.lock().unwrap();
            metrics.frames = 12;
            metrics.draw_calls = 3;
            metrics.shadow_draw_calls = 8;
        }
        assert_eq!(
            inspect(&mut workspace)["draw_calls"],
            json!({"scene":3,"shadow":8})
        );
    }

    #[test]
    fn a_game_view_that_is_not_showing_says_how_a_person_shows_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.scene.json");
        let legacy = Session::new(Scene::demo()).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut workspace = ComponentWorkspace::new(
            path.clone(),
            rot_scene::component_scene::ComponentSession::open(&path).unwrap(),
        );
        let owner = Authority::test_approved();
        let token = "one-incarnation";
        let start = json!({
            "view":"game",
            "expected_session_token":token,
            "expected_revision":workspace.session.revision().to_string(),
            "expected_view_revision":workspace.capture.game.view_revision.to_string(),
        });
        for (op, args) in [
            ("viewport_inspect", json!({"view":"game"})),
            ("viewport_capture_start", start),
        ] {
            let (code, message) = workspace
                .capture_command(&owner, token, op, &args)
                .unwrap_err();
            assert_eq!(code, "viewport_unavailable", "{op}");
            assert!(message.contains("Game tab"), "{op}: {message}");
            assert!(message.contains("Window > Game"), "{op}: {message}");
        }
    }

    #[test]
    fn capture_owner_and_expiration_release_the_readback_permit() {
        let _owner = capture_commands::CAPTURE_TEST_OWNER.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.scene.json");
        let legacy = Session::new(Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut workspace = ComponentWorkspace::new(
            path.clone(),
            rot_scene::component_scene::ComponentSession::open(&path).unwrap(),
        );
        let rect = egui::Rect::from_min_size(egui::pos2(20., 30.), egui::vec2(320., 200.));
        workspace.capture.scene.view = Some(View {
            rect,
            viewport_rect: rect,
            screen: rect,
            dpi: 1.,
            matrices: Default::default(),
            camera: None,
            player_content: None,
            transform_camera: None,
            animation_preview: false,
            scene_revision: workspace.session.revision(),
            asset_revision: workspace
                .assets
                .as_ref()
                .map(rot_assets::AssetStore::revision),
            epoch: workspace.capture.epoch,
            runtime_frame: None,
            runtime_stale: false,
            player_view: false,
        });
        // A request remains pinned to Game when focus moves or Scene changes.
        let mut game = workspace.capture.scene.view.unwrap();
        game.player_view = true;
        game.player_content = Some(game.rect);
        workspace.capture.update(ViewKey::Game, Some(game));
        let game_args = json!({
            "view":"game",
            "expected_session_token":"one-incarnation",
            "expected_revision":workspace.session.revision().to_string(),
            "expected_view_revision":workspace.capture.game.view_revision.to_string(),
        });
        let game_owner = Authority::test_approved();
        let started = workspace
            .capture_command(
                &game_owner,
                "one-incarnation",
                "viewport_capture_start",
                &game_args,
            )
            .unwrap();
        assert_eq!(started["view"], "game");
        assert_eq!(
            workspace.capture.request.as_ref().unwrap().view_key,
            ViewKey::Game
        );
        assert_eq!(
            workspace
                .capture_command(
                    &game_owner,
                    "one-incarnation",
                    "viewport_inspect",
                    &json!({})
                )
                .unwrap()["view"],
            "scene"
        );
        let inspect_game = workspace
            .capture_command(
                &game_owner,
                "one-incarnation",
                "viewport_inspect",
                &json!({"view":"game"}),
            )
            .unwrap();
        assert_eq!(
            inspect_game["grounding"]["reason"],
            "player_view_grounding_unsupported"
        );
        assert!(workspace
            .check_capture(workspace.capture.request.as_ref().unwrap())
            .is_ok());
        workspace.capture.update(ViewKey::Game, None);
        assert_eq!(
            workspace.check_capture(workspace.capture.request.as_ref().unwrap()),
            Err("stale_capture")
        );
        workspace.clear_ai_capture();

        // An editor incarnation can reuse its guard token for a new peer.
        let token = "one-incarnation";
        let previous = Authority::test_approved();
        let current = Authority::test_approved();
        let args = json!({
            "expected_session_token":token,
            "expected_revision":workspace.session.revision().to_string(),
            "expected_view_revision":"0",
        });
        let started = workspace
            .capture_command(&previous, token, "viewport_capture_start", &args)
            .unwrap();
        let inspect = json!({"capture_id":started["capture_id"]});
        assert_eq!(
            workspace
                .capture_command(&current, token, "viewport_capture_inspect", &inspect)
                .unwrap_err()
                .0,
            "capture_not_owned"
        );
        assert_eq!(
            workspace
                .capture_command(&current, token, "viewport_capture_start", &args)
                .unwrap_err()
                .0,
            "capture_busy"
        );
        let (sender, receiver) = mpsc::channel();
        let worker_permit = match std::mem::replace(
            &mut workspace.capture.request.as_mut().unwrap().state,
            State::Reading {
                receiver,
                frame: ReadbackFrame::default(),
                cancel: CancelOnDrop(Arc::new(AtomicBool::new(false))),
            },
        ) {
            State::Queued(permit) => permit,
            _ => panic!("capture must be queued"),
        };
        previous.revoke();
        workspace.retire_ai_capture();
        assert!(sender.send(Ok(json!({}))).is_err());
        assert_eq!(
            workspace
                .capture_command(&current, token, "viewport_capture_start", &args)
                .unwrap_err()
                .0,
            "capture_busy"
        );
        drop(worker_permit);
        assert!(workspace.capture.request.is_none());
        let started = workspace
            .capture_command(&current, token, "viewport_capture_start", &args)
            .unwrap();
        let inspect = json!({"capture_id":started["capture_id"]});
        workspace.capture.request.as_mut().unwrap().state =
            State::Finished(Ok(json!({"image_base64":"test_readback"})));
        let newcomer = Authority::test_approved();
        assert_eq!(
            workspace
                .capture_command(&newcomer, token, "viewport_capture_start", &args)
                .unwrap_err()
                .0,
            "capture_busy"
        );
        assert_eq!(
            workspace
                .capture_command(&newcomer, token, "viewport_capture_inspect", &inspect)
                .unwrap_err()
                .0,
            "capture_not_owned"
        );
        assert_eq!(
            workspace
                .capture_command(&current, token, "viewport_capture_inspect", &inspect)
                .unwrap()["image_base64"],
            "test_readback"
        );
        workspace.capture.request.as_mut().unwrap().started = Instant::now() - CAPTURE_LIFETIME;
        workspace
            .capture_command(&newcomer, token, "viewport_capture_start", &args)
            .unwrap();
        assert_eq!(
            workspace
                .capture_command(&current, token, "viewport_capture_inspect", &inspect)
                .unwrap_err()
                .0,
            "capture_not_owned"
        );
    }
}
