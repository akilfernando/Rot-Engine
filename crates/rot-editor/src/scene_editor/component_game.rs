//! The Game pane presents an authored or running draw frame and its game UI.
use super::*;
use crate::behavior_worker::Frame;
#[cfg(any(unix, windows))]
use crate::behavior_worker::RunKey;
use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_S, SPACE_XS};
use crate::workspace::{GameAspect, GameViewSize, GAME_RESOLUTION_EDGES};
use rot_app::creation::{PlayerWindowSize, DEFAULT_WINDOW_SIZE};
use rot_scene::{ComponentDrawPlan, Scene, SceneDrawFrame};
#[cfg(any(unix, windows))]
use std::sync::Arc;

#[path = "component_canvas_design.rs"]
mod canvas_design;
#[path = "game_language.rs"]
mod language;
#[path = "game_phone.rs"]
mod phone;
pub(in crate::scene_editor) use language::PreviewChoice;

type GamePreview = (u64, Result<SceneDrawFrame, rot_scene::SceneError>);

pub(super) struct GameView {
    pub(super) navigation: rot_render::NavigationOptions,
    show_stats: bool,
    /// Whether the view draws `host.debug` shapes; the Scene view always does.
    show_debug_draw: bool,
    ui_painter: rot_app::hud::GameUiPainter,
    canvas_design: canvas_design::CanvasDesign,
    /// Paints the Canvases in the world.
    canvases: rot_app::GameUiWorld,
    ui_navigation: rot_app::GameUiNavigation,
    ui_source: Option<(u64, Option<u64>, String)>,
    preview: Option<GamePreview>,
    /// The Sorting Layers `preview` was drawn with.
    preview_layers: rot_scene::sorting_layers::SortingLayers,
    pub(super) project_size: Option<PlayerWindowSize>,
    /// The project's Pixel Size, read with `project_size`.
    pub(super) project_pixel_size: Option<Option<[u32; 2]>>,
    /// Where the last frame drew the game's picture.
    #[cfg(test)]
    pub(super) picture: Option<egui::Rect>,
    /// What the game draws with when it starts, from Project Settings.
    pub(super) project_quality: Option<rot_scene::quality::ResolvedQuality>,
    /// The fonts for game text from Project Settings → Localization, loaded
    /// when first drawn and again after the settings change.
    project_fonts: Option<rot_app::game_fonts::LoadedFonts>,
    pub(super) font_revision: u64,
    #[cfg(any(unix, windows))]
    pub(super) canvas_capture_layout: Option<rot_render::GameCaptureOverlayLayout>,
    pub(super) was_in_play: bool,
    pub(super) before_play: Option<Pane>,
    pub(super) maximized: Option<egui_tiles::Tree<Pane>>,
    custom_resolution: CustomResolution,
    /// The fixed resolution last reported as too large, so the Console
    /// names it once.
    limited_resolution: Option<([u32; 2], [u32; 2])>,
    /// The Language menu's choice, for this session only.
    language: language::LanguagePreview,
    /// The mouse as fingers, in Play on a phone size.
    mouse_fingers: phone::MouseFingers,
    /// Places Canvases inside the previewed phone's safe area.
    safe_placer: rot_scene::game_ui::safe_area::SafePlacer,
    /// What it kept clear in the last frame, as parts of the Canvas.
    safe_parts: rot_scene::game_ui::safe_area::SafeParts,
}

impl GameView {
    fn prepare_preview(
        &mut self,
        session: &ComponentSession,
        settings: &rot_scene::physics_settings::PhysicsSettings,
        shader_values: Option<std::sync::Arc<rot_scene::shader_values::ShaderValues>>,
        needed: bool,
    ) {
        let layers = settings.sorting_layers();
        let revision = session.revision();
        let relayered = &self.preview_layers != layers;
        if needed
            && (relayered
                || self
                    .preview
                    .as_ref()
                    .is_none_or(|(seen, _)| *seen != revision))
        {
            self.preview_layers = layers.clone();
            let mut frame =
                ComponentDrawPlan::build_initial_frame(session.scene(), revision, layers);
            // Line Renderers show while editing; trails only in Play.
            if let Ok(frame) = &mut frame {
                frame.set_particles(
                    rot_scene::ribbon::authored_lines(session.scene()).map(Arc::new),
                );
                frame.set_object_layers(rot_scene::camera_culling::object_layers(
                    session.scene(),
                    settings,
                    None,
                ));
            }
            self.preview = Some((revision, frame));
        }
        if let Some((_, Ok(frame))) = &mut self.preview {
            frame.set_shader_values(shader_values);
        }
    }

    pub(super) fn exit_canvas_design(&mut self) {
        self.canvas_design.exit();
    }

    pub(super) fn finish_canvas_frame(&mut self, frame: u64) {
        self.canvas_design.finish_frame(frame);
    }

    pub(super) fn canvas_has_focus(&self, ctx: &egui::Context) -> bool {
        self.canvas_design.has_focus(ctx)
    }

    pub(super) fn clear_ui_textures(&mut self) {
        self.ui_painter.clear();
    }

    pub(super) fn clear_project_fonts(&mut self) {
        self.project_fonts = None;
        self.font_revision += 1;
    }
}

impl Default for GameView {
    fn default() -> Self {
        Self {
            navigation: rot_render::NavigationOptions {
                view_key: rot_render::ViewKey::Game,
                wording: &crate::strings::VIEWPORT,
                player_view: true,
                show_controls: false,
                // A scene that chooses TAA keeps its history here; the
                // Scene view draws FXAA in its place.
                temporal_aa: true,
                ..Default::default()
            },
            show_stats: false,
            show_debug_draw: true,
            ui_painter: Default::default(),
            canvas_design: Default::default(),
            canvases: Default::default(),
            ui_navigation: Default::default(),
            ui_source: None,
            preview: None,
            preview_layers: Default::default(),
            project_size: None,
            project_pixel_size: None,
            #[cfg(test)]
            picture: None,
            project_quality: None,
            project_fonts: None,
            font_revision: 0,
            #[cfg(any(unix, windows))]
            canvas_capture_layout: None,
            was_in_play: false,
            before_play: None,
            maximized: None,
            custom_resolution: CustomResolution::default(),
            limited_resolution: None,
            language: Default::default(),
            mouse_fingers: Default::default(),
            safe_placer: Default::default(),
            safe_parts: Default::default(),
        }
    }
}

impl GameAspect {
    const ALL: [Self; 5] = [
        Self::Free,
        Self::Ratio16x9,
        Self::Ratio16x10,
        Self::Ratio4x3,
        Self::Project,
    ];

    fn label(self, size: PlayerWindowSize) -> egui::WidgetText {
        match self {
            Self::Free => Text::GameAspectFree.plain().into(),
            Self::Ratio16x9 => Text::GameAspectWide.plain().into(),
            Self::Ratio16x10 => Text::GameAspectWidescreen.plain().into(),
            Self::Ratio4x3 => Text::GameAspectStandard.plain().into(),
            Self::Project => format!(
                "{} ({} × {})",
                Text::GameAspectProject.plain(),
                size.width,
                size.height
            )
            .into(),
            Self::PixelSize => Text::PlayerPixelSize.plain().into(),
        }
    }

    fn ratio(self, size: PlayerWindowSize) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Ratio16x10 => Some(16.0 / 10.0),
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Project => Some(size.width as f32 / size.height as f32),
            // With no Pixel Size in the project, the whole pane.
            Self::PixelSize => None,
        }
    }
}

impl GameViewSize {
    /// The resolutions the menu offers below the aspect ratios.
    const RESOLUTIONS: [[u32; 2]; 4] = [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]];

    pub(super) fn label(self, size: PlayerWindowSize) -> egui::WidgetText {
        match self.resolution {
            Some([width, height]) if self.aspect == GameAspect::PixelSize => {
                format!("{} ({width} × {height})", Text::PlayerPixelSize.plain()).into()
            }
            Some([width, height]) => match phone::PhoneView::of(self) {
                Some(phone) => format!("{} ({width} × {height})", phone.name().plain()),
                None => format!("{width} × {height}"),
            }
            .into(),
            None => self.aspect.label(size),
        }
    }

    /// The Pixel Size choice with the project's size as its resolution;
    /// any other choice as it is.
    pub(super) fn resolve(self, pixel_size: Option<[u32; 2]>) -> Self {
        match self.aspect {
            GameAspect::PixelSize => Self {
                aspect: GameAspect::PixelSize,
                resolution: pixel_size,
            },
            _ => self,
        }
    }

    /// Whether the view shows its resolution in whole-number steps.
    fn whole_steps(self) -> bool {
        self.aspect == GameAspect::PixelSize && self.resolution.is_some()
    }

    /// A fixed resolution supplies its own ratio.
    fn ratio(self, size: PlayerWindowSize) -> Option<f32> {
        match self.resolution {
            Some([width, height]) => Some(width as f32 / height as f32),
            None => self.aspect.ratio(size),
        }
    }
}

/// Width and height being typed in the menu's Custom… row.
#[derive(Clone, Default)]
pub(super) struct CustomResolution {
    /// The menu is open and the fields hold this opening's draft.
    open: bool,
    width: String,
    height: String,
    focus: bool,
}

impl CustomResolution {
    fn size(&self) -> Option<[u32; 2]> {
        let edge = |text: &str| {
            text.trim()
                .parse::<u32>()
                .ok()
                .filter(|edge| GAME_RESOLUTION_EDGES.contains(edge))
        };
        Some([edge(&self.width)?, edge(&self.height)?])
    }
}

/// The game's pixels per point on each axis when `size` is shown in `rect`.
fn game_scale(size: [u32; 2], rect: egui::Rect) -> Option<egui::Vec2> {
    rect.is_positive().then(|| {
        egui::vec2(
            size[0] as f32 / rect.width(),
            size[1] as f32 / rect.height(),
        )
    })
}

/// The rows of the Aspect Ratio or Resolution menu. True when a choice was
/// made and the menu should close.
fn game_size_menu(
    ui: &mut egui::Ui,
    choice: &mut GameViewSize,
    custom: &mut CustomResolution,
    size: PlayerWindowSize,
    pixel_size: Option<[u32; 2]>,
) -> bool {
    let mut submitted = false;
    for aspect in GameAspect::ALL {
        submitted |= ui
            .selectable_value(choice, GameViewSize::aspect(aspect), aspect.label(size))
            .clicked();
    }
    // Offered when the project sets a Pixel Size.
    if pixel_size.is_some() {
        let pixel = GameViewSize::aspect(GameAspect::PixelSize);
        submitted |= ui
            .selectable_value(choice, pixel, pixel.resolve(pixel_size).label(size))
            .on_hover_text(Text::GameAspectPixelSizeHint.plain())
            .clicked();
    }
    ui.separator();
    // Two in a row: a popup is at most 400 points high, or it scrolls.
    egui::Grid::new("game-resolutions").show(ui, |ui| {
        for (index, resolution) in GameViewSize::RESOLUTIONS.into_iter().enumerate() {
            let fixed = GameViewSize::fixed(resolution);
            submitted |= ui
                .selectable_value(choice, fixed, fixed.label(size))
                .clicked();
            if index % 2 == 1 {
                ui.end_row();
            }
        }
    });
    ui.separator();
    submitted |= phone::size_rows(ui, choice, size);
    ui.separator();
    let is_custom = phone::PhoneView::of(*choice).is_none()
        && choice
            .resolution
            .is_some_and(|size| !GameViewSize::RESOLUTIONS.contains(&size));
    // The fields start from the current size each time the menu opens.
    if !custom.open {
        custom.open = true;
        let [width, height] = choice.resolution.unwrap_or([1920, 1080]);
        custom.width = width.to_string();
        custom.height = height.to_string();
    }
    let mut enter = false;
    ui.horizontal(|ui| {
        let row = ui.selectable_label(is_custom, Text::GameResolutionCustom.plain());
        if row.clicked() {
            custom.focus = true;
        }
        for (label, text, id) in [
            (
                Text::GameResolutionWidth,
                &mut custom.width,
                "game-resolution-width",
            ),
            (
                Text::GameResolutionHeight,
                &mut custom.height,
                "game-resolution-height",
            ),
        ] {
            ui.label(label.plain());
            let field = ui
                .add(
                    egui::TextEdit::singleline(text)
                        .id_salt(id)
                        .char_limit(4)
                        .desired_width(48.0),
                )
                .on_hover_text(Text::GameResolutionRange.plain());
            if std::mem::take(&mut custom.focus) {
                field.request_focus();
            }
            enter |= field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        }
        let fixed = custom.size();
        enter |= ui
            .add_enabled(
                fixed.is_some(),
                egui::Button::new(Text::GameResolutionApply.plain()),
            )
            .on_hover_text(Text::GameResolutionRange.plain())
            .clicked();
    });
    if enter {
        if let Some(fixed) = custom.size() {
            *choice = GameViewSize::fixed(fixed);
            submitted = true;
        }
    }
    submitted
}

fn aspect_rect(rect: egui::Rect, dpi: f32, aspect: Option<f32>) -> egui::Rect {
    aspect
        .and_then(|aspect| rot_render::transform_camera_viewport(rect, dpi, aspect))
        .map_or(rect, |(content, _)| content)
}

/// The Game view's line for what scripts asked of the window in Play:
/// "Window: Windowed · 960 × 540 · Vertical Sync Off".
pub(super) fn window_request_text(request: &rot_scene::window_settings::WindowRequest) -> String {
    let mut parts = Vec::new();
    if request.reset {
        parts.push(Text::GameWindowProjectSettings.plain().to_owned());
    }
    let change = request.change;
    if let Some(mode) = change.mode {
        parts.push(mode.name().to_owned());
    }
    if let Some([width, height]) = change.size {
        parts.push(format!("{width} × {height}"));
    }
    if let Some(vsync) = change.vsync {
        parts.push(
            if vsync {
                Text::GameWindowVsyncOn
            } else {
                Text::GameWindowVsyncOff
            }
            .plain()
            .to_owned(),
        );
    }
    Text::GameWindowRequest
        .plain()
        .replace("{request}", &parts.join(" · "))
}

fn has_game_camera(frame: &SceneDrawFrame) -> bool {
    frame.transform_camera().is_some()
        || frame.hierarchy().map_or_else(
            || frame.scene().player_view.is_some(),
            |hierarchy| hierarchy.player_view().is_some(),
        )
}

/// Whether the Game view draws motion blur: only while Play runs, not
/// paused by the editor or by the game's own Game UI.
fn game_motion_blur(playing: bool, session: Option<&rot_scene::game_ui::UiSession>) -> bool {
    playing && !session.is_some_and(|session| session.paused)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GameFrameSource {
    Authored,
    Timeline,
    Runtime,
}

fn game_draw_frame<'a>(
    frame: Option<&'a Frame>,
    timeline: Option<&'a SceneDrawFrame>,
    preview: Option<&'a GamePreview>,
) -> Option<(&'a SceneDrawFrame, GameFrameSource)> {
    if let Some(draw) = frame.and_then(|frame| frame.draw_frame.as_ref()) {
        Some((draw, GameFrameSource::Runtime))
    } else if let Some(draw) = timeline {
        Some((draw, GameFrameSource::Timeline))
    } else {
        preview
            .filter(|_| frame.is_none())
            .and_then(|(_, draw)| draw.as_ref().ok())
            .map(|draw| (draw, GameFrameSource::Authored))
    }
}

fn game_camera(
    draw: &SceneDrawFrame,
    ctx: &egui::Context,
) -> Option<rot_scene::component_scene::TransformCameraPose> {
    rot_app::blended_game_camera(draw, ctx).or_else(|| draw.shaken_transform_camera())
}

#[cfg(any(unix, windows))]
pub(super) struct GameCaptureFrame {
    pub(super) draw: SceneDrawFrame,
    pub(super) hud: Option<(rot_scene::hud::Hud, rot_scene::hud::ResolvedHud)>,
    pub(super) fonts: Option<Arc<rot_app::game_fonts::GameFonts>>,
    pub(super) camera: Option<rot_scene::component_scene::TransformCameraPose>,
    pub(super) draws_world: bool,
    pub(super) size: [u32; 2],
    pub(super) source_layout: rot_render::GameCaptureOverlayLayout,
    pub(super) timeline_preview: bool,
    pub(super) runtime_frame: Option<(RunKey, u64, u64)>,
    pub(super) runtime_run_id: Option<String>,
}

#[cfg(any(unix, windows))]
fn project_capture_layout(
    size: PlayerWindowSize,
    aspect: GameViewSize,
) -> Result<rot_render::GameCaptureOverlayLayout, &'static str> {
    if let Some(size_in_pixels) = aspect.resolution {
        return Ok(rot_render::GameCaptureOverlayLayout {
            size_in_pixels,
            pixels_per_point: 1.0,
        });
    }
    if size.width == 0 || size.height == 0 {
        return Err("invalid_capture_size");
    }
    // Free uses the project's window ratio when there is no visible pane.
    let rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(size.width as f32, size.height as f32),
    );
    let content = aspect_rect(rect, 1.0, aspect.ratio(size));
    let size_in_pixels =
        rot_render::game_screen_pixels(content, 1.0).ok_or("invalid_capture_size")?;
    Ok(rot_render::GameCaptureOverlayLayout {
        size_in_pixels,
        pixels_per_point: 1.0,
    })
}

#[cfg(any(unix, windows))]
fn fit_capture_size(output: [u32; 2], max_size: [u32; 2]) -> Result<[u32; 2], &'static str> {
    if max_size.contains(&0) || output.contains(&0) {
        return Err("invalid_capture_size");
    }
    let scale = (max_size[0] as f32 / output[0] as f32)
        .min(max_size[1] as f32 / output[1] as f32)
        .min(1.0);
    let pixels = output.map(|edge| (edge as f32 * scale).round() as u32);
    if pixels.contains(&0) {
        return Err("invalid_capture_size");
    }
    Ok(pixels)
}

impl ComponentWorkspace {
    fn game_project_size(&mut self) -> PlayerWindowSize {
        *self.game_view.project_size.get_or_insert_with(|| {
            self.startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.observe().ok())
                .and_then(|observed| observed.player_window().ok().map(|p| p.effective_size()))
                .unwrap_or(DEFAULT_WINDOW_SIZE)
        })
    }

    fn game_project_pixel_size(&mut self) -> Option<[u32; 2]> {
        *self.game_view.project_pixel_size.get_or_insert_with(|| {
            self.startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.observe().ok())
                .and_then(|observed| observed.player_window().ok()?.pixel_size())
        })
    }

    /// The Game view's size choice with the project's Pixel Size filled in.
    pub(super) fn game_view_size(&mut self) -> GameViewSize {
        let pixel_size = self.game_project_pixel_size();
        self.workspace.prefs.game_size.resolve(pixel_size)
    }

    fn game_project_quality(&mut self) -> rot_scene::quality::ResolvedQuality {
        *self.game_view.project_quality.get_or_insert_with(|| {
            self.startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.observe().ok())
                .and_then(|observed| observed.player_window().ok().map(|p| p.resolved_quality()))
                .unwrap_or_default()
        })
    }

    /// Load the project's game fonts once and give them to the painter. A
    /// font that cannot be used is named on the Localization page.
    pub(super) fn game_project_fonts(&mut self) -> &rot_app::game_fonts::LoadedFonts {
        if self.game_view.project_fonts.is_none() {
            let loaded = self
                .startup_project
                .as_ref()
                .ok()
                .and_then(|project| project.observe().ok())
                .and_then(|observed| {
                    let paths = observed.player_window().ok()?.localization.fonts.clone();
                    let root = rot_app::ResourceRoot::new(observed.project_root()).ok()?;
                    Some(rot_app::game_fonts::load(&paths, |path, limit| {
                        root.read(path, limit)
                    }))
                })
                .unwrap_or_default();
            self.game_view.ui_painter.set_fonts(loaded.fonts.clone());
            self.game_view.ui_navigation.set_fonts(loaded.fonts.clone());
            self.game_view.canvases.set_fonts(loaded.fonts.clone());
            self.game_view.project_fonts = Some(loaded);
        }
        self.game_view.project_fonts.get_or_insert_default()
    }

    #[cfg(any(unix, windows))]
    pub(super) fn game_capture_size(
        &mut self,
        max_size: [u32; 2],
    ) -> Result<[u32; 2], &'static str> {
        let layout = self.game_capture_layout()?;
        fit_capture_size(layout.size_in_pixels, max_size)
    }

    #[cfg(any(unix, windows))]
    fn game_capture_layout(
        &mut self,
    ) -> Result<rot_render::GameCaptureOverlayLayout, &'static str> {
        if let Some(layout) = self.capture.visible_canvas_layout() {
            return Ok(layout);
        }
        let game_size = self.game_view_size();
        project_capture_layout(self.game_project_size(), game_size)
    }

    #[cfg(any(unix, windows))]
    pub(super) fn game_capture_frame(
        &mut self,
        ctx: &egui::Context,
        max_size: [u32; 2],
    ) -> Result<GameCaptureFrame, &'static str> {
        if self.prefab_stage.is_some() {
            return Err("game_unavailable_in_prefab_mode");
        }
        let source_layout = self.game_capture_layout()?;
        let size = fit_capture_size(source_layout.size_in_pixels, max_size)?;
        let frame = self.runtime.displayed_frame();
        let in_play = self.runtime.in_play_mode();
        if in_play && frame.is_none() {
            return Err("game_frame_unavailable");
        }
        self.sequencer.show_shader_values(&self.shader_values);
        let timeline = self.sequencer.frame().filter(|_| !in_play);
        self.game_view.prepare_preview(
            &self.session,
            &self.physics_settings,
            self.shader_values.shown(),
            frame.is_none() && timeline.is_none(),
        );
        let (draw, source) = game_draw_frame(frame, timeline, self.game_view.preview.as_ref())
            .ok_or("game_frame_unavailable")?;
        let draws_world = draw.has_screen_camera_outputs() || has_game_camera(draw);
        if !draws_world && draw.ui().is_none() {
            return Err("game_camera_unavailable");
        }
        let runtime = frame.filter(|_| source == GameFrameSource::Runtime);
        let runtime_frame = runtime.map(|frame| (frame.key, frame.tick, frame.commit_revision));
        let runtime_run_id =
            runtime.map(|frame| self.runtime.reported_run_id(frame.key, Some(frame)));
        let hud = if let Some(frame) = runtime {
            let hud = &frame.authoring.hud;
            (hud.enabled && hud.elements().next().is_some()).then(|| {
                let rows = rot_scene::hud::resolve_hud(hud, &frame.authoring, |binding, field| {
                    frame.state.binding(binding)?.get(field)
                });
                (hud.clone(), rows)
            })
        } else {
            self.preview
                .as_ref()
                .ok()
                .and_then(|preview| preview.static_hud())
                .map(|(hud, rows)| (hud.clone(), rows.clone()))
        };
        let camera = if draws_world {
            game_camera(draw, ctx)
        } else {
            None
        };
        let mut draw = draw.clone();
        if source != GameFrameSource::Runtime {
            self.preview_frame(&mut draw);
        }
        // The Canvas as the view lays it out, without the phone's glass.
        if let Some(phone) = phone::PhoneView::of(self.game_view_size()) {
            let [width, height] = source_layout.size_in_pixels.map(|edge| edge as f32);
            let picture = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let aspect = camera.and_then(|camera| camera.aspect_ratio);
            draw.keep_ui_inside(phone.safe_parts(picture, aspect_rect(picture, 1.0, aspect)));
        }
        let fonts = draw.ui().map(|_| self.game_project_fonts().fonts.clone());
        Ok(GameCaptureFrame {
            draw,
            hud,
            fonts,
            camera,
            draws_world,
            size,
            source_layout,
            timeline_preview: source == GameFrameSource::Timeline,
            runtime_frame,
            runtime_run_id,
        })
    }

    pub(super) fn game_viewport(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) -> Option<PaintedViewport> {
        #[cfg(any(unix, windows))]
        {
            self.game_view.canvas_capture_layout = None;
        }
        if self.prefab_stage.is_some() {
            self.game_view.canvas_design.exit();
            ui.weak(Text::PrefabGameUnavailable.plain());
            return None;
        }
        let ctx = ui.ctx().clone();
        let pane = ui.available_rect_before_wrap();
        let playing = self.runtime.is_playing();
        let frame = self.runtime.displayed_frame().cloned();
        let size = self.game_project_size();

        let directing = self.sequencer.frame().is_some() && !self.runtime.in_play_mode();
        let design_allowed = frame.is_none() && !self.runtime.in_play_mode() && !directing;
        if !design_allowed {
            self.game_view.canvas_design.exit();
        }
        self.game_view.navigation.network = frame.as_ref().and_then(|frame| frame.net_row.clone());
        // Motion blur only while Play runs: paused, stepped or stopped, the
        // Game view is sharp, as the Scene view always is.
        self.game_view.navigation.motion_blur =
            game_motion_blur(playing, frame.as_ref().map(|frame| &frame.ui_session));
        self.game_view.navigation.lod_switching = if self.runtime.in_play_mode() {
            rot_render::LodSwitching::Play
        } else {
            rot_render::LodSwitching::Steady
        };
        // Play draws at the player's choice; otherwise the project's level.
        self.game_view.navigation.quality = match frame.as_ref().and_then(|frame| frame.quality) {
            Some(quality) => quality,
            None => self.game_project_quality(),
        };
        let window_request = frame.as_ref().and_then(|frame| frame.window_request);
        let controls =
            self.game_view_options(ui, pane, size, blocked, design_allowed, window_request);
        let designing = self.game_view.canvas_design.active;
        let rect = egui::Rect::from_min_max(
            egui::pos2(
                pane.left(),
                (controls.bottom() + SPACE_XS).min(pane.bottom()),
            ),
            pane.max,
        );
        let dpi = ctx.pixels_per_point();
        let game_size = self.game_view_size();
        // A Pixel Size shows in whole-number steps, as the player does.
        let output = match game_size.resolution.filter(|_| game_size.whole_steps()) {
            Some(pixels) => {
                rot_render::pixel_size_layout(rect, dpi, pixels).map_or(rect, |layout| layout.rect)
            }
            None => aspect_rect(rect, dpi, game_size.ratio(size)),
        };
        self.game_view.navigation.fixed_resolution = game_size.resolution;
        self.game_view.navigation.pixel_perfect = game_size.whole_steps();
        #[cfg(test)]
        {
            self.game_view.picture = Some(output);
        }
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        self.game_view.prepare_preview(
            &self.session,
            &self.physics_settings,
            self.shader_values.shown(),
            frame.is_none() && !directing,
        );
        if frame.is_none() {
            self.preview_world_language();
        }
        // A stopped Canvas shows the Language menu's choice.
        let preview_strings = if frame.is_none() {
            self.preview_strings()
        } else {
            None
        };
        let language_assets = match frame.as_ref().and_then(|frame| frame.draw_frame.as_ref()) {
            Some(draw) => draw.language_assets().cloned(),
            None if frame.is_none() => self.preview_assets(),
            None => None,
        };
        self.shown_textures
            .follow(&self.textures, language_assets.as_ref());
        // Fitting below measures with the game's fonts, loaded once here
        // while the view is not yet borrowed.
        self.game_project_fonts();
        self.sequencer.show_shader_values(&self.shader_values);
        let timeline = if directing {
            self.sequencer.frame()
        } else {
            None
        };
        let show_debug_draw = self.game_view.show_debug_draw;
        let drawn = game_draw_frame(frame.as_ref(), timeline, self.game_view.preview.as_ref()).map(
            |(draw, _)| {
                let draw = if show_debug_draw {
                    super::component_markers::ai_overlay::with_agents(
                        std::borrow::Cow::Borrowed(draw),
                        frame.as_ref(),
                        &self.selection,
                        crate::editor_theme::colors(ui),
                    )
                } else {
                    draw.without_debug_shapes()
                };
                self.physics_debug.with_nav_paths(
                    draw,
                    frame.as_ref(),
                    crate::editor_theme::colors(ui),
                )
            },
        );
        let draw = drawn.as_deref();
        let screen_fade = draw.and_then(SceneDrawFrame::screen_fade);
        let camera = draw.and_then(|draw| game_camera(draw, &ctx));
        let split = draw.is_some_and(SceneDrawFrame::has_screen_camera_outputs);
        let draws_world = draw.is_some_and(|frame| split || has_game_camera(frame));
        let valid = draws_world && output.is_positive();
        if (!valid || split) && self.game_view.navigation.frame_debugger.is_some() {
            self.frame_debugger.unavailable();
        }
        let mut canvas = draw.and_then(SceneDrawFrame::ui).cloned();
        if let (Some(canvas), Some((strings, language, right_to_left))) =
            (canvas.as_mut(), preview_strings)
        {
            canvas.show_language(&strings, &language, right_to_left);
        }
        if let Some(canvas) = canvas.as_mut().filter(|_| frame.is_none()) {
            canvas.prompts = self.preview_prompts(canvas);
        }
        // Edit Canvas shows the selected Canvas in the world by itself, flat.
        let world_design = draw
            .and_then(SceneDrawFrame::ui_world)
            .filter(|_| designing)
            .and_then(|canvases| {
                super::component_world_canvas::to_design(
                    canvases,
                    &self.parents,
                    self.selected_index,
                )
            });
        let (world_canvas, world_fit, design_aspect) = match world_design {
            Some((canvas, fit, aspect)) => (Some(canvas), fit, Some(aspect)),
            None => (None, None, None),
        };
        canvas = world_canvas.or(canvas);
        // A mirrored Canvas is edited as authored: a drag to the right moves
        // a control to the right.
        if let Some(canvas) = canvas.as_mut().filter(|_| designing) {
            canvas.show_authored_layout();
        }
        #[cfg(any(unix, windows))]
        if !draws_world && canvas.is_some() && ui.clip_rect().intersect(output).is_positive() {
            self.game_view.canvas_capture_layout =
                rot_render::game_screen_pixels(output, dpi).map(|size_in_pixels| {
                    rot_render::GameCaptureOverlayLayout {
                        size_in_pixels,
                        pixels_per_point: dpi,
                    }
                });
        }
        let buttons = canvas
            .as_ref()
            .is_some_and(rot_scene::game_ui::UiFrame::has_buttons);
        // A scrolling group takes the wheel and drags without any controls.
        let takes_pointer = canvas
            .as_ref()
            .is_some_and(rot_scene::game_ui::UiFrame::takes_pointer);
        self.game_view.navigation.focusable = playing || frame.is_some() && buttons;
        let mut viewport_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("game-image")
                .max_rect(output),
        );
        viewport_ui.set_clip_rect(ui.clip_rect().intersect(output));
        // With no camera, retain the Game surface so a keyboard-only game can
        // still receive its input lease and the empty-state action can overlay it.
        let scene = draw.map(SceneDrawFrame::scene);
        let fallback;
        let scene = match scene {
            Some(scene) => scene,
            None => {
                fallback = Scene::empty(self.session.scene().id.clone());
                &fallback
            }
        };
        let mut surface = rot_render::allocate_viewport(
            &mut viewport_ui,
            scene,
            &[],
            &mut self.game_view.navigation,
        );
        surface.set_transform_camera(camera);
        // A fixed resolution is the screen the game sees, whatever the pane.
        let screen = rot_render::game_screen_pixels(surface.rect, dpi);
        self.runtime
            .observe_game_screen(game_size.resolution.filter(|_| screen.is_some()).or(screen));
        self.runtime.observe_safe_area(
            phone::PhoneView::of(game_size)
                .map(phone::PhoneView::safe_area)
                .unwrap_or_default(),
        );
        self.runtime.set_game_pixel_scale(
            game_size
                .resolution
                .and_then(|size| game_scale(size, surface.rect)),
        );
        let primary = if split {
            draw.and_then(|frame| rot_render::game_camera_content(frame, surface.rect, dpi, camera))
        } else {
            Some(aspect_rect(
                output,
                dpi,
                camera.and_then(|camera| camera.aspect_ratio),
            ))
        };
        let content = match design_aspect {
            Some(aspect) => aspect_rect(output, dpi, Some(aspect)),
            None => primary.unwrap_or(output),
        };
        let game_locked = self.runtime.input_cursor_locked();
        let ui_source = frame.as_ref().map(|frame| {
            (
                frame.key.reset_epoch,
                frame.visit_number(),
                frame.scene.id.clone(),
            )
        });
        if self.game_view.ui_source != ui_source {
            self.game_view.ui_source = ui_source;
            self.game_view.ui_navigation.start_session();
            self.game_view.ui_painter.start_session();
            self.game_view.canvases.start_session();
        }
        let mut fitted_canvas = false;
        // A phone's safe area moves the elements of the Canvases that ask
        // for it, for input, the Edit Canvas and painting alike.
        let phone = phone::PhoneView::of(game_size);
        self.game_view.safe_parts = phone
            .map(|phone| phone.safe_parts(output, content))
            .unwrap_or_default();
        if let Some(canvas) = canvas.as_mut() {
            fitted_canvas = self
                .game_view
                .safe_placer
                .place(canvas, self.game_view.safe_parts);
        }
        // Fitted Texts size their rectangles, measured with the game's
        // fonts, for input, the Edit Canvas and painting alike.
        let fit = match design_aspect {
            Some(_) => world_fit.as_ref(),
            None => draw.and_then(SceneDrawFrame::ui_fit),
        };
        if let Some(fit) = fit {
            if let Some(fitted) = canvas.as_ref().and_then(|canvas| {
                self.game_view
                    .ui_painter
                    .fit(&ctx, canvas, Some(fit), content)
            }) {
                canvas = Some(fitted);
                fitted_canvas = true;
            }
        }
        // Followed elements sit over their objects, except in Edit Canvas,
        // which shows and edits where they are authored.
        if let Some(follow) = draw
            .and_then(SceneDrawFrame::ui_follow)
            .filter(|_| !designing)
        {
            if let Some(shown) = canvas.as_ref() {
                canvas = Some(rot_app::follow_on(
                    shown,
                    follow,
                    camera
                        .or_else(|| draw.and_then(SceneDrawFrame::camera_pose))
                        .as_ref(),
                    content,
                    split,
                ));
                fitted_canvas = true;
            }
        }
        // On a phone size the mouse can be fingers, before anything reads it.
        let fingers = phone.filter(|_| playing && !blocked && !designing && !game_locked);
        ctx.input_mut(|input| {
            self.game_view
                .mouse_fingers
                .read(fingers, output, &mut input.events)
        });
        let simulating = self.runtime.simulating();
        let mut hud_owns = false;
        let mut keep_game_keyboard = false;
        if let Some(frame) = frame.as_ref().filter(|_| {
            valid
                && primary.is_some()
                && !game_locked
                && !self.game_view.ui_navigation.owns_pointer()
        }) {
            let (hud_input, error) = hud_interaction::interact(
                &mut viewport_ui,
                hud_interaction::HudViewport {
                    rect: content,
                    frame: Some(frame),
                    authoring: &frame.authoring,
                    scope: egui::Id::unique((
                        "component_game_hud",
                        frame.key.reset_epoch,
                        frame.visit_number(),
                        &frame.scene.id,
                    )),
                    game_focus: self.runtime.game_keyboard_focus(),
                },
                &mut self.hud_cache,
                &mut self.hud_controls,
                &mut self.runtime,
                blocked || simulating,
            );
            hud_owns = hud_input.pointer_owned || hud_input.keyboard_owned;
            keep_game_keyboard = hud_input.keep_game_keyboard;
            if let Some(error) = error {
                self.error = Some(error);
            }
        }
        let mut game_input = rot_app::GameUiInput::default();
        let mut claim_game_ui = false;
        if let Some(frame) = frame.as_ref().filter(|frame| {
            takes_pointer
                || frame.ui_session.menu_enabled
                || self.game_view.ui_navigation.owns_pointer()
        }) {
            let active =
                !blocked && !egui::Popup::is_any_open(&ctx) && ctx.input(|input| input.focused);
            let keyboard = active
                && !hud_owns
                && (game_locked
                    || surface.response.has_focus()
                    || self.focus_game_requested && self.runtime.input_owned());
            game_input = self.runtime.game_ui_input(
                frame,
                canvas.as_ref().filter(|_| fitted_canvas),
                &mut self.game_view.ui_navigation,
                &mut viewport_ui,
                content,
                keyboard,
                active && primary.is_some() && !game_locked && !hud_owns,
            );
            claim_game_ui = game_input.pointer || game_input.keyboard;
        }
        let world_ui = draw
            .filter(|_| valid)
            .and_then(|draw| Some((frame.as_ref()?, draw, draw.ui_world()?)))
            .filter(|(.., canvases)| {
                canvases.takes_pointer() || self.game_view.canvases.owns_pointer()
            });
        if let Some((frame, draw, canvases)) = world_ui {
            let textures = self
                .shown_textures
                .textures(&self.textures, language_assets.as_ref());
            self.game_view
                .canvases
                .painter(&ctx, Some(canvases), textures);
            let views = rot_render::game_ui_views(
                draw,
                surface.rect,
                dpi,
                camera.or_else(|| draw.camera_pose()),
            );
            let input = self.runtime.world_ui_input(
                &ctx,
                frame,
                &mut self.game_view.canvases,
                &views,
                takes_pointer.then_some(&self.game_view.ui_navigation),
                !blocked
                    && !hud_owns
                    && !egui::Popup::is_any_open(&ctx)
                    && ctx.input(|input| input.focused),
            );
            game_input.pointer |= input.pointer;
            claim_game_ui |= input.pointer;
        }
        if !buttons {
            self.game_view.ui_navigation.hide_buttons();
        }
        surface.input_owned =
            hud_owns || game_input.pointer || game_input.keyboard || self.runtime.input_owned();

        let response = surface.response.clone();
        let interaction = draw.filter(|_| valid).map(|draw| {
            self.game_view.navigation.screen_color = self.screen_color.for_view(
                self.screen_color_renderer.as_ref(),
                &ctx,
                draw.scene().screen_color.as_ref(),
                |error| {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::ScreenColorShader.plain(),
                        error,
                    )
                },
            );
            self.game_view.navigation.screen_colors = self.screen_color.for_sources(
                self.screen_color_renderer.as_ref(),
                &ctx,
                rot_render::frame_screen_colors(draw),
                |error| {
                    self.console.push(
                        crate::console::Level::Warning,
                        Text::ScreenColorShader.plain(),
                        error,
                    )
                },
            );
            self.game_view.navigation.world_ui = self.game_view.canvases.painter(
                &ctx,
                draw.ui_world(),
                self.shown_textures
                    .textures(&self.textures, language_assets.as_ref()),
            );
            self.game_view.navigation.atlases = self.sprite_atlases.map();
            rot_render::render_game_draw_frame(
                &mut viewport_ui,
                draw,
                &[],
                &self.meshes,
                self.shown_textures
                    .textures(&self.textures, language_assets.as_ref()),
                &mut self.game_view.navigation,
                surface,
            )
        });
        if interaction.is_some() {
            self.report_limited_resolution(game_size.resolution);
        }
        let control_gesture = !game_locked
            && ctx.input(|input| {
                (input.pointer.any_pressed() || input.pointer.any_released())
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pointer| controls.contains(pointer))
            });
        let runtime_blocked =
            blocked || designing || control_gesture || hud_owns && !keep_game_keyboard;
        if control_gesture || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.focus_game_requested = false;
        }
        let has_actions = frame.is_some();
        let click = playing
            && !hud_owns
            && response.clicked()
            && response
                .interact_pointer_pos()
                .is_some_and(|pointer| primary.is_some_and(|rect| rect.contains(pointer)));
        let requested = self.focus_game_requested && playing && frame.is_some() && !runtime_blocked;
        if keep_game_keyboard || requested || click || claim_game_ui {
            response.request_focus();
        }
        self.runtime.input_control_click(
            &ctx,
            runtime_blocked,
            has_actions,
            click || requested || claim_game_ui,
        );
        self.runtime.input_finish(
            &ctx,
            &response,
            runtime_blocked,
            !split || primary.is_some(),
            primary
                .filter(|_| playing && !hud_owns)
                .map(|rect| rect.intersect(viewport_ui.clip_rect())),
        );
        if requested && (!has_actions || self.runtime.input_owned()) {
            self.focus_game_requested = false;
        }

        if designing {
            if design_aspect.is_some() {
                viewport_ui.painter().rect_filled(
                    output,
                    0.0,
                    viewport_ui.visuals().extreme_bg_color,
                );
            }
            self.paint_edit_canvas(
                &mut viewport_ui,
                content,
                canvas.as_ref(),
                blocked || control_gesture,
            );
        } else if let Some(canvas) = &canvas {
            self.game_project_fonts();
            self.game_view.ui_painter.paint_with_navigation(
                viewport_ui.painter(),
                content,
                canvas,
                self.shown_textures
                    .textures(&self.textures, language_assets.as_ref()),
                frame.as_ref().map(|_| &self.game_view.ui_navigation),
            );
        }
        if canvas.is_none() {
            self.game_view.clear_ui_textures();
        }
        if valid || canvas.is_some() {
            if let Some(frame) = &frame {
                self.paint_game_hud(&viewport_ui, content, frame);
            } else if let Some((hud, rows)) = self
                .preview
                .as_ref()
                .ok()
                .and_then(|preview| preview.static_hud())
            {
                rot_app::hud::paint_hud(
                    &viewport_ui.painter().with_clip_rect(content),
                    content,
                    hud,
                    rows,
                    rot_app::hud::HudPresentationMode::Committed,
                );
            }
        } else {
            self.game_empty_state(ui, rect, blocked);
        }
        // A Timeline fade covers the whole picture, Game UI and HUD
        // included, in Play and in the stopped Timeline preview.
        rot_app::hud::paint_screen_fade(viewport_ui.painter(), output, screen_fade);
        // A phone's glass is the editor's: no capture and no build has it.
        if let Some(phone) = phone.filter(|_| design_aspect.is_none()) {
            phone.paint(viewport_ui.painter(), output);
            phone::paint_fingers(
                viewport_ui.painter(),
                self.game_view.mouse_fingers.shown(output),
            );
        }
        self.runtime.paint_play_border(ui, rect);

        #[cfg(any(unix, windows))]
        return interaction.map(|view| {
            self.capture_viewport(
                ui,
                frame.as_ref(),
                &view,
                capture::CaptureCamera::Game {
                    rect,
                    content,
                    camera,
                },
            )
        });
        #[cfg(not(any(unix, windows)))]
        interaction.map(|_| ())
    }

    /// One Console line when the device cannot hold the fixed resolution
    /// and the view draws the largest size that fits instead.
    fn report_limited_resolution(&mut self, fixed: Option<[u32; 2]>) {
        let Some(fixed) = fixed else {
            self.game_view.limited_resolution = None;
            return;
        };
        let limited = self
            .game_view
            .navigation
            .metrics
            .as_ref()
            .and_then(|metrics| {
                let metrics = metrics.lock().ok()?;
                (metrics.frames > 0 && metrics.target_resolution_limited)
                    .then_some((metrics.target_requested_size, metrics.target_output_size))
            });
        let Some(pair) = limited else {
            return;
        };
        if self.game_view.limited_resolution == Some(pair) {
            return;
        }
        self.game_view.limited_resolution = Some(pair);
        let size = |[width, height]: [u32; 2]| format!("{width} × {height}");
        self.console.push(
            crate::console::Level::Warning,
            Text::GamePane.plain(),
            Text::GameResolutionLimited
                .plain()
                .replace("{requested}", &size(fixed))
                .replace("{applied}", &size(pair.1)),
        );
    }

    pub(super) fn toggle_mute_game_audio(&mut self) {
        let muted = !self.workspace.prefs.mute_game_audio;
        self.workspace.prefs.mute_game_audio = muted;
        self.runtime.set_game_audio_muted(muted);
        self.workspace.changed();
        self.workspace.flush();
    }

    fn game_view_options(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        size: PlayerWindowSize,
        blocked: bool,
        design_allowed: bool,
        window_request: Option<rot_scene::window_settings::WindowRequest>,
    ) -> egui::Rect {
        let layer = egui::LayerId::new(ui.layer_id().order, ui.scope_id().with("game-options"));
        ui.ctx().set_sublayer(ui.layer_id(), layer);
        let start = rect.min + egui::vec2(SPACE_S, SPACE_S);
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("game-options")
                .layer_id(layer)
                .max_rect(egui::Rect::from_min_max(start, rect.max)),
        );
        if blocked {
            overlay.disable();
        }
        let languages = self.preview_languages();
        let mut language = None;
        let language_choice = self.preview_choice().clone();
        let in_play = self.runtime.in_play_mode();
        let pixel_size = self.game_project_pixel_size();
        let prefs = &mut self.workspace.prefs;
        let before = (
            prefs.game_size,
            prefs.maximize_on_play,
            prefs.mute_game_audio,
        );
        let custom = &mut self.game_view.custom_resolution;
        let response = egui::Frame::new()
            .fill(overlay.visuals().extreme_bg_color)
            .corner_radius(crate::ui_kit::tokens::RADIUS_CONTROL)
            .inner_margin(SPACE_XS)
            .show(&mut overlay, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let aspect = egui::ComboBox::from_id_salt("game-aspect")
                        .selected_text(prefs.game_size.resolve(pixel_size).label(size))
                        .width(54.0)
                        // Every ratio, resolution and the Custom row, unscrolled.
                        .height(480.0)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show_ui(ui, |ui| {
                            let submitted =
                                game_size_menu(ui, &mut prefs.game_size, custom, size, pixel_size);
                            if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                                custom.open = false;
                            }
                            if submitted {
                                custom.open = false;
                                ui.close();
                                ui.ctx().request_repaint();
                            }
                            submitted
                        });
                    if aspect.inner.is_none() {
                        custom.open = false;
                    }
                    let response = aspect.response.on_hover_text(Text::GameAspect.plain());
                    if aspect.inner == Some(true) {
                        response.request_focus();
                    }
                    editor_theme::paint_focus_ring(ui, &response);
                    language = language::choice_menu(ui, &language_choice, &languages, !in_play);
                    let canvas = &mut self.game_view.canvas_design;
                    let edit = ui
                        .add_enabled(
                            design_allowed,
                            egui::Button::selectable(canvas.active, Text::EditCanvas.plain())
                                .min_size(egui::vec2(CONTROL_HEIGHT, CONTROL_HEIGHT)),
                        )
                        .on_hover_text(Text::EditCanvasHint.plain())
                        .on_disabled_hover_text(Text::EditCanvasStopPlay.plain());
                    editor_theme::paint_focus_ring(ui, &edit);
                    if edit.clicked() {
                        if canvas.active {
                            canvas.exit();
                        } else {
                            canvas.active = true;
                            canvas.focus_on_open = true;
                        }
                    }
                    for (value, label, hint) in [
                        (
                            &mut self.game_view.show_stats,
                            Text::GameStats,
                            Text::GameStatsHint,
                        ),
                        (
                            &mut prefs.maximize_on_play,
                            Text::MaximizeOnPlay,
                            Text::MaximizeOnPlayHint,
                        ),
                        (
                            &mut prefs.mute_game_audio,
                            Text::MuteAudio,
                            Text::MuteAudioHint,
                        ),
                        (
                            &mut self.game_view.show_debug_draw,
                            Text::GameDebugDraw,
                            Text::GameDebugDrawHint,
                        ),
                    ] {
                        let control = ui
                            .add(
                                egui::Button::selectable(*value, label.plain())
                                    .min_size(egui::vec2(CONTROL_HEIGHT, CONTROL_HEIGHT)),
                            )
                            .on_hover_text(hint.plain());
                        editor_theme::paint_focus_ring(ui, &control);
                        if control.clicked() {
                            *value = !*value;
                        }
                    }
                    if let Some(request) = window_request {
                        ui.add(egui::Label::new(window_request_text(&request)).truncate())
                            .on_hover_text(Text::GameWindowRequestHint.plain());
                    }
                });
                if self.game_view.show_stats {
                    let mut size = rot_render::STATS_OVERLAY_SIZE;
                    if self.game_view.navigation.network.is_some() {
                        // The Network row, one monospace line.
                        size.y += 15.0;
                    }
                    let (stats, _) = ui.allocate_exact_size(size, egui::Sense::empty());
                    rot_render::paint_viewport_stats(ui, stats.min, &self.game_view.navigation);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                }
            })
            .response;
        if let Some(language) = language {
            self.set_preview_choice(language);
        }
        let prefs = &mut self.workspace.prefs;
        if before.2 != prefs.mute_game_audio {
            self.runtime.set_game_audio_muted(prefs.mute_game_audio);
        }
        if before
            != (
                prefs.game_size,
                prefs.maximize_on_play,
                prefs.mute_game_audio,
            )
        {
            self.workspace.changed();
            self.workspace.flush();
        }
        response.rect
    }

    fn paint_game_hud(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        frame: &crate::behavior_worker::Frame,
    ) {
        let hud = &frame.authoring.hud;
        let mode = if self.runtime.stale {
            rot_app::hud::HudPresentationMode::Stale
        } else {
            rot_app::hud::HudPresentationMode::Committed
        };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if let Some(prepared) = self.hud_controls.prepared.take() {
            rot_app::hud::paint_prepared_hud(&painter, &prepared);
        } else if hud.enabled {
            let rows = self
                .hud_cache
                .prepare(hud, &frame.authoring, |binding, field| {
                    frame.state.binding(binding)?.get(field)
                });
            rot_app::hud::paint_hud(&painter, rect, hud, rows, mode);
        }
    }

    fn game_empty_state(&mut self, ui: &mut egui::Ui, rect: egui::Rect, blocked: bool) {
        let layer = egui::LayerId::new(ui.layer_id().order, ui.scope_id().with("game-empty"));
        ui.ctx().set_sublayer(ui.layer_id(), layer);
        let create = !self.runtime.in_play_mode();
        let label = Text::NoActiveGameCamera.plain();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let title =
            ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.into(), font, egui::Color32::WHITE));
        let height = title.size().y
            + if create {
                SPACE_S + CONTROL_HEIGHT
            } else {
                0.0
            };
        let top = rect.center().y - height / 2.0;
        let title_pos = egui::pos2(rect.center().x - title.size().x / 2.0, top);
        let mut empty = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("game-empty")
                .layer_id(layer)
                .max_rect(rect),
        );
        let heading = egui::Label::new(egui::RichText::new(label).color(egui::Color32::WHITE));
        empty.put(egui::Rect::from_min_size(title_pos, title.size()), heading);
        if create {
            let button_top = top + title.size().y + SPACE_S;
            let button_rect = egui::Rect::from_center_size(
                egui::pos2(rect.center().x, button_top + CONTROL_HEIGHT / 2.0),
                egui::vec2(title.size().x, CONTROL_HEIGHT),
            );
            let button = empty
                .add_enabled_ui(!blocked, |ui| {
                    ui.put(
                        button_rect,
                        egui::Button::new(Text::CreateGameCamera.plain()),
                    )
                })
                .inner
                .on_hover_text(Text::CreateGameCameraHint.plain());
            editor_theme::paint_focus_ring(&empty, &button);
            if button.clicked() && self.apply() {
                let result = self.create_game_camera(
                    self.session.revision(),
                    rot_scene::component_scene::CameraView::transform_perspective(45.0),
                    Transform::default(),
                );
                self.error = result.err().map(|error| error.to_string());
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_view_blurs_only_while_play_runs_unpaused() {
        let paused = rot_scene::game_ui::UiSession {
            paused: true,
            ..Default::default()
        };
        let running = rot_scene::game_ui::UiSession::default();
        assert!(game_motion_blur(true, Some(&running)));
        assert!(!game_motion_blur(true, Some(&paused)), "Game UI pause");
        assert!(!game_motion_blur(false, Some(&running)), "editor pause");
        assert!(!game_motion_blur(false, None), "stopped");
        assert!(!GameView::default().navigation.motion_blur);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn game_capture_fits_the_selected_aspect_into_the_size_limit() {
        let capture = |aspect, limit| {
            let layout = project_capture_layout(DEFAULT_WINDOW_SIZE, aspect)?;
            fit_capture_size(layout.size_in_pixels, limit)
        };
        let aspect = GameViewSize::aspect;
        assert_eq!(
            capture(aspect(GameAspect::Free), [640, 480]),
            Ok([640, 442]),
        );
        assert_eq!(
            capture(aspect(GameAspect::Ratio16x9), [640, 480]),
            Ok([640, 360]),
        );
        assert_eq!(
            capture(aspect(GameAspect::Ratio4x3), [640, 360]),
            Ok([480, 360]),
        );
        assert_eq!(
            capture(aspect(GameAspect::Free), [0, 480]),
            Err("invalid_capture_size"),
        );
        let fixed = GameViewSize::fixed([1920, 1080]);
        assert_eq!(capture(fixed, [512, 512]), Ok([512, 288]));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_camera_free_scene_without_canvas_cannot_be_captured() {
        use rot_scene::{component_scene::ComponentScene, Session};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("empty.scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::authored_empty("empty")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        let frame = editor.game_capture_frame(&egui::Context::default(), [512, 512]);
        assert!(matches!(frame, Err("game_camera_unavailable")));
    }

    #[test]
    fn game_aspect_survives_workspace_restart_and_letterboxes() {
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(state.clone());
        assert_eq!(workspace.prefs.game_size, GameViewSize::default());
        workspace.prefs.game_size = GameViewSize::aspect(GameAspect::Ratio16x9);
        workspace.changed();
        workspace.flush();
        drop(workspace);

        let reopened = Workspace::at_for_test(state);
        let aspect = reopened.prefs.game_size;
        assert_eq!(aspect, GameViewSize::aspect(GameAspect::Ratio16x9));
        let pane = egui::Rect::from_min_size(egui::pos2(17.0, 59.0), egui::vec2(640.0, 480.0));
        let content = aspect_rect(pane, 1.0, aspect.ratio(DEFAULT_WINDOW_SIZE));
        assert_eq!(content.size(), egui::vec2(640.0, 360.0));
        assert_eq!(content.center(), pane.center());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_fixed_resolution_fits_the_pane_and_is_the_capture_layout() {
        let fixed = GameViewSize::fixed([1920, 1080]);
        assert_eq!(fixed.label(DEFAULT_WINDOW_SIZE).text(), "1920 × 1080");
        // 1920 x 1080 in a 640 x 480 pane: 640 x 360 of content, centred.
        let pane = egui::Rect::from_min_size(egui::pos2(17.0, 59.0), egui::vec2(640.0, 480.0));
        let content = aspect_rect(pane, 1.0, fixed.ratio(DEFAULT_WINDOW_SIZE));
        assert_eq!(content.size(), egui::vec2(640.0, 360.0));
        assert_eq!(content.center(), pane.center());
        // The game sees 1920 x 1080: three game pixels to a point here.
        assert_eq!(
            game_scale([1920, 1080], content),
            Some(egui::vec2(3.0, 3.0))
        );
        // Whatever the project's window, a capture of the hidden pane lays
        // out the game at 1920 x 1080.
        for project in [
            DEFAULT_WINDOW_SIZE,
            PlayerWindowSize {
                width: 800,
                height: 600,
            },
        ] {
            let layout = project_capture_layout(project, fixed).unwrap();
            assert_eq!(layout.size_in_pixels, [1920, 1080]);
            assert_eq!(layout.pixels_per_point, 1.0);
        }
        // A custom size is read from its fields and refused out of range.
        let custom = |width: &str, height: &str| {
            CustomResolution {
                width: width.into(),
                height: height.into(),
                ..Default::default()
            }
            .size()
        };
        assert_eq!(custom("1366", " 768"), Some([1366, 768]));
        assert_eq!(custom("16", "4096"), Some([16, 4096]));
        assert_eq!(custom("15", "768"), None);
        assert_eq!(custom("1366", "4097"), None);
        assert_eq!(custom("wide", "768"), None);
    }

    #[test]
    fn mute_game_audio_toggles_the_preference_and_reaches_a_running_play() {
        use rot_scene::component_scene::ComponentScene;
        use rot_scene::Session;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        let mut frame = |editor: &mut ComponentWorkspace| {
            time += 0.05;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            );
            output.textures_delta.clear();
        };
        // Play's audio report, once the run has stepped to `tick`.
        let mut step = |editor: &mut ComponentWorkspace, tick: u64| {
            editor.command(Action::Step);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                frame(editor);
                let stepped = editor
                    .live_inspector_frame()
                    .is_some_and(|play| play.tick >= tick);
                if let Some(muted) = editor
                    .runtime
                    .game_audio_muted_in_play()
                    .filter(|_| stepped)
                {
                    return muted;
                }
                assert!(std::time::Instant::now() < deadline, "Play did not step");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        assert!(!editor.workspace.prefs.mute_game_audio);
        assert!(!step(&mut editor, 1), "Play started muted");

        editor.command(Action::MuteGameAudio);
        assert!(editor.workspace.prefs.mute_game_audio);
        assert!(step(&mut editor, 2), "the running Play stayed audible");

        editor.command(Action::MuteGameAudio);
        assert!(!editor.workspace.prefs.mute_game_audio);
        assert!(!step(&mut editor, 3), "the running Play stayed muted");
    }
}

#[cfg(test)]
#[path = "window_request_tests.rs"]
mod window_request_tests;
