//! Bounded Linux application host: application-owned behavior, shared Vulkan rendering.
pub mod audio;
pub mod bidi_text;
pub mod creation;
pub mod debug_link;
pub use rot_render::{
    game_ui_views, player_view_projection, transform_camera_output_projection,
    transform_camera_projection, world_ui::WorldUi, GameUiView, PictureSample,
};
mod gamepad;
pub use gamepad::Gamepads;
mod rumble;
pub use rumble::{RumbleControl, RumbleOutput, RumbleStop};
mod native_actions;
mod native_touch;
pub use native_actions::{
    action_source_hint, captured_modifier, conflicting_modifiers, escape_pressed, mouse_button,
    NativeActionInput,
};

pub mod game_fonts;
mod game_ui;
pub use game_ui::{CanvasGeometry, CanvasRowGeometry};
mod game_ui_device;
mod game_ui_dropdown_paint;
mod game_ui_follow;
pub use game_ui_follow::{follow_on, game_ui_camera};
#[cfg(test)]
mod game_ui_direction_tests;
mod game_ui_navigation;
mod game_ui_sliced;
mod game_ui_text;
mod game_ui_world;
pub use game_ui_navigation::{GameUiInput, GameUiNavigation};
pub use game_ui_world::{input::WorldPointer, GameUiWorld};
mod host;
pub mod hud;
pub mod language_textures;
pub mod memory_snapshot;
mod net;
pub mod profile_capture;
pub mod profile_link;
pub use net::{
    game_key, Dialer, Discovery, NetConditions, NetDriver, DISCOVERY_PORT, JOIN_TIMEOUT,
    MAX_DELAY_MS, MAX_JITTER_MS, MAX_LOSS_PERCENT, MAX_STALL_PERCENT, SERVICE_INTERVAL, STALL_TIME,
};
mod resources;
pub mod sequence;
#[cfg(test)]
mod tests;

pub use eframe::egui;
pub use egui_winit::rot_set_clipboard_key_routing;
pub use host::offscreen::{Drawing, OffscreenGame, MAX_PICTURE_SIDE};
pub use host::{run, run_packaged_player, run_with_deferred_scene_renderer, HostOptions};

/// Process Resident: the resident set on Linux, the working set on Windows.
/// The editor and a Development Build both read it here.
#[cfg(target_os = "linux")]
pub fn resident_bytes() -> Option<u64> {
    rot_render::profiler::resident_bytes()
}

/// Process Resident: the resident set on Linux, the working set on Windows.
#[cfg(windows)]
pub fn resident_bytes() -> Option<u64> {
    Some(
        winsafe::HPROCESS::GetCurrentProcess()
            .GetProcessMemoryInfo()
            .ok()?
            .WorkingSetSize as u64,
    )
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn resident_bytes() -> Option<u64> {
    None
}

/// Sample the current committed endpoints at presentation time in either game host.
pub fn blended_game_camera(
    frame: &rot_scene::SceneDrawFrame,
    ctx: &egui::Context,
) -> Option<rot_scene::component_scene::TransformCameraPose> {
    let blend = frame.camera_blend()?;
    let now = rot_scene::presentation_clock::now();
    if blend.in_progress(now) {
        ctx.request_repaint();
        Some(blend.sample(now))
    } else {
        None
    }
}
pub use resources::ResourceRoot;

use rot_assets::Mesh;
use rot_scene::Scene;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

pub type MeshMap = BTreeMap<String, Arc<Mesh>>;
pub type TextureMap = BTreeMap<String, Arc<rot_assets::Texture>>;

fn checked_mesh_bytes(current: usize, additional: usize) -> Result<usize, String> {
    current
        .checked_add(additional)
        .filter(|bytes| *bytes <= rot_assets::MAX_RESOLVED_BYTES)
        .ok_or_else(|| {
            format!(
                "application meshes exceed {} MiB resolved geometry",
                rot_assets::MAX_RESOLVED_BYTES / (1024 * 1024)
            )
        })
}

fn checked_texture_bytes(current: usize, additional: usize) -> Result<usize, String> {
    current
        .checked_add(additional)
        .filter(|bytes| *bytes <= rot_assets::MAX_TEXTURE_RESOLVED_BYTES)
        .ok_or_else(|| {
            format!(
                "application textures exceed {} MiB resolved payload",
                rot_assets::MAX_TEXTURE_RESOLVED_BYTES / (1024 * 1024)
            )
        })
}

/// Validated immutable mesh snapshots alongside application-owned scene state.
/// Meshes and textures are replaced by whole maps, never changed in place; this
/// keeps retained GPU identities stable.
#[derive(Clone)]
pub struct Content {
    validation: std::sync::OnceLock<Result<(), String>>,
    transform_camera: Option<rot_scene::component_scene::TransformCameraPose>,
    scene: ContentScene,
    meshes: MeshMap,
    textures: TextureMap,
    /// Pages that hold the pictures of sprites and tilemaps.
    atlases: Option<Arc<rot_assets::AtlasMap>>,
    /// Textures that come and go with World Parts. One a script names while
    /// its part is away is drawn without its picture.
    on_demand: Arc<BTreeSet<String>>,
    /// `textures` as the draw frame's language draws them.
    shown: language_textures::ShownTextures,
}

#[derive(Clone)]
enum ContentScene {
    Behavior(rot_scene::SceneDrawFrame),
}

impl Content {
    pub fn new(scene: Scene, meshes: MeshMap) -> Result<Self, String> {
        Self::with_textures(scene, meshes, TextureMap::new())
    }

    /// Capture validated immutable texture/mesh payloads once; runtime edits only
    /// revalidate authored references, not every pixel or vertex on each UI pass.
    pub fn with_textures(
        scene: Scene,
        meshes: MeshMap,
        textures: TextureMap,
    ) -> Result<Self, String> {
        Self::with_scene(
            ContentScene::Behavior(rot_scene::SceneDrawFrame::new(scene, None)),
            meshes,
            textures,
            None,
        )
    }

    /// Construct application content from an already-validated component runtime draw frame.
    pub fn from_component_frame(
        frame: rot_scene::SceneDrawFrame,
        meshes: MeshMap,
        textures: TextureMap,
    ) -> Result<Self, String> {
        Self::from_packed_frame(frame, meshes, textures, None)
    }

    /// [`Self::from_component_frame`] with a build's atlas pages, which
    /// stand in for the pictures that only sprites and tilemaps name.
    pub fn from_packed_frame(
        frame: rot_scene::SceneDrawFrame,
        meshes: MeshMap,
        textures: TextureMap,
        atlases: Option<Arc<rot_assets::AtlasMap>>,
    ) -> Result<Self, String> {
        Self::with_scene(ContentScene::Behavior(frame), meshes, textures, atlases)
    }

    fn with_scene(
        scene: ContentScene,
        meshes: MeshMap,
        textures: TextureMap,
        atlases: Option<Arc<rot_assets::AtlasMap>>,
    ) -> Result<Self, String> {
        if meshes.keys().any(|id| textures.contains_key(id)) {
            return Err("application mesh/texture asset IDs must be distinct".into());
        }
        for (id, mesh) in &meshes {
            rot_assets::validate_mesh(mesh).map_err(|e| format!("mesh {id}: {e}"))?;
        }
        meshes.values().try_fold(0, |bytes, mesh| {
            checked_mesh_bytes(bytes, mesh.payload_bytes())
        })?;
        for (id, texture) in &textures {
            rot_scene::validate_id(id).map_err(|error| error.to_string())?;
            rot_assets::validate_texture(texture)
                .map_err(|error| format!("texture {id}: {error}"))?;
        }
        let pages = atlases.iter().flat_map(|atlases| atlases.pages());
        let pages = pages.map(|page| &page.texture);
        textures
            .values()
            .chain(pages)
            .try_fold(0, |bytes, texture| {
                checked_texture_bytes(
                    bytes,
                    texture.payload_bytes().max(texture.fallback_upload_bytes()),
                )
            })?;
        let content = Self {
            validation: Default::default(),
            transform_camera: None,
            scene,
            meshes,
            textures,
            atlases,
            on_demand: Default::default(),
            shown: Default::default(),
        };
        content.validate()?;
        Ok(content)
    }

    pub fn scene(&self) -> &Scene {
        let ContentScene::Behavior(scene) = &self.scene;
        scene.scene()
    }

    pub fn draw_frame(&self) -> &rot_scene::SceneDrawFrame {
        let ContentScene::Behavior(scene) = &self.scene;
        scene
    }

    pub fn has_player_camera(&self) -> bool {
        let ContentScene::Behavior(scene) = &self.scene;
        self.transform_camera.is_some()
            || scene.transform_camera().is_some()
            || scene.scene().player_view.is_some()
            || scene
                .hierarchy()
                .and_then(|hierarchy| hierarchy.player_view())
                .is_some()
    }

    pub fn transform_camera(&self) -> Option<rot_scene::component_scene::TransformCameraPose> {
        let ContentScene::Behavior(scene) = &self.scene;
        self.transform_camera.or(scene.transform_camera())
    }

    /// The camera pose to draw: `transform_camera` with the active camera's
    /// shake. Gameplay, picking and audio keep the steady pose.
    pub fn drawn_camera(&self) -> Option<rot_scene::component_scene::TransformCameraPose> {
        self.transform_camera
            .or_else(|| self.draw_frame().shaken_transform_camera())
    }

    /// Edit legacy behavior scene data.
    pub fn scene_mut(&mut self) -> &mut Scene {
        let ContentScene::Behavior(scene) = &mut self.scene;
        self.validation.take();
        scene.scene_mut()
    }
    pub fn set_behavior_draw_frame(&mut self, frame: &rot_scene::SceneDrawFrame) {
        let ContentScene::Behavior(scene) = &mut self.scene;
        if !std::ptr::eq(scene.scene(), frame.scene()) {
            self.validation.take();
        }
        *scene = frame.clone();
        self.shown.follow(&self.textures, frame.language_assets());
    }

    /// Hold these textures from now on. A missing one of `on_demand` is no
    /// error: it comes and goes with a World Part.
    pub fn set_textures(&mut self, textures: TextureMap, on_demand: &Arc<BTreeSet<String>>) {
        self.textures = textures;
        self.on_demand = Arc::clone(on_demand);
        self.validation.take();
        self.shown = Default::default();
        let ContentScene::Behavior(scene) = &self.scene;
        self.shown.follow(&self.textures, scene.language_assets());
    }

    /// Hold these meshes from now on.
    pub fn set_meshes(&mut self, meshes: MeshMap) {
        self.meshes = meshes;
        self.validation.take();
    }

    pub fn set_transform_camera(
        &mut self,
        camera: Option<rot_scene::component_scene::TransformCameraPose>,
    ) {
        self.transform_camera = camera;
    }

    pub fn meshes(&self) -> &MeshMap {
        &self.meshes
    }

    /// The textures to draw with: what the shown language uses, under the
    /// IDs the scene names.
    pub fn textures(&self) -> &TextureMap {
        self.shown
            .textures(&self.textures, self.draw_frame().language_assets())
    }

    /// A build's atlas pages.
    pub fn atlases(&self) -> Option<&Arc<rot_assets::AtlasMap>> {
        self.atlases.as_ref()
    }

    /// The textures as they were loaded, each under its own ID.
    pub fn loaded_textures(&self) -> &TextureMap {
        &self.textures
    }

    /// Check runtime scene mutations without scanning the immutable mesh payload again.
    pub fn validate(&self) -> Result<(), String> {
        let ContentScene::Behavior(scene) = &self.scene;
        self.validation
            .get_or_init(|| {
                if scene.is_component_frame() {
                    scene
                        .scene()
                        .lighting
                        .validate_clustered()
                        .map_err(|error| format!("application scene: {error}"))?;
                } else {
                    scene
                        .scene()
                        .validate()
                        .map_err(|error| format!("application scene: {error}"))?;
                }
                self.validate_references()
            })
            .clone()
    }

    fn validate_references(&self) -> Result<(), String> {
        let scene = self.scene();
        let ContentScene::Behavior(frame) = &self.scene;
        for object in &scene.objects {
            if let Some(material) = object
                .material
                .as_ref()
                .and_then(|id| scene.materials.get(id))
            {
                if let Some(name) = material
                    .base_color_render_texture
                    .as_ref()
                    .filter(|_| !frame.is_component_frame())
                {
                    return Err(format!(
                        "object {} render texture {} requires a component Camera output",
                        object.id, name.0
                    ));
                }
                let atlases = (self.atlases.as_deref()).filter(|_| {
                    object
                        .material
                        .as_deref()
                        .is_some_and(rot_scene::sprite::draws_picture)
                });
                for (texture, role) in creation::material_textures(material) {
                    if atlases.is_some_and(|atlases| atlases.holds(texture)) {
                        continue;
                    }
                    if self.on_demand.contains(texture) && !self.textures.contains_key(texture) {
                        continue;
                    }
                    let accepted = self.textures.get(texture).ok_or_else(|| format!("object {} requires missing texture {texture}; load accepted texture content before starting", object.id))?;
                    if accepted.role != role {
                        return Err(format!(
                            "object {} texture {texture} has the wrong role for its material slot",
                            object.id
                        ));
                    }
                    let generated = object
                        .mesh
                        .as_deref()
                        .and_then(|id| frame.generated_meshes().get(id));
                    if !generated.map_or_else(
                        || rot_render::object_has_complete_uvs(object, &self.meshes),
                        |mesh| mesh.has_complete_uvs(),
                    ) {
                        return Err(format!(
                            "object {} needs a mesh with complete UVs for its textured material",
                            object.id
                        ));
                    }
                }
            }
            if let Some(id) = &object.mesh {
                if !self.meshes.contains_key(id) && frame.generated_meshes().get(id).is_none() {
                    return Err(format!(
                        "object {} references missing mesh {id}; load that mesh before starting",
                        object.id
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Explicit fixed step; the host never passes wall-clock time into application behavior.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub tick: u64,
    pub dt: Duration,
}

/// Keyboard state after UI focus/consumption. Space is reserved for the host's Run/Pause.
#[derive(Clone, Debug, Default)]
pub struct InputFrame {
    pub pressed: Vec<egui::Key>,
    pub held: Vec<egui::Key>,
    pub modifiers: egui::Modifiers,
}

/// Current-frame overlay ownership, established before scene navigation/input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportInputOwnership {
    pub pointer: bool,
    pub keyboard: bool,
    pub keep_game_keyboard: bool,
}

/// Application state and rules remain independent from the host and editor.
/// Callbacks must preserve valid state on error; this host cannot roll back arbitrary state.
pub trait Application: 'static {
    fn content(&self) -> &Content;
    fn tick(&mut self, step: Step) -> Result<(), String>;
    fn reset(&mut self) -> Result<(), String>;
    /// Called by the native host after it has reported attached input devices.
    fn initialize_native(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// A scene switch starts a new simulation. Drop old catch-up debt so the
    /// first presented scene is its initial committed frame.
    /// The last gamepad rumble a committed tick asked for.
    fn take_rumble(&mut self) -> Option<rot_scene::input::RumbleCommand> {
        None
    }
    fn take_scene_switch(&mut self) -> bool {
        false
    }
    /// A committed host transition. Live output may pause or resume here.
    fn playback_changed(&mut self, _playing: bool) {}
    /// Called after a running Step and Content validation both succeed.
    fn live_step_committed(&mut self) {}
    /// Called after a manual Step commits while playback is paused.
    fn paused_step_committed(&mut self) {}
    /// The Stats overlay's Network row while the game is in a session.
    fn network_row(&self) -> Option<String> {
        None
    }
    /// The quality the game draws with after a script's `host.quality`
    /// change; `None` uses the project's level.
    fn quality(&self) -> Option<rot_scene::quality::ResolvedQuality> {
        None
    }
    /// The window as it is now, reported before each frame's ticks for
    /// `host.window.get()`. Only a host that owns a window calls it.
    fn set_window_state(&mut self, _state: rot_scene::window_settings::WindowState) {}
    /// The runtime's part of a memory snapshot: the Lua heap, decoded clips
    /// and sounds. Read only when the Profiler asks.
    fn memory_rows(&self) -> Vec<memory_snapshot::MemoryRow> {
        Vec::new()
    }
    /// What scripts asked of the window since the last call (`host.window`),
    /// taken once per frame after the frame's ticks.
    fn take_window_request(&mut self) -> Option<rot_scene::window_settings::WindowRequest> {
        None
    }
    /// The player changed the window themselves (F11) and the desktop
    /// confirmed it: remember it as a script's `host.window.set` would be.
    fn window_chosen(&mut self, _change: rot_scene::window_settings::WindowChange) {}
    /// Called once per native frame, after any ticks. A game in a session
    /// that did not tick this frame, because it is paused, on a paused
    /// menu or loading, keeps its connections alive here. True while a
    /// session is live: the host then draws a frame at least every
    /// [`SERVICE_INTERVAL`].
    fn service_network(&mut self) -> bool {
        false
    }
    /// The Development Build's Profiler is on: time the tick's systems and
    /// Lua callbacks. Off, the tick runs untimed.
    fn set_script_timing(&mut self, _on: bool) {}
    /// A line typed for the game's `host.commands`, from the Profiler
    /// link; it runs at the start of the next tick. Only a Development
    /// Build takes one.
    fn type_command(&mut self, _line: String) -> Result<(), String> {
        Err("This game does not take typed commands.".into())
    }
    /// What the ticks that ran typed commands logged since the last call.
    fn take_command_output(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// The script debugger's port, which the Profiler link offers to the
    /// editor. Only a Development Build has one, never a release build
    /// started with `--development`.
    fn debugger(&self) -> Option<std::sync::Arc<debug_link::Port>> {
        None
    }
    /// Between ticks: let the debugger's port attach to the engine or leave.
    fn sync_debugger(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Each tick's report since the last call, with its tick number, while
    /// timing is on.
    fn take_script_reports(&mut self) -> Option<Vec<(u64, rot_behavior::script_profile::Report)>> {
        None
    }
    /// The project path of a script source, such as `Assets/Door.lua`, to
    /// name the Profiler's callback rows. None keeps the source's own name.
    fn script_path(&self, _source_id: &str) -> Option<String> {
        None
    }
    fn ui(&mut self, _ui: &mut egui::Ui) -> Result<(), String> {
        Ok(())
    }
    /// Playback-aware controls. Existing applications retain their ordinary UI callback.
    fn ui_with_playback(&mut self, ui: &mut egui::Ui, _playing: bool) -> Result<(), String> {
        self.ui(ui)
    }
    /// Opt in to one completed UI frame of buffered gameplay/viewport actions.
    /// Legacy applications keep their established input/advance ordering.
    fn buffered_viewport_input(&self) -> bool {
        false
    }
    /// Safety cancellation and one pending action run before buffered advancement.
    /// This hook is called once per native UI frame, including discarded passes.
    fn viewport_frame_begin(&mut self, _ctx: &egui::Context) -> Result<(), String> {
        Ok(())
    }
    /// Register current geometry before navigation/picking, without advancing state
    /// or changing the captured scene. Interactive implementations must opt into
    /// buffered_viewport_input. Paint this same preparation through viewport_overlay
    /// after scene submission; queue actions for viewport_frame_begin.
    fn viewport_interaction(
        &mut self,
        _ui: &mut egui::Ui,
        _rect: egui::Rect,
    ) -> Result<ViewportInputOwnership, String> {
        Ok(ViewportInputOwnership::default())
    }
    /// A current Game keyboard lease allows an overlay to own only the pointer.
    fn viewport_interaction_with_game_focus(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        _game_focus: Option<egui::Id>,
    ) -> Result<ViewportInputOwnership, String> {
        self.viewport_interaction(ui, rect)
    }
    /// Discard unexecuted native viewport work on a raw focus-loss boundary.
    fn cancel_viewport_input(&mut self) {}
    /// Passive painting after advancement and viewport creation. The painter is
    /// clipped to the scene viewport. Existing applications need no overlay.
    fn viewport_overlay(
        &mut self,
        _painter: &egui::Painter,
        _rect: egui::Rect,
    ) -> Result<(), String> {
        Ok(())
    }
    fn input(&mut self, _input: &InputFrame) -> Result<(), String> {
        Ok(())
    }
    /// Opt-in authored logical actions. None preserves legacy keyboard routing.
    fn keyboard_actions(&self) -> Option<&rot_scene::input::ActionMap> {
        None
    }
    /// Admitted transitions only, after actual focused input-surface ownership.
    /// Hosts discard repeat/modifier/UI events; false cancels without key releases.
    fn action_input(
        &mut self,
        _owned: bool,
        _events: &[(rot_scene::input::InputKey, bool)],
    ) -> Result<(), String> {
        Ok(())
    }
    /// Ordered keyboard and optional pointer transitions for authored actions.
    fn action_physical_input(
        &mut self,
        events: &[(rot_scene::input::PhysicalInput, bool)],
    ) -> Result<(), String> {
        let keys = events
            .iter()
            .filter_map(|(input, pressed)| match input {
                rot_scene::input::PhysicalInput::Key(key) => Some((*key, *pressed)),
                rot_scene::input::PhysicalInput::Mouse(_)
                | rot_scene::input::PhysicalInput::Gamepad(_) => None,
            })
            .collect::<Vec<_>>();
        self.action_input(true, &keys)
    }
    fn action_native_frame(
        &mut self,
        frame: &rot_scene::input::NativeInputFrame,
    ) -> Result<(), String> {
        self.action_physical_input(&frame.transitions)
    }
    fn gamepad_connection_changed(&mut self, _connected: bool) {}
    /// Whether the first finger on a touch screen is also the mouse.
    fn touch_as_mouse(&self) -> bool {
        true
    }
    /// The Game view's size in physical pixels this frame, for Lua's
    /// conversions between the screen and the world.
    fn game_screen_changed(&mut self, _size: Option<[u32; 2]>) {}
    fn binding_capture_active(&self) -> bool {
        false
    }

    fn game_ui_session(&self) -> Option<&rot_scene::game_ui::UiSession> {
        None
    }
    fn has_game_ui_buttons(&self) -> bool {
        false
    }
    /// Whether the Game UI takes pointer input: a control, or a scrolling
    /// group whatever its children are.
    fn game_ui_takes_pointer(&self) -> bool {
        self.has_game_ui_buttons()
    }
    fn game_ui_owns_pointer(&self) -> bool {
        false
    }
    fn viewport_game_ui(
        &mut self,
        _ui: &mut egui::Ui,
        _rect: egui::Rect,
        _keyboard: bool,
        _pointer: bool,
        _pad: Option<&mut rot_scene::input::GamepadFrame>,
    ) -> Result<GameUiInput, String> {
        Ok(GameUiInput::default())
    }
    /// Whether a Canvas in the world may take the pointer.
    fn world_ui_takes_pointer(&self) -> bool {
        false
    }
    /// Give the pointer to the Canvas in the world under it, after the
    /// Canvas on screen had its turn. `rect` is the whole Game image.
    fn viewport_world_ui(
        &mut self,
        _ctx: &egui::Context,
        _rect: egui::Rect,
        _pointer: WorldPointer<'_>,
    ) -> Result<GameUiInput, String> {
        Ok(GameUiInput::default())
    }
    /// What paints this frame's Canvases in the world, just before it is
    /// drawn; none in a game without one.
    fn world_ui(&mut self, _ctx: &egui::Context) -> Option<rot_render::world_ui::WorldUi> {
        None
    }
    fn take_game_ui_effect(&mut self) -> rot_scene::game_ui::UiEffect {
        rot_scene::game_ui::UiEffect::default()
    }

    /// When present the game uses pointer input, even with an empty action map.
    fn game_cursor_settings(&self) -> Option<rot_scene::input::CursorSettings> {
        None
    }
    /// Must not evaluate scripts or block. Pause/error/reset revoke pending input.
    fn cancel_action_input(&mut self) {}

    /// Return false to veto native close and present application-owned recovery UI.
    fn request_close(&mut self) -> bool {
        true
    }
    /// Consume a successful document replacement request through the host Reset lifecycle.
    fn take_reset_request(&mut self) -> bool {
        false
    }
    fn selected(&self) -> Option<&str> {
        None
    }
    fn select(&mut self, _id: &str) {}
    /// A normal completion condition pauses scheduling without turning it into an error.
    fn completed(&self) -> bool {
        false
    }
    /// The graphics adapter the native host renders with, as "name
    /// (backend, driver)". Called once before the first frame.
    fn graphics_adapter(&mut self, _adapter: &str) {}
}

/// Headless lifecycle and fixed-step scheduling, also used by the native host.
pub struct Runtime<A: Application> {
    app: A,
    tick: u64,
    dt: Duration,
    running: bool,
    /// The script debugger paused the game between two ticks.
    waiting: bool,
    accumulator: Duration,
    /// Rumble for the host to play or stop; the latest request wins.
    rumble: Option<(rot_scene::input::RumbleCommand, Option<RumbleStop>)>,
}

impl<A: Application> Runtime<A> {
    pub fn new(app: A, tick_duration: Duration) -> Result<Self, String> {
        if !(Duration::from_millis(1)..=Duration::from_secs(1)).contains(&tick_duration) {
            return Err("tick duration must be 1 ms..=1 s".into());
        }
        app.content().validate()?;
        Ok(Self {
            app,
            tick: 0,
            dt: tick_duration,
            running: false,
            waiting: false,
            accumulator: Duration::ZERO,
            rumble: None,
        })
    }
    pub fn app(&self) -> &A {
        &self.app
    }
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    /// Ticks run. False too while the game waits for the script debugger.
    pub fn is_running(&self) -> bool {
        self.running && !self.waiting
    }
    /// The script debugger paused the game between two ticks, after a step
    /// past the end of a callback. It runs on when the editor continues.
    pub fn waits_for_debugger(&self) -> bool {
        self.waiting
    }
    /// Let the debugger attach or leave, and say whether the game waits.
    fn debugger_pauses(&mut self) -> Result<bool, String> {
        let Some(port) = self.app.debugger() else {
            return Ok(false);
        };
        self.app.sync_debugger()?;
        let waiting = port.paused();
        if self.waiting != waiting {
            let running = self.is_running();
            self.waiting = waiting;
            self.playback_follows(running);
        }
        Ok(waiting)
    }
    fn playback_follows(&mut self, was: bool) {
        let running = self.is_running();
        if !running {
            self.app.cancel_action_input();
            self.stop_rumble(RumbleStop::Paused);
        }
        if was != running {
            self.app.playback_changed(running);
        }
        self.accumulator = Duration::ZERO;
    }
    fn stop_rumble(&mut self, moment: RumbleStop) {
        self.rumble = Some((rot_scene::input::RumbleCommand::Stop, Some(moment)));
    }
    /// Rumble the host should play or stop, with the moment that stopped it.
    /// A headless run never takes it, so no device is touched.
    pub fn take_rumble(&mut self) -> Option<(rot_scene::input::RumbleCommand, Option<RumbleStop>)> {
        self.rumble.take()
    }
    pub fn set_running(&mut self, running: bool) {
        let was = self.is_running();
        self.running = running;
        self.playback_follows(was);
    }
    pub fn step(&mut self) -> Result<(), String> {
        match self.debugger_pauses() {
            Ok(false) => {}
            Ok(true) => return Ok(()),
            Err(error) => {
                self.set_running(false);
                return Err(error);
            }
        }
        if self.app.game_ui_session().is_some_and(|ui| ui.paused) {
            return Ok(());
        }
        if self.app.completed() {
            self.set_running(false);
            return Ok(());
        }
        let result = (|| {
            let tick = self
                .tick
                .checked_add(1)
                .ok_or("application tick overflow; Reset to restart")?;
            self.app.tick(Step { tick, dt: self.dt })?;
            self.app.content().validate()?;
            self.tick = tick;
            if let Some(command) = self.app.take_rumble() {
                self.rumble = Some((command, None));
            }
            if self.app.take_scene_switch() {
                self.stop_rumble(RumbleStop::SceneChanged);
                self.accumulator = Duration::ZERO;
                self.app.playback_changed(self.running);
            }
            if self.running {
                self.app.live_step_committed();
            } else {
                self.app.paused_step_committed();
            }
            if self.app.completed() {
                self.set_running(false);
            }
            Ok(())
        })();
        if result.is_err() {
            self.set_running(false);
        }
        result
    }
    /// Reset pauses and clears scheduling debt. Applications restore their own initial state.
    pub fn reset(&mut self) -> Result<(), String> {
        self.set_running(false);
        self.stop_rumble(RumbleStop::Stopped);
        self.app.reset()?;
        self.app.content().validate()?;
        self.tick = 0;
        Ok(())
    }
    /// Interactive time is clamped to max(250 ms, one tick), at most four ticks per UI frame.
    /// Surplus debt is dropped after a stall/suspend; use explicit step for reproducible replay.
    pub fn advance(&mut self, elapsed: Duration) -> Result<usize, String> {
        // Also while the game is paused: the port asks for this frame when the
        // editor attaches or detaches.
        if self.debugger_pauses()? || !self.running {
            return Ok(0);
        }
        if self.app.completed() {
            self.set_running(false);
            return Ok(0);
        }
        if self.app.game_ui_session().is_some_and(|ui| ui.paused) {
            self.accumulator = Duration::ZERO;
            return Ok(0);
        }
        self.accumulator += elapsed.min(self.dt.max(Duration::from_millis(250)));
        let mut count = 0;
        while self.running
            && self.accumulator >= self.dt
            && count < 4
            && !self.app.game_ui_session().is_some_and(|ui| ui.paused)
        {
            self.accumulator -= self.dt;
            let before = self.tick;
            self.step()?;
            if self.waiting && self.tick == before {
                break;
            }
            count += 1;
        }
        if self.accumulator >= self.dt {
            self.accumulator = Duration::ZERO;
        }
        Ok(count)
    }
}
