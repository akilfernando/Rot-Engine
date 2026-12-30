//! Immutable runtime scene data shared by simulation and viewport consumers.
mod between;
mod camera;
use crate::camera_output::{ordered_outputs, CameraOutput, CameraOutputView};
use crate::component_scene::{
    CameraSelectionReason, CameraView, ChaseLook, Component, ComponentScene, Geometry,
    MeshLodLevel, ObjectHierarchy, ThirdPersonFollowView, TransformCameraPose, TransformLens,
    TransformProjection,
};
use crate::foliage::FoliageRows;
use crate::{
    AreaShape, Light, LightKind, Lighting, Object, PlayerView, ResolvedPlayerView, ResolvedPoses,
    Scene, SceneError, Transform, MAX_CLUSTERED_LOCAL_LIGHTS, MAX_DIRECTIONAL_LIGHTS,
};
pub(crate) use camera::orbit_pose;
use camera::ActiveSelection;
pub use camera::{raise_camera_priorities, ActiveCamera, CameraBlend};
use glam::{DMat4, DQuat, EulerRot, Mat3, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightRuntimeOverride {
    pub intensity: Option<f32>,
    pub color: Option<[f32; 3]>,
    pub enabled: Option<bool>,
    /// A Point, Spot or Area light's range, 0.1..10000.
    pub range: Option<f32>,
    /// A Spot light's outer half-angle in degrees, 1..90. Its inner angle is
    /// held below it.
    pub spot_angle: Option<f32>,
    /// Bit `n` lights objects on collision layer `n`.
    pub affects_layers: Option<u32>,
    /// Whether a Point or Spot light shows in fog with Light Shafts on.
    pub light_shafts: Option<bool>,
    /// A rectangle Area light's sides, 0.01..1000.
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// A disc Area light's radius, 0.01..500.
    pub radius: Option<f32>,
}

impl LightRuntimeOverride {
    /// Whether it changes how the light is drawn; `enabled` changes the
    /// scene component instead.
    pub fn draws(&self) -> bool {
        self.intensity.is_some()
            || self.color.is_some()
            || self.affects_layers.is_some()
            || self.light_shafts.is_some()
            || self.shapes()
    }

    /// Whether it changes the light's kind: its range, cone or shape.
    pub fn shapes(&self) -> bool {
        self.range.is_some()
            || self.spot_angle.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.radius.is_some()
    }

    /// Check the values a script or a Timeline set.
    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        if let Some(intensity) = self.intensity {
            Light::validate_intensity(f64::from(intensity))?;
        }
        if let Some(color) = self.color {
            if !color
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            {
                return Err(SceneError::Invalid(format!(
                    "invalid runtime color on light {id}"
                )));
            }
        }
        if self
            .range
            .is_some_and(|range| !(LIGHT_RANGE.0..=LIGHT_RANGE.1).contains(&range))
        {
            return Err(SceneError::Invalid(format!(
                "light range on {id} must be finite in 0.1..=10000"
            )));
        }
        if self
            .spot_angle
            .is_some_and(|angle| !(SPOT_ANGLE.0..=SPOT_ANGLE.1).contains(&angle))
        {
            return Err(SceneError::Invalid(format!(
                "spot angle on {id} must be finite in 1..=90 degrees"
            )));
        }
        let within = |value: Option<f32>, (low, high): (f32, f32)| {
            value.is_none_or(|value| (low..=high).contains(&value))
        };
        if !within(self.width, crate::AREA_SIZE)
            || !within(self.height, crate::AREA_SIZE)
            || !within(self.radius, crate::AREA_RADIUS)
        {
            return Err(SceneError::Invalid(format!(
                "area light size on {id} must be in 0.01..=1000 and radius in 0.01..=500"
            )));
        }
        Ok(())
    }

    /// The light's kind with this range, spot angle and area shape. A spot's
    /// inner angle is held below its outer one; a value the kind does not
    /// have is left out.
    pub fn shape(&self, kind: &LightKind) -> LightKind {
        let mut kind = kind.clone();
        match &mut kind {
            LightKind::Directional { .. } => {}
            LightKind::Point { range, .. } => {
                *range = self.range.unwrap_or(*range);
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                ..
            } => {
                *range = self.range.unwrap_or(*range);
                if let Some(angle) = self.spot_angle {
                    *outer_degrees = angle;
                    *inner_degrees = inner_degrees.min(angle * 0.99);
                }
            }
            LightKind::Area { shape, range, .. } => {
                *range = self.range.unwrap_or(*range);
                match shape {
                    AreaShape::Rectangle { width, height } => {
                        *width = self.width.unwrap_or(*width);
                        *height = self.height.unwrap_or(*height);
                    }
                    AreaShape::Disc { radius } => {
                        *radius = self.radius.unwrap_or(*radius);
                    }
                }
            }
        }
        kind
    }
}

/// The range a light's range override is held to.
pub const LIGHT_RANGE: (f32, f32) = (0.1, 10_000.0);
/// The range a spot angle override is held to, in degrees.
pub const SPOT_ANGLE: (f32, f32) = (1.0, 90.0);

/// A Transform camera's clip planes and orthographic size, set during Play.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraLensOverride {
    pub near: Option<f32>,
    pub far: Option<f32>,
    /// An orthographic camera's vertical size.
    pub size: Option<f32>,
    /// A camera on a Path: its Position along the path.
    pub path_position: Option<f32>,
}

/// The ranges camera lens overrides are held to.
pub const NEAR_CLIP: (f32, f32) = (0.01, 1000.0);
pub const FAR_CLIP: (f32, f32) = (0.1, 1_000_000.0);
pub const ORTHOGRAPHIC_SIZE: (f32, f32) = (0.01, 10_000.0);
/// The clip planes a perspective camera without its own draws with.
pub const DEFAULT_CLIP: (f32, f32) = (0.1, 1000.0);

impl CameraLensOverride {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Put the overrides on a resolved pose. A far plane at or before the
    /// near one is held just beyond it.
    pub fn apply(&self, pose: &mut TransformCameraPose) -> Result<(), SceneError> {
        let within = |value: Option<f32>, (low, high): (f32, f32)| {
            value.is_none_or(|value| (low..=high).contains(&value))
        };
        if !within(self.near, NEAR_CLIP)
            || !within(self.far, FAR_CLIP)
            || !within(self.size, ORTHOGRAPHIC_SIZE)
        {
            return Err(SceneError::Invalid(
                "Camera clip planes or orthographic size are out of range.".into(),
            ));
        }
        if self.near.is_some() || self.far.is_some() {
            let clip = pose.clip.unwrap_or(crate::component_scene::CameraClip {
                near: DEFAULT_CLIP.0,
                far: Some(DEFAULT_CLIP.1),
            });
            let near = self.near.unwrap_or(clip.near);
            let far = self.far.or(clip.far).map(|far| far.max(near * 1.001));
            pose.clip = Some(crate::component_scene::CameraClip { near, far });
        }
        if let (Some(size), TransformProjection::Orthographic { vertical_size }) =
            (self.size, &mut pose.projection)
        {
            *vertical_size = size;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshRuntimeOverride {
    pub tint: Option<[f32; 4]>,
    pub enabled: Option<bool>,
    pub cast_shadows: Option<crate::CastShadows>,
    /// A material a script swapped in: the ID of a material in the scene.
    pub material: Option<String>,
    /// Values a script set on this renderer alone. The draw gets its own
    /// copy of its material with these written over it; the shared
    /// material and other renderers using it are unchanged.
    pub material_values: Option<Arc<crate::MaterialOverrides>>,
}

impl MeshRuntimeOverride {
    /// The material ID a renderer with per-object values draws: its own
    /// copy, named after the component.
    pub fn values_material_id(component: &str) -> String {
        format!("script.{component}")
    }
}

/// Renderers that may hold per-object material values at once. Each one
/// draws its own material copy, so it no longer batches with renderers
/// that share its material.
pub const MAX_SCRIPT_MATERIAL_COPIES: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeVisualOverrides {
    pub lights: BTreeMap<String, LightRuntimeOverride>,
    pub meshes: BTreeMap<String, MeshRuntimeOverride>,
    /// Lens Flares switched or dimmed.
    pub flares: BTreeMap<String, crate::lens_flare::FlareRuntimeOverride>,
    /// Light 2Ds switched or changed.
    pub lights_2d: BTreeMap<String, crate::light_2d::Light2dRuntimeOverride>,
    pub object_enabled: BTreeMap<usize, bool>,
    pub camera_fovs: BTreeMap<String, f32>,
    /// Transform cameras' clip planes and orthographic sizes.
    pub camera_lenses: BTreeMap<String, CameraLensOverride>,
    pub ui: Arc<BTreeMap<String, crate::game_ui::UiOverride>>,
    /// Blend shape weights of Mesh Renderers whose shapes the game moved:
    /// every weight of the renderer, in place of the scene's.
    pub shapes: BTreeMap<String, Arc<crate::ShapeWeights>>,
}

impl RuntimeVisualOverrides {
    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
            && self.meshes.is_empty()
            && self.flares.is_empty()
            && self.lights_2d.is_empty()
            && self.object_enabled.is_empty()
            && self.camera_fovs.is_empty()
            && self.camera_lenses.is_empty()
            && self.ui.is_empty()
            && self.shapes.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct SceneDrawFrame {
    scene: Arc<Scene>,
    hierarchy: Option<Arc<HierarchyDraw>>,
    transform_camera: Option<TransformCameraPose>,
    component_backed: bool,
    active_camera: ActiveSelection,
    primary_viewport: Option<([f32; 4], i32)>,
    camera_blend: Option<Arc<CameraBlend>>,
    camera_outputs: Option<Arc<[CameraOutputView]>>,
    chase_cameras: Option<Arc<[ChaseCameraSample]>>,
    ui: Option<crate::game_ui::UiFrame>,
    /// Present when a Text in the Canvas sizes its rectangle.
    ui_fit: Option<Arc<crate::game_ui::fit::UiFitPlan>>,
    /// Present when a Canvas element follows an object this frame.
    ui_follow: Option<Arc<crate::game_ui::follow::UiFollowFrame>>,
    /// Present when a Canvas is in the world.
    ui_world: Option<Arc<crate::game_ui::world::UiWorldFrame>>,
    audio: Option<Arc<crate::component_audio::AudioFrame>>,
    /// What the tick worked out from how sources and the listener moved;
    /// present while a source uses it.
    audio_motion: Option<Arc<crate::component_audio::AudioMotion>>,
    particles: Option<Arc<crate::particles::ParticleFrame>>,
    sprites: Option<Arc<crate::sprite::SpriteFrame>>,
    /// Meshes built from components, such as tilemaps.
    meshes: crate::tilemap::GeneratedMeshes,
    /// Seconds of Play for material shaders; 0 outside Play.
    shader_time: f32,
    /// Post-processing a script set while the game runs, drawn instead of
    /// the scene's own. Never saved.
    post_override: Option<Arc<crate::PostProcess>>,
    /// Wind a script set while the game runs, drawn instead of the scene's
    /// own. Never saved.
    wind_override: Option<crate::wind::Wind>,
    /// Shake added to cameras' drawn views; poses above stay steady.
    camera_shakes: Option<Arc<[crate::camera_shake::CameraShakeSample]>>,
    /// Confined cameras' boxes, sorted by camera, that hold the drawn view,
    /// shake and all.
    camera_confines: Option<Arc<[crate::camera_confine::ConfineBox]>>,
    /// Shapes scripts drew with `host.debug`, shown while the game runs.
    debug_shapes: Option<Arc<crate::debug_draw::DebugShapes>>,
    /// Objects' layers, resolved with project settings and run-time
    /// `set_layer`, while a camera hides a layer.
    object_layers: Option<Arc<crate::camera_culling::ObjectLayers>>,
    /// A Timeline's fade over the game picture: colour and alpha. Picture
    /// only; never saved and never read by scripts.
    screen_fade: Option<[f32; 4]>,
    /// The project's Shader Values and what each holds this frame.
    shader_values: Option<Arc<crate::shader_values::ShaderValues>>,
    /// The pictures and sounds the shown language uses instead of the ones
    /// named here; none in a project without the table.
    language_assets: Option<Arc<crate::localization::assets::AssetChoices>>,
}

impl SceneDrawFrame {
    pub fn new(scene: Scene, hierarchy: Option<Arc<HierarchyDraw>>) -> Self {
        Self::from_snapshot(Arc::new(scene), hierarchy)
    }

    pub fn from_snapshot(scene: Arc<Scene>, hierarchy: Option<Arc<HierarchyDraw>>) -> Self {
        Self {
            scene,
            hierarchy,
            transform_camera: None,
            component_backed: false,
            active_camera: None,
            primary_viewport: None,
            camera_outputs: None,
            chase_cameras: None,
            camera_blend: None,
            ui: None,
            ui_fit: None,
            ui_follow: None,
            ui_world: None,
            audio: None,
            audio_motion: None,
            particles: None,
            sprites: None,
            meshes: Default::default(),
            shader_time: 0.0,
            post_override: None,
            wind_override: None,
            camera_shakes: None,
            camera_confines: None,
            debug_shapes: None,
            object_layers: None,
            screen_fade: None,
            shader_values: None,
            language_assets: None,
        }
    }

    /// Build a draw frame directly from precomputed flat component world matrices and lighting.
    pub fn component_frame(
        scene: Arc<Scene>,
        hierarchy: Arc<HierarchyDraw>,
        transform_camera: Option<TransformCameraPose>,
    ) -> Self {
        Self {
            scene,
            hierarchy: Some(hierarchy),
            transform_camera,
            component_backed: true,
            active_camera: None,
            primary_viewport: None,
            camera_outputs: None,
            chase_cameras: None,
            camera_blend: None,
            ui: None,
            ui_fit: None,
            ui_follow: None,
            ui_world: None,
            audio: None,
            audio_motion: None,
            particles: None,
            sprites: None,
            meshes: Default::default(),
            shader_time: 0.0,
            post_override: None,
            wind_override: None,
            camera_shakes: None,
            camera_confines: None,
            debug_shapes: None,
            object_layers: None,
            screen_fade: None,
            shader_values: None,
            language_assets: None,
        }
    }

    /// The colour and alpha a Timeline fade lays over the whole game
    /// picture, Game UI included; `None` when the picture is clear.
    pub fn screen_fade(&self) -> Option<[f32; 4]> {
        self.screen_fade
    }

    pub fn set_screen_fade(&mut self, fade: Option<[f32; 4]>) {
        self.screen_fade = fade;
    }

    /// The project's Shader Values and what each holds this frame; none in
    /// a project without any.
    pub fn shader_values(&self) -> Option<&Arc<crate::shader_values::ShaderValues>> {
        self.shader_values.as_ref()
    }

    pub fn set_shader_values(&mut self, values: Option<Arc<crate::shader_values::ShaderValues>>) {
        self.shader_values = values;
    }

    /// What the shown language uses instead of the pictures and sounds this
    /// frame names. Hosts pick with it once, where textures are drawn and
    /// where a sound starts; everything else names the original.
    pub fn language_assets(&self) -> Option<&Arc<crate::localization::assets::AssetChoices>> {
        self.language_assets.as_ref()
    }

    pub fn set_language_assets(
        &mut self,
        choices: Option<&Arc<crate::localization::assets::AssetChoices>>,
    ) {
        self.language_assets = choices.cloned();
    }

    /// Every object's layer for cameras' Culling Layers; none while no
    /// camera hides a layer.
    pub fn object_layers(&self) -> Option<&Arc<crate::camera_culling::ObjectLayers>> {
        self.object_layers.as_ref()
    }

    pub fn set_object_layers(&mut self, layers: Option<Arc<crate::camera_culling::ObjectLayers>>) {
        self.object_layers = layers;
    }

    pub fn particles(&self) -> Option<&Arc<crate::particles::ParticleFrame>> {
        self.particles.as_ref()
    }

    pub fn set_particles(&mut self, particles: Option<Arc<crate::particles::ParticleFrame>>) {
        self.particles = particles;
    }

    /// Sprite cells and Sorting Orders that differ from their materials.
    pub fn sprites(&self) -> Option<&Arc<crate::sprite::SpriteFrame>> {
        self.sprites.as_ref()
    }

    pub fn set_sprites(&mut self, sprites: Option<Arc<crate::sprite::SpriteFrame>>) {
        self.sprites = sprites;
        // A flip a script made turns the skins of sprites with a rig.
        if let Some(draw) = (self.hierarchy.as_mut()).filter(|draw| !draw.rig_rows.is_empty()) {
            let draw = Arc::make_mut(draw);
            crate::sprite_rig::show_flips(
                &mut draw.rig_rows,
                self.sprites.as_deref(),
                &draw.skin_ranges,
                &mut draw.skin_matrices,
            );
        }
    }

    fn with_sprites(mut self, sprites: Option<Arc<crate::sprite::SpriteFrame>>) -> Self {
        self.sprites = sprites;
        self
    }

    /// Meshes built from components, read before the asset meshes.
    pub fn generated_meshes(&self) -> &crate::tilemap::GeneratedMeshes {
        &self.meshes
    }

    fn with_meshes(mut self, meshes: &crate::tilemap::GeneratedMeshes) -> Self {
        self.meshes = meshes.clone();
        self
    }

    pub fn shader_time(&self) -> f32 {
        self.shader_time
    }

    pub fn set_shader_time(&mut self, seconds: f32) {
        self.shader_time = seconds;
    }

    /// The post-processing to draw: a running game's, or the scene's own.
    pub fn post_process(&self) -> Option<&crate::PostProcess> {
        match &self.post_override {
            Some(post) => Some(post),
            None => self.scene.post_process.as_ref(),
        }
    }

    /// What a running game set over the scene's post-processing, if anything.
    pub fn post_override(&self) -> Option<&Arc<crate::PostProcess>> {
        self.post_override.as_ref()
    }

    pub fn set_post_override(&mut self, post: Option<Arc<crate::PostProcess>>) {
        self.post_override = post;
    }

    /// The wind to draw: a running game's, or the scene's own; calm when
    /// neither is set.
    pub fn wind(&self) -> crate::wind::Wind {
        self.wind_override.or(self.scene.wind).unwrap_or_default()
    }

    /// What a running game set over the scene's Wind, if anything.
    pub fn wind_override(&self) -> Option<crate::wind::Wind> {
        self.wind_override
    }

    pub fn set_wind_override(&mut self, wind: Option<crate::wind::Wind>) {
        self.wind_override = wind;
    }

    /// Shapes scripts drew with `host.debug`, if any are showing.
    pub fn debug_shapes(&self) -> Option<&Arc<crate::debug_draw::DebugShapes>> {
        self.debug_shapes.as_ref()
    }

    pub fn set_debug_shapes(&mut self, shapes: Option<Arc<crate::debug_draw::DebugShapes>>) {
        self.debug_shapes = shapes;
    }

    /// The same frame without debug shapes, for a view that hides them.
    pub fn without_debug_shapes(&self) -> std::borrow::Cow<'_, Self> {
        if self.debug_shapes.is_none() {
            std::borrow::Cow::Borrowed(self)
        } else {
            let mut frame = self.clone();
            frame.debug_shapes = None;
            std::borrow::Cow::Owned(frame)
        }
    }

    pub fn audio(&self) -> Option<&Arc<crate::component_audio::AudioFrame>> {
        self.audio.as_ref()
    }

    /// What the tick worked out from how sources and the listener moved.
    pub fn audio_motion(&self) -> Option<&Arc<crate::component_audio::AudioMotion>> {
        self.audio_motion.as_ref()
    }

    pub fn set_audio_motion(&mut self, motion: Option<Arc<crate::component_audio::AudioMotion>>) {
        self.audio_motion = motion;
    }

    fn with_audio(mut self, audio: Option<Arc<crate::component_audio::AudioFrame>>) -> Self {
        self.audio = audio;
        self
    }

    pub fn audio_listener(
        &self,
        now: std::time::Instant,
    ) -> Option<crate::component_audio::AudioPose> {
        self.audio
            .as_ref()
            .and_then(|audio| audio.listener)
            .or_else(|| {
                self.blended_camera(now)
                    .or_else(|| self.camera_pose())
                    .map(Into::into)
            })
    }

    pub fn ui(&self) -> Option<&crate::game_ui::UiFrame> {
        self.ui.as_ref()
    }

    /// What the Canvas needs to place Texts that size their rectangle;
    /// none when no Text does. See [`crate::game_ui::UiFrame::fit`].
    pub fn ui_fit(&self) -> Option<&Arc<crate::game_ui::fit::UiFitPlan>> {
        self.ui_fit.as_ref()
    }

    /// Where each element that follows an object has its point in the
    /// world this frame; none when nothing follows. See
    /// [`crate::game_ui::follow`].
    pub fn ui_follow(&self) -> Option<&Arc<crate::game_ui::follow::UiFollowFrame>> {
        self.ui_follow.as_ref()
    }

    /// The Canvases in the world; none in a scene without one. See
    /// [`crate::game_ui::world`].
    pub fn ui_world(&self) -> Option<&Arc<crate::game_ui::world::UiWorldFrame>> {
        self.ui_world.as_ref()
    }

    /// Whether `find` holds for the Canvas on screen or for one in the world.
    pub fn any_ui(&self, find: impl Fn(&crate::game_ui::UiFrame) -> bool) -> bool {
        self.ui().is_some_and(&find)
            || self
                .ui_world()
                .is_some_and(|world| world.shown().any(|(index, ..)| find(&world.ui(index))))
    }

    /// Change the Canvases in the world, when there are any.
    fn edit_ui_world(&mut self, edit: impl FnOnce(&mut crate::game_ui::world::UiWorldFrame)) {
        if let Some(world) = &mut self.ui_world {
            edit(Arc::make_mut(world));
        }
    }

    /// What may stand between the camera and a Canvas in the world.
    pub fn set_ui_blocker(
        &mut self,
        blocker: Option<Arc<dyn crate::game_ui::world::UiRayBlocker>>,
    ) {
        self.edit_ui_world(|world| world.blocker = blocker);
    }

    fn with_ui_world(mut self, world: Option<Arc<crate::game_ui::world::UiWorldFrame>>) -> Self {
        self.ui_world = world;
        self
    }

    fn with_ui_follow(
        mut self,
        follow: Option<Arc<crate::game_ui::follow::UiFollowFrame>>,
    ) -> Self {
        self.ui_follow = follow;
        self
    }

    fn with_ui(
        mut self,
        plan: Option<&Arc<crate::game_ui::UiDrawPlan>>,
        fit: Option<&Arc<crate::game_ui::fit::UiFitPlan>>,
        mirror: Option<&Arc<crate::game_ui::mirror::UiMirror>>,
    ) -> Self {
        self.ui_fit = fit.cloned();
        self.ui = plan.map(|plan| crate::game_ui::UiFrame {
            plan: Arc::clone(plan),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: crate::game_ui::mirror::UiDirection {
                right_to_left: false,
                mirror: mirror.cloned(),
            },
        });
        self
    }

    pub fn with_ui_overrides(
        mut self,
        overrides: &Arc<BTreeMap<String, crate::game_ui::UiOverride>>,
    ) -> Self {
        if let Some(ui) = &mut self.ui {
            ui.overrides = Arc::clone(overrides);
        }
        self.edit_ui_world(|world| world.overrides = Arc::clone(overrides));
        self
    }

    /// Give the frame's Canvas the current language's strings, the language
    /// and whether it reads from right to left.
    pub fn set_ui_strings(
        &mut self,
        (strings, language, right_to_left): (&Arc<BTreeMap<String, String>>, &Arc<str>, bool),
    ) {
        if let Some(ui) = &mut self.ui {
            ui.show_language(strings, language, right_to_left);
        }
        self.edit_ui_world(|world| {
            world.strings = Arc::clone(strings);
            world.language = Arc::clone(language);
            world.right_to_left = right_to_left;
        });
    }

    /// Place the Canvases on screen that ask for it inside the safe area.
    pub fn keep_ui_inside(&mut self, area: crate::game_ui::safe_area::SafeParts) {
        if let Some(ui) = &mut self.ui {
            crate::game_ui::safe_area::SafePlacer::default().place(ui, area);
        }
    }

    /// Give the frame's Canvas what its `{action:jump}` places show.
    pub fn set_ui_prompts(&mut self, prompts: &Arc<crate::input::ActionPrompts>) {
        if let Some(ui) = &mut self.ui {
            if !Arc::ptr_eq(&ui.prompts, prompts) {
                ui.prompts = Arc::clone(prompts);
            }
        }
        self.edit_ui_world(|world| world.prompts = Arc::clone(prompts));
    }

    pub fn is_component_frame(&self) -> bool {
        self.component_backed
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn snapshot(&self) -> Arc<Scene> {
        self.scene.clone()
    }

    pub fn hierarchy(&self) -> Option<&Arc<HierarchyDraw>> {
        self.hierarchy.as_ref()
    }

    pub fn with_transform_camera(mut self, camera: Option<TransformCameraPose>) -> Self {
        self.transform_camera = camera;
        self
    }

    pub fn transform_camera(&self) -> Option<TransformCameraPose> {
        self.transform_camera
    }

    pub fn active_camera(&self) -> Option<&ActiveCamera> {
        self.active_camera.as_deref()
    }

    pub fn has_screen_camera_outputs(&self) -> bool {
        self.primary_viewport().is_some()
            || self
                .camera_outputs()
                .iter()
                .any(|camera| matches!(camera.output.as_ref(), CameraOutput::Viewport { .. }))
    }

    pub fn primary_viewport(&self) -> Option<([f32; 4], i32)> {
        self.primary_viewport
    }

    pub fn camera_outputs(&self) -> &[CameraOutputView] {
        self.camera_outputs.as_deref().unwrap_or_default()
    }

    pub fn camera_pose(&self) -> Option<TransformCameraPose> {
        self.transform_camera
            .or_else(|| self.hierarchy.as_ref()?.player_view().map(orbit_pose))
    }

    /// The physics-resolved pose of an enabled chase rig at the committed tick.
    pub fn chase_camera_pose(&self, id: &str) -> Option<TransformCameraPose> {
        let samples = self.chase_cameras.as_deref()?;
        chase_sample(samples, id).map(|sample| sample.pose)
    }

    pub fn chase_camera_samples(&self) -> Option<&Arc<[ChaseCameraSample]>> {
        self.chase_cameras.as_ref()
    }

    /// Update the active view and any secondary camera outputs from the same samples.
    pub fn set_chase_camera_samples(&mut self, samples: Arc<[ChaseCameraSample]>) {
        if let Some(pose) = self.active_camera().and_then(|camera| {
            chase_sample(&samples, &camera.component_id).map(|sample| sample.pose)
        }) {
            self.transform_camera = Some(pose);
        }
        if let Some(outputs) = &mut self.camera_outputs {
            if outputs
                .iter()
                .any(|output| chase_sample(&samples, &output.component_id).is_some())
            {
                for output in Arc::make_mut(outputs) {
                    if let Some(sample) = chase_sample(&samples, &output.component_id) {
                        output.pose = sample.pose;
                    }
                }
            }
        }
        self.chase_cameras = (!samples.is_empty()).then_some(samples);
    }

    /// The shake each camera draws with this tick, sorted by camera ID.
    pub fn set_camera_shakes(&mut self, shakes: Arc<[crate::camera_shake::CameraShakeSample]>) {
        self.camera_shakes = (!shakes.is_empty()).then_some(shakes);
    }

    pub fn camera_shakes(&self) -> Option<&Arc<[crate::camera_shake::CameraShakeSample]>> {
        self.camera_shakes.as_ref()
    }

    /// The boxes confined cameras are held inside this tick, sorted by
    /// camera ID.
    pub fn set_camera_confines(&mut self, boxes: Arc<[crate::camera_confine::ConfineBox]>) {
        self.camera_confines = (!boxes.is_empty()).then_some(boxes);
    }

    pub fn camera_confines(&self) -> Option<&Arc<[crate::camera_confine::ConfineBox]>> {
        self.camera_confines.as_ref()
    }

    /// A camera's pose as drawn: with its shake, if it has one.
    pub fn shaken_pose(&self, id: &str, pose: TransformCameraPose) -> TransformCameraPose {
        let shake = self.camera_shakes.as_deref().and_then(|shakes| {
            shakes
                .binary_search_by(|sample| sample.id.as_ref().cmp(id))
                .ok()
                .map(|index| &shakes[index].shake)
        });
        let Some(shake) = shake else {
            return pose;
        };
        let mut shaken = crate::camera_shake::apply(pose, shake);
        // A confined camera's shake stays inside its box too.
        if let Some(held) = self.camera_confines.as_deref().and_then(|boxes| {
            boxes
                .binary_search_by(|held| held.id.as_ref().cmp(id))
                .ok()
                .map(|index| &boxes[index])
        }) {
            let eye = glam::DVec3::from_array(shaken.eye.map(f64::from));
            shaken.eye = held.confine.clamp(eye, held.matrix).as_vec3().to_array();
        }
        shaken
    }

    /// The active camera's pose as drawn, with its shake. During a blend
    /// the host draws the blended pose instead, without shake.
    pub fn shaken_transform_camera(&self) -> Option<TransformCameraPose> {
        let pose = self.transform_camera()?;
        Some(match self.active_camera() {
            Some(camera) => self.shaken_pose(&camera.component_id, pose),
            None => pose,
        })
    }

    pub fn camera_blend(&self) -> Option<&CameraBlend> {
        self.camera_blend.as_deref()
    }

    pub fn set_camera_blend(&mut self, blend: Option<CameraBlend>) {
        self.camera_blend = blend.map(Arc::new);
    }

    /// Return a render-only pose while a transition is in progress.
    pub fn blended_camera(&self, now: Instant) -> Option<TransformCameraPose> {
        self.camera_blend()
            .filter(|blend| blend.in_progress(now))
            .map(|blend| blend.sample(now))
    }

    fn with_active_camera(mut self, camera: ActiveSelection) -> Self {
        self.active_camera = camera;
        self
    }

    /// Replace visible component light properties while retaining resolved geometry, matrices, and camera.
    pub fn with_lighting_overrides(
        &self,
        base_lighting: Option<&Lighting>,
        overrides: &RuntimeVisualOverrides,
    ) -> Result<Self, SceneError> {
        let hierarchy = self
            .hierarchy
            .as_ref()
            .filter(|_| self.component_backed)
            .ok_or_else(|| {
                SceneError::Invalid("lighting overrides require a component draw frame".into())
            })?;
        let mut lighting = None;
        if let Lighting::Authored {
            lights: current_lights,
            ..
        } = hierarchy.lighting.as_ref()
        {
            let base_lights = base_lighting.and_then(|base| match base {
                Lighting::Authored { lights, .. } => Some(lights),
                Lighting::Legacy => None,
            });
            for (id, existing) in current_lights {
                let ov = overrides.lights.get(id);
                if let Some(ov) = ov {
                    ov.validate(id)?;
                }
                let base_light = base_lights.and_then(|m| m.get(id));
                let target_intensity = ov
                    .and_then(|o| o.intensity)
                    .or_else(|| base_light.map(|l| l.intensity))
                    .unwrap_or(existing.intensity);
                let target_color = ov
                    .and_then(|o| o.color)
                    .or_else(|| base_light.map(|l| l.color))
                    .unwrap_or(existing.color);
                let base_kind = base_light.map_or(&existing.kind, |l| &l.kind);
                let target_kind = match ov {
                    Some(ov) => ov.shape(base_kind),
                    None => base_kind.clone(),
                };
                let target_layers = ov
                    .and_then(|o| o.affects_layers)
                    .or_else(|| base_light.map(|l| l.affects_layers))
                    .unwrap_or(existing.affects_layers);
                let target_shafts = ov
                    .and_then(|o| o.light_shafts)
                    .or_else(|| base_light.map(|l| l.light_shafts))
                    .unwrap_or(existing.light_shafts);
                if existing.intensity != target_intensity
                    || existing.color != target_color
                    || existing.kind != target_kind
                    || existing.affects_layers != target_layers
                    || existing.light_shafts != target_shafts
                {
                    let Lighting::Authored { lights, .. } =
                        lighting.get_or_insert_with(|| (*hierarchy.lighting).clone())
                    else {
                        unreachable!("resolved component lights are authored")
                    };
                    let target = lights.get_mut(id).expect("resolved light");
                    target.intensity = target_intensity;
                    target.color = target_color;
                    target.kind = target_kind;
                    target.affects_layers = target_layers;
                    target.light_shafts = target_shafts;
                }
            }
        }
        let mut next = self.clone();
        if let Some(lighting) = lighting {
            next.hierarchy = Some(Arc::new(HierarchyDraw {
                lighting: Arc::new(lighting),
                ..(**hierarchy).clone()
            }));
        }
        if let Some(lens) = self
            .active_camera()
            .and_then(|camera| overrides.camera_lenses.get(&camera.component_id))
        {
            if let Some(mut cam) = next.transform_camera {
                lens.apply(&mut cam)?;
                next.transform_camera = Some(cam);
            }
        }
        if let Some(&fov) = self
            .active_camera()
            .and_then(|camera| overrides.camera_fovs.get(&camera.component_id))
        {
            if !fov.is_finite() || !(10.0..=120.0).contains(&fov) {
                return Err(SceneError::Invalid(
                    "Camera FOV must be finite and between 10 and 120 degrees.".into(),
                ));
            }
            let Some(mut cam) = next.transform_camera else {
                return Err(SceneError::Invalid(
                    "set_fov requires a Transform Perspective Camera component".into(),
                ));
            };
            match &mut cam.projection {
                TransformProjection::Perspective {
                    vertical_fov_degrees,
                } => {
                    *vertical_fov_degrees = fov;
                }
                TransformProjection::Orthographic { .. } => {
                    return Err(SceneError::Invalid(
                        "set_fov requires a perspective Camera component".into(),
                    ));
                }
            }
            next.transform_camera = Some(cam);
        }
        if !overrides.camera_fovs.is_empty() {
            if let Some(outputs) = &mut next.camera_outputs {
                for (index, output) in self.camera_outputs().iter().enumerate() {
                    let Some(&fov) = overrides.camera_fovs.get(output.component_id.as_ref()) else {
                        continue;
                    };
                    let TransformProjection::Perspective {
                        vertical_fov_degrees,
                    } = output.pose.projection
                    else {
                        return Err(SceneError::Invalid(
                            "set_fov requires a perspective Camera component".into(),
                        ));
                    };
                    if !fov.is_finite() || !(10.0..=120.0).contains(&fov) {
                        return Err(SceneError::Invalid(
                            "Camera FOV must be finite and between 10 and 120 degrees.".into(),
                        ));
                    }
                    if fov != vertical_fov_degrees {
                        Arc::make_mut(outputs)[index].pose.projection =
                            TransformProjection::Perspective {
                                vertical_fov_degrees: fov,
                            };
                    }
                }
            }
        }
        if !overrides.camera_lenses.is_empty() {
            if let Some(outputs) = &mut next.camera_outputs {
                for index in 0..outputs.len() {
                    let Some(lens) = overrides
                        .camera_lenses
                        .get(outputs[index].component_id.as_ref())
                    else {
                        continue;
                    };
                    let mut pose = outputs[index].pose;
                    lens.apply(&mut pose)?;
                    if pose != outputs[index].pose {
                        Arc::make_mut(outputs)[index].pose = pose;
                    }
                }
            }
        }
        Ok(next.with_ui_overrides(&overrides.ui))
    }

    /// Replace visible component light intensities while retaining resolved geometry and camera.
    pub fn with_light_intensities(
        &self,
        intensities: &BTreeMap<String, f32>,
    ) -> Result<Self, SceneError> {
        let hierarchy = self
            .hierarchy
            .as_ref()
            .filter(|_| self.component_backed)
            .ok_or_else(|| {
                SceneError::Invalid("light overrides require a component draw frame".into())
            })?;
        let mut lighting = None;
        for (id, &intensity) in intensities {
            Light::validate_intensity(f64::from(intensity))?;
            if hierarchy
                .lighting
                .light(id)
                .is_some_and(|light| light.intensity != intensity)
            {
                let Lighting::Authored { lights, .. } =
                    lighting.get_or_insert_with(|| (*hierarchy.lighting).clone())
                else {
                    unreachable!("resolved component lights are authored")
                };
                lights.get_mut(id).expect("resolved light").intensity = intensity;
            }
        }
        let mut next = self.clone();
        if let Some(lighting) = lighting {
            next.hierarchy = Some(Arc::new(HierarchyDraw {
                lighting: Arc::new(lighting),
                ..(**hierarchy).clone()
            }));
        }
        Ok(next)
    }

    /// Unrestricted mutation invalidates prepared matrices before any write.
    pub fn scene_mut(&mut self) -> &mut Scene {
        self.hierarchy = None;
        self.transform_camera = None;
        self.active_camera = None;
        self.camera_blend = None;
        self.primary_viewport = None;
        self.camera_outputs = None;
        Arc::make_mut(&mut self.scene)
    }
}

#[derive(Clone, Debug)]
pub struct HierarchyDraw {
    reflection_probes: Vec<crate::ResolvedReflectionProbe>,
    light_probes: Vec<crate::ResolvedLightProbe>,
    light_probe_volumes: Vec<crate::ResolvedLightProbeVolume>,
    /// Enabled Post Process Volumes where this frame places them; each view
    /// resolves them for its own camera.
    post_volumes: Vec<crate::post_volume::VolumeFrame>,
    flares: Vec<crate::lens_flare::DrawFlare>,
    /// Waters a camera can be under.
    waters: Vec<crate::water_volume::DrawWater>,
    /// Wind Zones where this frame places them, in scene order.
    wind_zones: Vec<crate::wind_zone::ZoneAt>,
    lights_2d: Vec<crate::light_2d::DrawLight2d>,
    /// Cameras whose Post-processing is not Scene, sorted by ID.
    camera_looks: Option<Arc<[crate::camera_post::CameraLook]>>,
    /// Cameras that hide a layer, sorted by ID.
    camera_culling: Option<Arc<[crate::camera_culling::CameraCulling]>>,
    /// Orthographic cameras with Snap to Pixels, sorted by ID.
    pixel_snap: Option<Arc<[Arc<str>]>>,
    matrices: Arc<Vec<Mat4>>,
    lighting: Arc<Lighting>,
    player_view: Option<ResolvedPlayerView>,
    has_attached_lights: bool,
    skin_matrices: Arc<Vec<Mat4>>,
    skin_ranges: Arc<Vec<(u32, u32)>>,
    /// Sprites with a 2D rig; empty without one.
    rig_rows: Arc<Vec<crate::sprite_rig::RigRow>>,
    lod_rows: MeshLodRows,
    foliage_rows: FoliageRows,
    shadow_rows: crate::ShadowCastRows,
    /// Rows that play a blend shape; empty while all rest.
    shape_rows: crate::ShapeRows,
    /// Static Mesh Renderer rows and their baked light; empty without one.
    static_rows: crate::StaticRows,
}

/// Immutable LODs aligned with projected renderer rows. No vector is allocated
/// for a projection without LOD data.
#[derive(Clone, Debug, Default)]
pub struct MeshLodRows(Option<Arc<Vec<Option<MeshLods>>>>);

/// One renderer's levels of detail, and whether it fades between them.
#[derive(Clone, Debug)]
pub struct MeshLods {
    pub levels: Arc<[MeshLodLevel]>,
    pub cross_fade: bool,
}

impl MeshLods {
    /// Levels that change at once.
    pub fn new(levels: &[MeshLodLevel]) -> Self {
        Self {
            levels: Arc::from(levels),
            cross_fade: false,
        }
    }
}

impl MeshLodRows {
    pub fn set_row(rows: &mut Vec<Option<MeshLods>>, index: usize, lods: MeshLods) {
        rows.resize(index, None);
        rows.push(Some(lods));
    }

    pub fn new(rows: Vec<Option<MeshLods>>) -> Self {
        Self((!rows.is_empty()).then(|| Arc::new(rows)))
    }

    pub fn row(&self, index: usize) -> Option<&MeshLods> {
        self.0.as_deref()?.get(index).and_then(Option::as_ref)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

impl HierarchyDraw {
    /// Both the scene and its validated poses must describe the same commit.
    pub fn resolved(
        scene: &Scene,
        poses: &ResolvedPoses,
        player_view: Option<ResolvedPlayerView>,
    ) -> Self {
        let matrices = scene
            .objects
            .iter()
            .map(|object| draw_matrix(&poses.transforms[&object.id]))
            .collect();
        let mut lighting = scene.lighting.clone();
        if let Lighting::Authored { lights, .. } = &mut lighting {
            for (id, light) in lights {
                light.transform = poses.transforms[id].clone();
            }
        }
        Self {
            matrices: Arc::new(matrices),
            lighting: Arc::new(lighting),
            player_view,
            reflection_probes: Vec::new(),
            post_volumes: Vec::new(),
            flares: Vec::new(),
            waters: Vec::new(),
            wind_zones: Vec::new(),
            lights_2d: Vec::new(),
            camera_looks: None,
            camera_culling: None,
            pixel_snap: None,
            light_probes: Vec::new(),
            light_probe_volumes: Vec::new(),
            has_attached_lights: false,
            skin_matrices: Arc::new(Vec::new()),
            skin_ranges: Arc::new(Vec::new()),
            rig_rows: Arc::default(),
            lod_rows: MeshLodRows::default(),
            foliage_rows: FoliageRows::default(),
            shadow_rows: Default::default(),
            shape_rows: Default::default(),
            static_rows: Default::default(),
        }
    }

    pub fn reflection_probes(&self) -> &[crate::ResolvedReflectionProbe] {
        &self.reflection_probes
    }

    pub fn light_probes(&self) -> &[crate::ResolvedLightProbe] {
        &self.light_probes
    }

    pub fn light_probe_volumes(&self) -> &[crate::ResolvedLightProbeVolume] {
        &self.light_probe_volumes
    }

    /// The Lens Flares that show something, in Hierarchy order.
    pub fn flares(&self) -> &[crate::lens_flare::DrawFlare] {
        &self.flares
    }

    /// The enabled Wind Zones, where they are now.
    pub fn wind_zones(&self) -> &[crate::wind_zone::ZoneAt] {
        &self.wind_zones
    }

    /// Waters with Underwater on, in Hierarchy order.
    pub fn waters(&self) -> &[crate::water_volume::DrawWater] {
        &self.waters
    }

    /// The Light 2Ds that give light, in Hierarchy order.
    pub fn lights_2d(&self) -> &[crate::light_2d::DrawLight2d] {
        &self.lights_2d
    }

    pub fn post_volumes(&self) -> &[crate::post_volume::VolumeFrame] {
        &self.post_volumes
    }

    /// Cameras whose Post-processing is not Scene, sorted by ID for
    /// [`crate::camera_post::look_of`].
    pub fn camera_looks(&self) -> &[crate::camera_post::CameraLook] {
        self.camera_looks.as_deref().unwrap_or_default()
    }

    /// Cameras that hide a layer, sorted by ID for
    /// [`crate::camera_culling::hidden_of`].
    pub fn camera_culling(&self) -> &[crate::camera_culling::CameraCulling] {
        self.camera_culling.as_deref().unwrap_or_default()
    }

    /// Orthographic cameras with Snap to Pixels, sorted by ID for
    /// [`crate::camera_screen::snaps_to_pixels`].
    pub fn pixel_snap(&self) -> &[Arc<str>] {
        self.pixel_snap.as_deref().unwrap_or_default()
    }

    pub fn attached_lighting(&self) -> Option<&Lighting> {
        self.has_attached_lights.then_some(self.lighting.as_ref())
    }

    pub fn matrices(&self) -> &[Mat4] {
        &self.matrices
    }

    pub fn lighting(&self) -> &Lighting {
        &self.lighting
    }

    pub fn player_view(&self) -> Option<ResolvedPlayerView> {
        self.player_view
    }

    pub fn skin_matrices(&self) -> &[Mat4] {
        &self.skin_matrices
    }

    pub fn skin_ranges(&self) -> &[(u32, u32)] {
        &self.skin_ranges
    }

    pub fn skin_range(&self, draw_index: usize) -> (u32, u32) {
        self.skin_ranges.get(draw_index).copied().unwrap_or((0, 0))
    }

    pub fn lod_rows(&self) -> &MeshLodRows {
        &self.lod_rows
    }

    pub fn foliage_rows(&self) -> &[crate::foliage::FoliageRow] {
        self.foliage_rows.as_slice()
    }

    pub fn shadow_rows(&self) -> &crate::ShadowCastRows {
        &self.shadow_rows
    }

    /// The shape weights of rows that play one; empty while all rest.
    pub fn shape_rows(&self) -> &crate::ShapeRows {
        &self.shape_rows
    }

    pub fn static_rows(&self) -> &crate::StaticRows {
        &self.static_rows
    }

    /// Construct prepared draw rows, lighting and resolved player view directly for a component frame.
    pub fn from_component_frame(
        matrices: Vec<Mat4>,
        lighting: Arc<Lighting>,
        player_view: Option<ResolvedPlayerView>,
    ) -> Self {
        Self {
            matrices: Arc::new(matrices),
            lighting,
            player_view,
            reflection_probes: Vec::new(),
            post_volumes: Vec::new(),
            flares: Vec::new(),
            waters: Vec::new(),
            wind_zones: Vec::new(),
            lights_2d: Vec::new(),
            camera_looks: None,
            camera_culling: None,
            pixel_snap: None,
            light_probes: Vec::new(),
            light_probe_volumes: Vec::new(),
            has_attached_lights: true,
            skin_matrices: Arc::new(Vec::new()),
            skin_ranges: Arc::new(Vec::new()),
            rig_rows: Arc::default(),
            lod_rows: MeshLodRows::default(),
            foliage_rows: FoliageRows::default(),
            shadow_rows: Default::default(),
            shape_rows: Default::default(),
            static_rows: Default::default(),
        }
    }

    /// Construct prepared draw rows together with evaluated world-space skin matrices.
    pub fn from_component_frame_with_skins(
        matrices: Vec<Mat4>,
        skin_matrices: Vec<Mat4>,
        skin_ranges: Vec<(u32, u32)>,
        lighting: Arc<Lighting>,
        player_view: Option<ResolvedPlayerView>,
        lod_rows: MeshLodRows,
        foliage_rows: FoliageRows,
    ) -> Self {
        Self {
            matrices: Arc::new(matrices),
            lighting,
            player_view,
            reflection_probes: Vec::new(),
            post_volumes: Vec::new(),
            flares: Vec::new(),
            waters: Vec::new(),
            wind_zones: Vec::new(),
            lights_2d: Vec::new(),
            camera_looks: None,
            camera_culling: None,
            pixel_snap: None,
            light_probes: Vec::new(),
            light_probe_volumes: Vec::new(),
            has_attached_lights: true,
            skin_matrices: Arc::new(skin_matrices),
            skin_ranges: Arc::new(skin_ranges),
            rig_rows: Arc::default(),
            lod_rows,
            foliage_rows,
            shadow_rows: Default::default(),
            shape_rows: Default::default(),
            static_rows: Default::default(),
        }
    }

    /// Rows of sprites with a 2D rig, whose skins a script's flip mirrors.
    fn with_rig_rows(mut self, rows: Vec<crate::sprite_rig::RigRow>) -> Self {
        if !rows.is_empty() {
            self.rig_rows = Arc::new(rows);
        }
        self
    }

    /// Rows that do not cast, or cast without being drawn.
    pub fn with_shadow_rows(mut self, rows: crate::ShadowCastRows) -> Self {
        self.shadow_rows = rows;
        self
    }

    /// Rows that play a blend shape.
    pub fn with_shape_rows(mut self, rows: crate::ShapeRows) -> Self {
        self.shape_rows = rows;
        self
    }

    /// Static renderer rows, with where the scene's bake holds their light.
    pub fn with_static_rows(mut self, rows: crate::StaticRows) -> Self {
        self.static_rows = rows;
        self
    }

    /// Leaf commits update only the validated changed matrices and light poses.
    pub fn update_leaves<'a>(
        &mut self,
        leaves: impl IntoIterator<Item = (usize, Mat4)>,
        attached: impl IntoIterator<Item = (&'a str, Transform)>,
        player_view: Option<ResolvedPlayerView>,
    ) {
        let mut leaves = leaves.into_iter().peekable();
        if leaves.peek().is_some() {
            let matrices = Arc::make_mut(&mut self.matrices);
            for (index, matrix) in leaves {
                matrices[index] = matrix;
            }
        }
        let mut attached = attached.into_iter().peekable();
        if attached.peek().is_some() {
            let Lighting::Authored { lights, .. } = Arc::make_mut(&mut self.lighting) else {
                unreachable!("bound attached lighting");
            };
            for (id, transform) in attached {
                lights.get_mut(id).expect("bound attached light").transform =
                    light_pose(&transform);
            }
        }
        self.player_view = player_view;
    }
}

fn light_pose(world: &Transform) -> Transform {
    Transform {
        scale: [1.; 3],
        ..world.clone()
    }
}

pub fn draw_matrix(transform: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from(transform.scale),
        Quat::from_euler(
            EulerRot::ZYX,
            transform.rotation[2],
            transform.rotation[1],
            transform.rotation[0],
        ),
        Vec3::from(transform.translation),
    )
}

#[derive(Clone, Debug)]
enum RuntimeCamera {
    Transform {
        owner_index: usize,
        /// Boxed: a lens with its follow, look and path is large.
        lens: Box<TransformLens>,
        /// The object Look At aims at, when it has one in the scene.
        look_target: Option<usize>,
        /// The object a 2D follow keeps in view.
        follow_target: Option<usize>,
        /// Its Path part, in the plan's path cameras.
        path: Option<usize>,
    },
    Orbit {
        view: PlayerView,
        follow_index: Option<usize>,
    },
    Chase(usize),
}

#[derive(Clone, Debug)]
pub struct PlannedChaseCamera {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub target_id: Arc<str>,
    pub target_index: usize,
    pub enabled: bool,
    pub view: ThirdPersonFollowView,
}

/// What a confined camera keeps looking at when its box holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConfineAim {
    /// Nothing: it keeps its turn.
    Keep,
    /// Its Look At target, by index in the plan's Look At cameras.
    LookAt(usize),
    /// An orbit's anchor, this far ahead of the eye.
    Orbit(f64),
    /// The Third Person Follow pivot, the arm's length ahead of the eye.
    Arm,
}

/// A camera whose position is held inside an object's box in Play.
#[derive(Clone, Debug)]
pub struct PlannedConfine {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub enabled: bool,
    pub box_index: usize,
    pub confine: crate::camera_confine::CameraConfine,
    pub aim: ConfineAim,
}

/// A Transform camera with Look At and a target in the scene.
#[derive(Clone, Debug)]
pub struct PlannedLookAt {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub target_id: Arc<str>,
    pub target_index: usize,
    pub enabled: bool,
    pub look: crate::component_scene::CameraLookAt,
}

/// An orthographic Transform camera with a 2D follow and a target in the
/// scene.
#[derive(Clone, Debug)]
pub struct PlannedFollow2d {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub target_id: Arc<str>,
    pub target_index: usize,
    pub enabled: bool,
    pub follow: crate::camera_follow_2d::CameraFollow2d,
    /// Half the view, for bounds; none under Viewport Adaptive.
    pub half_view: Option<glam::DVec2>,
}

/// The pose a follow camera, or a Transform camera with Look At or a 2D
/// follow, drew with at the committed tick. A Look At or 2D follow sample
/// has distance 0 and no look.
#[derive(Clone, Debug, PartialEq)]
pub struct ChaseCameraSample {
    pub id: Arc<str>,
    pub target_id: Arc<str>,
    pub distance: f64,
    pub pose: TransformCameraPose,
    /// The player's look when the camera names look actions or a script aimed it.
    pub look: ChaseLook,
    /// Where a 2D follow's view and target were, for the next tick.
    pub follow: Option<crate::camera_follow_2d::FollowTrack>,
    /// Where a camera on a Path was along it, for the next tick.
    pub path: Option<crate::camera_path::PathTrack>,
}

/// Samples are sorted by camera ID before being attached to a frame.
pub fn chase_sample<'a>(
    samples: &'a [ChaseCameraSample],
    id: &str,
) -> Option<&'a ChaseCameraSample> {
    let index = samples
        .binary_search_by(|sample| sample.id.as_ref().cmp(id))
        .ok()?;
    Some(&samples[index])
}

#[derive(Clone, Debug)]
struct LightOwner {
    id: String,
    owner_index: usize,
    /// See [`LightKind::is_turned`].
    is_turned: bool,
    is_directional: bool,
    has_cookie: bool,
}

#[derive(Clone, Debug)]
struct SkinBinding {
    joint_indices: Vec<usize>,
    inverse_bind_matrices: Vec<DMat4>,
    /// Set on the skin of a sprite with a 2D rig.
    mirror: Option<crate::sprite_rig::SpriteMirror>,
}

#[derive(Clone, Debug)]
struct PlannedCameraOutput {
    owner: usize,
    authored_enabled: bool,
    component_id: Arc<str>,
    output: Arc<CameraOutput>,
}

/// Precomputed draw topology for a component scene; per-tick updates rebuild only matrices, lights, and camera pose.
#[derive(Clone, Debug)]
pub struct ComponentDrawPlan {
    base_scene: Arc<Scene>,
    draw_owners: Vec<usize>,
    /// A draw's own matrix under its owner's, such as a sprite's rectangle.
    draw_locals: Vec<Option<DMat4>>,
    draw_component_ids: Vec<String>,
    draw_skins: Vec<Option<usize>>,
    lod_rows: MeshLodRows,
    foliage_rows: FoliageRows,
    /// Renderer rows that do not cast or are not drawn; empty at defaults.
    shadow_rows: crate::ShadowCastRows,
    /// Renderer rows that play a blend shape; empty while all rest.
    shape_rows: crate::ShapeRows,
    /// Static renderer rows; empty in a scene without one.
    static_rows: crate::StaticRows,
    skin_bindings: Vec<SkinBinding>,
    /// Slots of sprites with a 2D rig, their materials and flips.
    rigged_sprites: Vec<(usize, Arc<str>, crate::sprite_rig::SpriteMirror)>,
    light_owners: Vec<LightOwner>,
    probe_owners: Vec<(usize, usize, bool)>,
    camera_looks: Option<Arc<[crate::camera_post::CameraLook]>>,
    camera_culling: Option<Arc<[crate::camera_culling::CameraCulling]>>,
    /// Whether a camera or a light leaves a layer out.
    needs_layers: bool,
    /// The project's, for the draws a Light 2D reaches.
    sorting_layers: crate::sorting_layers::SortingLayers,
    pixel_snap: Option<Arc<[Arc<str>]>>,
    cameras: BTreeMap<String, RuntimeCamera>,
    chase_cameras: Vec<PlannedChaseCamera>,
    look_at_cameras: Vec<PlannedLookAt>,
    follow_cameras: Vec<PlannedFollow2d>,
    /// Cameras held inside a box; empty in a scene without one.
    confined_cameras: Vec<PlannedConfine>,
    /// Paths and the cameras riding them; empty in a scene without one.
    paths: Vec<crate::camera_path::PlannedPath>,
    path_cameras: Vec<crate::camera_path::PlannedPathCamera>,
    active_camera: ActiveSelection,
    primary_viewport: Option<([f32; 4], i32)>,
    camera_outputs: Vec<PlannedCameraOutput>,
    /// Whether the scene has a Camera Area, so Play tests its target.
    camera_areas: bool,
    light_budget_exceeded: bool,
    ui: Option<Arc<crate::game_ui::UiDrawPlan>>,
    ui_fit: Option<Arc<crate::game_ui::fit::UiFitPlan>>,
    ui_mirror: Option<Arc<crate::game_ui::mirror::UiMirror>>,
    ui_follow: Option<Arc<crate::game_ui::follow::UiFollowPlan>>,
    ui_world: Option<Arc<crate::game_ui::world::UiWorldPlan>>,
    audio: Option<crate::component_audio::AudioPlan>,
    /// Authored Sorting Orders; none when every sprite's is 0.
    sprites: Option<Arc<crate::sprite::SpriteFrame>>,
    /// Tilemap and moving water meshes; none in a scene without one.
    meshes: crate::tilemap::GeneratedMeshes,
    /// Meshes made along paths, which follow the poses of a frame.
    path_meshes: Option<crate::path_mesh::PathMeshRows>,
}

impl ComponentScene {
    /// The authored Scene view uses the same producer order as the runtime.
    pub fn camera_texture_outputs(
        &self,
        hierarchy: &crate::component_scene::ObjectHierarchy,
        world: &[DMat4],
    ) -> Result<Option<Arc<[CameraOutputView]>>, SceneError> {
        if !self
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| {
                matches!(
                    component.kind,
                    Component::Camera {
                        output: Some(CameraOutput::Texture { .. }),
                        ..
                    }
                )
            })
        {
            return Ok(None);
        }
        let indices = self
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect::<HashMap<_, _>>();
        let outputs = ordered_outputs(self, &indices)?
            .into_iter()
            .filter(|entry| {
                entry.component.enabled
                    && hierarchy.effectively_enabled[entry.owner]
                    && matches!(entry.output, CameraOutput::Texture { .. })
            })
            .map(|entry| {
                let Component::Camera { view, .. } = &entry.component.kind else {
                    unreachable!("ordered camera output");
                };
                let pose = match view {
                    CameraView::Transform(lens) => {
                        self.transform_camera_pose(entry.owner, hierarchy, world, lens)?
                    }
                    CameraView::Orbit(view) => {
                        let position = view
                            .followed_target()
                            .and_then(|id| indices.get(id))
                            .map(|&index| world[index].w_axis.truncate().to_array());
                        orbit_pose(view.resolve_world_anchor(position)?)
                    }
                    CameraView::ThirdPersonFollow(view) => {
                        let index = chase_target_index(
                            &view.target,
                            indices.get(view.target.as_str()).copied(),
                        )?;
                        let arm = view.resolve_arm(
                            world[index],
                            self.world_rotation(index, &hierarchy.parents),
                        )?;
                        arm.pose(arm.distance, None)?
                    }
                };
                Ok(CameraOutputView {
                    component_id: entry.component.id.as_str().into(),
                    output: Arc::new(entry.output.clone()),
                    pose,
                })
            })
            .collect::<Result<Vec<_>, SceneError>>()?;
        Ok((!outputs.is_empty()).then(|| outputs.into()))
    }
}

fn chase_target_index(id: &str, index: Option<usize>) -> Result<usize, SceneError> {
    index.ok_or_else(|| SceneError::Invalid(format!("Third Person Follow target {id} is missing.")))
}

impl ComponentDrawPlan {
    /// Whether `scene`, which this plan is of, has a Lens Flare. A frame's
    /// flares then need resolving again when a light changes.
    pub fn has_flares(&self, scene: &ComponentScene) -> bool {
        self.probe_owners.iter().any(|&(owner, slot, _)| {
            matches!(
                scene.objects[owner].components[slot].kind,
                Component::LensFlare(_)
            )
        })
    }

    /// The drawn rows of sprites with a 2D rig; `kept` lists the slots drawn
    /// when some are not.
    fn rig_rows(&self, world: &[DMat4], kept: Option<&[usize]>) -> Vec<crate::sprite_rig::RigRow> {
        let row_of = |slot: usize| match kept {
            Some(kept) => kept.binary_search(&slot).ok(),
            None => Some(slot),
        };
        (self.rigged_sprites.iter())
            .filter_map(|(slot, material, mirror)| {
                Some(crate::sprite_rig::RigRow {
                    row: row_of(*slot)?,
                    material: material.clone(),
                    world: world[mirror.owner],
                    authored: mirror.flips,
                    shown: mirror.flips,
                })
            })
            .collect()
    }

    fn attach_probes(
        &self,
        mut draw: HierarchyDraw,
        scene: &ComponentScene,
        world: &[DMat4],
        enabled: Option<&[bool]>,
        overrides: Option<&RuntimeVisualOverrides>,
    ) -> HierarchyDraw {
        draw.camera_looks.clone_from(&self.camera_looks);
        draw.camera_culling.clone_from(&self.camera_culling);
        draw.pixel_snap.clone_from(&self.pixel_snap);
        for &(owner, slot, initially_enabled) in &self.probe_owners {
            let part = &scene.objects[owner].components[slot];
            if !enabled.map_or(initially_enabled, |flags| flags[owner]) {
                continue;
            }
            match &part.kind {
                Component::ReflectionProbe(probe) => draw
                    .reflection_probes
                    .extend(probe.resolve(&part.id, world[owner])),
                Component::LightProbe(probe) => draw
                    .light_probes
                    .extend(probe.resolve(&part.id, world[owner])),
                Component::LightProbeVolume(volume) => draw
                    .light_probe_volumes
                    .extend(volume.resolve(&part.id, world[owner])),
                Component::PostProcessVolume(volume) => {
                    draw.post_volumes.push(crate::post_volume::VolumeFrame {
                        volume: volume.clone(),
                        world: world[owner],
                    })
                }
                Component::Water(water) => {
                    draw.waters.extend(crate::water_volume::DrawWater::resolve(
                        &scene.objects[owner].id,
                        water,
                        world[owner],
                    ));
                }
                Component::WindZone(zone) => draw.wind_zones.push(crate::wind_zone::ZoneAt {
                    zone: zone.clone(),
                    world: world[owner],
                }),
                Component::LensFlare(_) => {
                    let flare = crate::lens_flare::DrawFlare::resolve(
                        &scene.objects[owner],
                        slot,
                        world[owner],
                        &draw.lighting,
                        overrides.and_then(|set| set.flares.get(&part.id)),
                    );
                    draw.flares.extend(flare);
                }
                Component::Light2d(_) => {
                    let light = crate::light_2d::DrawLight2d::resolve(
                        &scene.objects[owner],
                        slot,
                        world[owner],
                        &self.sorting_layers,
                        overrides.and_then(|set| set.lights_2d.get(&part.id)),
                    );
                    draw.lights_2d.extend(light);
                }
                _ => {}
            }
        }
        draw
    }

    /// Give Path Meshes with Follow Ground the project's meshes to find
    /// terrains in. Without them such a mesh keeps to its path.
    pub fn with_ground(
        mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        meshes: &crate::path_mesh::MeshMap,
    ) -> Self {
        if self.follows_ground() {
            self.path_meshes = crate::path_mesh::PathMeshRows::plan(
                scene,
                &hierarchy.parents,
                &hierarchy.effectively_enabled,
                meshes,
            );
        }
        self
    }

    /// Whether a Path Mesh of this scene has Follow Ground on.
    pub fn follows_ground(&self) -> bool {
        self.path_meshes
            .as_ref()
            .is_some_and(crate::path_mesh::PathMeshRows::follow_ground)
    }

    /// The frame's generated meshes: the fixed ones, and those made along
    /// paths from these poses.
    fn generated(&self, world: &[DMat4]) -> crate::tilemap::GeneratedMeshes {
        match &self.path_meshes {
            Some(rows) => rows.with(&self.meshes, world),
            None => self.meshes.clone(),
        }
    }

    pub fn new(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        indices: &HashMap<String, usize>,
        revision: u64,
        layers: &crate::sorting_layers::SortingLayers,
    ) -> Result<Self, SceneError> {
        let mut base = Scene::empty(scene.id.clone());
        base.revision = revision;
        base.materials.clone_from(&scene.materials);
        base.display = scene.display;
        base.background = scene.background;
        base.sky = scene.sky;
        base.sky_image.clone_from(&scene.sky_image);
        base.fog = scene.fog;
        base.shadow_distance = scene.shadow_distance;
        base.wind = scene.wind;
        base.post_process.clone_from(&scene.post_process);
        base.screen_color = scene.screen_color.clone();
        let mut cameras = BTreeMap::new();
        let mut chase_cameras = Vec::new();
        let mut look_at_cameras = Vec::new();
        let mut follow_cameras = Vec::new();
        let mut confined_cameras = Vec::new();
        let (paths, path_cameras) = crate::camera_path::plan(scene, hierarchy, indices);
        let mut has_camera_outputs = false;
        let mut draw_owners = Vec::new();
        let mut draw_locals = Vec::new();
        let mut draw_component_ids = Vec::new();
        let mut draw_skins = Vec::new();
        let mut lod_rows = Vec::new();
        let mut shadow_rows = Vec::new();
        let mut shape_rows = Vec::new();
        let mut static_rows = crate::StaticRowsBuilder::new(scene.baked_lighting.as_ref());
        let mut skin_bindings = Vec::new();
        let mut light_owners = Vec::new();
        let mut probe_owners = Vec::new();
        let mut lights = BTreeMap::new();
        let mut point_lights = 0;
        let mut directional_lights = 0;
        let mut light_budget_exceeded = false;
        let mut authored_lighting = scene.ambient.is_some();
        let mut ordered_sprites = Vec::new();
        let mut tilemaps = Vec::new();
        let mut material_orders = Vec::new();
        let mut generated = BTreeMap::new();
        let mut foliage_groups = Vec::new();
        for (index, object) in scene.objects.iter().enumerate() {
            for (slot, component) in object.components.iter().enumerate() {
                // A script or a Timeline may switch one that starts off.
                if matches!(
                    component.kind,
                    Component::LensFlare(_) | Component::Light2d(_)
                ) || component.enabled
                    && matches!(
                        component.kind,
                        Component::ReflectionProbe(_)
                            | Component::LightProbe(_)
                            | Component::LightProbeVolume(_)
                            | Component::PostProcessVolume(_)
                            | Component::WindZone(_)
                            | Component::Water(crate::water::Water {
                                underwater: true,
                                ..
                            })
                    )
                {
                    probe_owners.push((index, slot, hierarchy.effectively_enabled[index]));
                }
                if let Component::Camera { view, output, .. } = &component.kind {
                    has_camera_outputs |= output.is_some();
                    let camera = match view {
                        CameraView::Transform(lens) => {
                            let look_target = lens
                                .look_at()
                                .and_then(|look| indices.get(look.target.as_str()).copied());
                            if let (Some(look), Some(target)) = (lens.look_at(), look_target) {
                                look_at_cameras.push(PlannedLookAt {
                                    id: Arc::from(component.id.as_str()),
                                    owner_index: index,
                                    target_id: Arc::from(look.target.as_str()),
                                    target_index: target,
                                    enabled: component.enabled,
                                    look: look.clone(),
                                });
                            }
                            let follow_target = lens
                                .follow()
                                .and_then(|follow| indices.get(follow.target.as_str()).copied());
                            if let (TransformLens::Orthographic(ortho), Some(target)) =
                                (lens, follow_target)
                            {
                                if let Some(follow) = &ortho.follow {
                                    follow_cameras.push(PlannedFollow2d {
                                        id: Arc::from(component.id.as_str()),
                                        owner_index: index,
                                        target_id: Arc::from(follow.target.as_str()),
                                        target_index: target,
                                        enabled: component.enabled,
                                        follow: follow.clone(),
                                        half_view: crate::camera_follow_2d::half_view(ortho),
                                    });
                                }
                            }
                            RuntimeCamera::Transform {
                                owner_index: index,
                                lens: Box::new(lens.clone()),
                                look_target,
                                follow_target,
                                path: path_cameras
                                    .iter()
                                    .position(|camera| *camera.id == *component.id),
                            }
                        }
                        CameraView::Orbit(view) => RuntimeCamera::Orbit {
                            view: view.clone(),
                            follow_index: view
                                .followed_target()
                                .and_then(|id| indices.get(id).copied()),
                        },
                        CameraView::ThirdPersonFollow(view) => {
                            let target_index = chase_target_index(
                                &view.target,
                                indices.get(&view.target).copied(),
                            )?;
                            let slot = chase_cameras.len();
                            chase_cameras.push(PlannedChaseCamera {
                                id: Arc::from(component.id.as_str()),
                                owner_index: index,
                                target_id: Arc::from(view.target.as_str()),
                                target_index,
                                enabled: component.enabled,
                                view: view.clone(),
                            });
                            RuntimeCamera::Chase(slot)
                        }
                    };
                    if let Some(confine) = view.confine() {
                        if let Some(&box_index) = indices.get(confine.object.as_str()) {
                            let id = component.id.as_str();
                            let aim = match view {
                                CameraView::Transform(_) => look_at_cameras
                                    .iter()
                                    .position(|look| *look.id == *id)
                                    .map_or(ConfineAim::Keep, ConfineAim::LookAt),
                                CameraView::Orbit(view) => {
                                    ConfineAim::Orbit(f64::from(view.distance))
                                }
                                CameraView::ThirdPersonFollow(_) => ConfineAim::Arm,
                            };
                            confined_cameras.push(PlannedConfine {
                                id: Arc::from(id),
                                owner_index: index,
                                enabled: component.enabled,
                                box_index,
                                confine: confine.clone(),
                                aim,
                            });
                        }
                    }
                    cameras.insert(component.id.clone(), camera);
                }
            }
            authored_lighting |= object
                .components
                .iter()
                .any(|component| matches!(component.kind, Component::Light { .. }));
            if !hierarchy.effectively_enabled[index] {
                continue;
            }
            let object_skin = if let Some((skin_id, joints, inverse_bind_matrices)) = object
                .components
                .iter()
                .filter(|item| item.enabled)
                .find_map(|item| match &item.kind {
                    Component::Skin {
                        joints,
                        inverse_bind_matrices,
                    } => Some((&item.id, joints, inverse_bind_matrices)),
                    _ => None,
                }) {
                let joint_indices = joints
                    .iter()
                    .map(|id| {
                        indices.get(id.as_str()).copied().ok_or_else(|| {
                            SceneError::Invalid(format!(
                                "Skin {skin_id} references missing joint {id}"
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let binding_index = skin_bindings.len();
                skin_bindings.push(SkinBinding {
                    joint_indices,
                    inverse_bind_matrices: inverse_bind_matrices
                        .iter()
                        .map(|m| DMat4::from_cols_array(&m.map(f64::from)))
                        .collect(),
                    mirror: None,
                });
                Some(binding_index)
            } else {
                None
            };
            let path_mesh = crate::path_mesh::drawn_by(&object.components);
            for component in object.components.iter().filter(|item| item.enabled) {
                match &component.kind {
                    Component::MeshRenderer {
                        geometry,
                        tint,
                        material,
                        lod_levels,
                        cross_fade,
                        shapes,
                        cast_shadows,
                        is_static,
                    } => {
                        let made = path_mesh
                            .as_ref()
                            .filter(|(renderer, _)| *renderer == component.id)
                            .map(|(_, mesh)| mesh);
                        // A static renderer draws with the scene's baked light.
                        if *is_static && made.is_none() {
                            static_rows.set(base.objects.len(), &component.id);
                        }
                        let mut draw = Object::cube(object.id.clone(), Some(object.name.clone()));
                        draw.transform = object.transform.clone();
                        draw.color = *tint;
                        crate::ShadowCastRows::set_row(
                            &mut shadow_rows,
                            base.objects.len(),
                            *cast_shadows,
                        );
                        crate::ShapeRows::set_row(&mut shape_rows, base.objects.len(), shapes);
                        draw.material.clone_from(material);
                        match geometry {
                            Geometry::Cube => {}
                            Geometry::Primitive { shape } => draw.primitive = Some(*shape),
                            Geometry::Imported { asset } => draw.mesh = Some(asset.clone()),
                        }
                        // A Path Mesh is drawn in place of the Geometry.
                        if let Some(made) = made {
                            draw.primitive = None;
                            draw.mesh = Some(made.clone());
                        }
                        if !lod_levels.is_empty() && made.is_none() {
                            MeshLodRows::set_row(
                                &mut lod_rows,
                                base.objects.len(),
                                MeshLods {
                                    cross_fade: *cross_fade,
                                    ..MeshLods::new(lod_levels)
                                },
                            );
                        }
                        base.objects.push(draw);
                        draw_owners.push(index);
                        draw_locals.push(None);
                        draw_component_ids.push(component.id.clone());
                        draw_skins.push(object_skin);
                    }
                    Component::Foliage(foliage) => {
                        if !foliage.placements.is_empty() {
                            foliage_groups.push((index, object, &component.id, foliage));
                        }
                    }
                    // A sprite is the built-in Plane stood up in XY with its
                    // own unlit, blended material.
                    Component::SpriteRenderer(sprite) => {
                        let mut draw =
                            Object::procedural(object.id.clone(), Some(object.name.clone()), None);
                        draw.transform = object.transform.clone();
                        draw.color = [1.0; 4];
                        draw.primitive = Some(crate::Primitive::Plane);
                        let material = crate::sprite::SpriteRenderer::material_id(&component.id);
                        base.materials.insert(material.clone(), sprite.material());
                        draw.material = Some(material);
                        // Its rig's mesh, or the Plane while that is missing.
                        draw.mesh.clone_from(&sprite.rig);
                        base.objects.push(draw);
                        draw_owners.push(index);
                        draw_locals.push(Some(sprite.plane_matrix()));
                        draw_component_ids.push(component.id.clone());
                        draw_skins.push(sprite_skin(
                            sprite,
                            index,
                            object_skin,
                            &mut skin_bindings,
                        ));
                        ordered_sprites.push((component.id.as_str(), sprite));
                    }
                    Component::Tilemap(tilemap) => {
                        for tile in tilemap.draws(object, &component.id, layers) {
                            let id = tile
                                .object
                                .mesh
                                .clone()
                                .expect("a tilemap draw names its mesh");
                            base.materials.insert(id.clone(), tilemap.material());
                            base.objects.push(tile.object);
                            generated.insert(id.clone(), tile.mesh);
                            draw_owners.push(index);
                            draw_locals.push(None);
                            draw_component_ids.push(component.id.clone());
                            draw_skins.push(None);
                            tilemaps.push((id, tile.sort_key));
                        }
                    }
                    // Water is a grid over the built-in Plane's square at its
                    // size, whose vertices its material lifts with the waves,
                    // or the Plane itself at Wave Height 0.
                    Component::ReflectionProbe(_)
                    | Component::LightProbe(_)
                    | Component::LightProbeVolume(_) => {}
                    Component::Water(water) => {
                        let mut draw =
                            Object::procedural(object.id.clone(), Some(object.name.clone()), None);
                        draw.transform = object.transform.clone();
                        draw.color = [1.0; 4];
                        let material = crate::water::Water::material_id(&component.id);
                        match water.surface_mesh() {
                            Some(mesh) => {
                                draw.mesh = Some(material.clone());
                                generated.insert(material.clone(), mesh);
                            }
                            None => draw.primitive = Some(crate::Primitive::Plane),
                        }
                        base.materials.insert(material.clone(), water.material());
                        draw.material = Some(material);
                        base.objects.push(draw);
                        draw_owners.push(index);
                        draw_locals.push(Some(water.plane_matrix()));
                        draw_component_ids.push(component.id.clone());
                        draw_skins.push(None);
                    }
                    // A decal is the built-in Cube at its box with its own
                    // blended material, which finds the surface behind it.
                    Component::Decal(decal) => {
                        let mut draw =
                            Object::procedural(object.id.clone(), Some(object.name.clone()), None);
                        draw.transform = object.transform.clone();
                        draw.color = [1.0; 4];
                        let material = crate::decal::Decal::material_id(&component.id);
                        base.materials.insert(material.clone(), decal.material());
                        draw.material = Some(material.clone());
                        base.objects.push(draw);
                        draw_owners.push(index);
                        draw_locals.push(Some(decal.box_matrix()));
                        draw_component_ids.push(component.id.clone());
                        draw_skins.push(None);
                        let key = decal.sort_key(layers);
                        if key != 0 {
                            material_orders.push((material, key));
                        }
                    }
                    Component::Light {
                        color,
                        intensity,
                        kind,
                        affects_layers,
                        cookie,
                        light_shafts,
                    } => {
                        let (count, limit) = match kind {
                            LightKind::Point { .. }
                            | LightKind::Spot { .. }
                            | LightKind::Area { .. } => {
                                (&mut point_lights, MAX_CLUSTERED_LOCAL_LIGHTS)
                            }
                            LightKind::Directional { .. } => {
                                (&mut directional_lights, MAX_DIRECTIONAL_LIGHTS)
                            }
                        };
                        if *count == limit {
                            light_budget_exceeded = true;
                            continue;
                        }
                        *count += 1;
                        light_owners.push(LightOwner {
                            id: component.id.clone(),
                            owner_index: index,
                            is_turned: kind.is_turned(),
                            is_directional: kind.is_directional(),
                            has_cookie: cookie.is_some(),
                        });
                        lights.insert(
                            component.id.clone(),
                            Light {
                                name: Some(object.name.clone()),
                                transform: light_pose(&object.transform),
                                enabled: true,
                                color: *color,
                                intensity: *intensity,
                                kind: kind.clone(),
                                affects_layers: *affects_layers,
                                cookie: cookie.clone(),
                                light_shafts: *light_shafts,
                            },
                        );
                    }
                    Component::Camera { .. }
                    | Component::Collider { .. }
                    | Component::RigidBody { .. }
                    | Component::Joint { .. }
                    | Component::CharacterController { .. }
                    | Component::Animator { .. }
                    | Component::Skin { .. }
                    | Component::AudioSource(_)
                    | Component::AudioListener
                    | Component::KeepAcrossScenes
                    | Component::ParticleSystem(_)
                    | Component::LineRenderer(_)
                    | Component::TrailRenderer(_)
                    | Component::UiCanvas(_)
                    | Component::UiRect(_)
                    | Component::UiText(_)
                    | Component::UiButton(_)
                    | Component::UiSlider(_)
                    | Component::UiToggle(_)
                    | Component::UiDropdown(_)
                    | Component::UiInputField(_)
                    | Component::UiOnScreenControl(_)
                    | Component::NavAgent(_)
                    | Component::NavLink(_)
                    | Component::NavArea(_)
                    | Component::NavObstacle(_)
                    | Component::TwoBoneIk(_)
                    | Component::LookAt(_)
                    | Component::Vehicle(_)
                    | Component::AiController(_)
                    | Component::BehaviorTree(_)
                    | Component::NetSync(_)
                    | Component::Timeline(_)
                    | Component::AnimationPlayer(_)
                    | Component::UiLayout(_)
                    | Component::UiImage(_)
                    | Component::AudioReverbZone(_)
                    | Component::PostProcessVolume(_)
                    | Component::LensFlare(_)
                    | Component::Light2d(_)
                    | Component::CameraArea(_)
                    | Component::ForceVolume(_)
                    | Component::WindZone(_)
                    | Component::Breakable(_)
                    | Component::Path(_)
                    | Component::PathMesh(_)
                    | Component::TargetGroup(_)
                    | Component::WorldPart(_)
                    | Component::Script { .. } => {}
                }
            }
        }
        let mut foliage_rows = Vec::with_capacity(foliage_groups.len());
        for (index, object, component_id, foliage) in foliage_groups {
            base.objects.push(foliage.draw_object(object));
            draw_owners.push(index);
            draw_locals.push(None);
            draw_component_ids.push(component_id.clone());
            draw_skins.push(None);
            foliage_rows.push(foliage.draw_row());
        }
        if authored_lighting {
            base.lighting = Lighting::Authored {
                ambient: scene.ambient.clone().unwrap_or_default(),
                lights,
            };
        }
        let active_camera = (!cameras.is_empty())
            .then(|| scene.camera_selection(hierarchy))
            .flatten()
            .map(|camera| {
                if let CameraView::Orbit(view) = camera.view {
                    base.player_view = Some(view.clone());
                }
                Arc::new(ActiveCamera::from_selection(scene, camera))
            });
        let mut primary_viewport = None;
        let mut camera_outputs = Vec::new();
        let outputs = if has_camera_outputs
            || scene
                .materials
                .values()
                .any(|material| material.base_color_render_texture.is_some())
        {
            ordered_outputs(scene, indices)?
        } else {
            Vec::new()
        };
        for entry in outputs {
            if let CameraOutput::Viewport {
                rect,
                primary: true,
                order,
            } = entry.output
            {
                if active_camera
                    .as_ref()
                    .is_some_and(|camera| camera.component_id == entry.component.id)
                {
                    primary_viewport = Some((*rect, *order));
                }
            } else if entry.component.enabled {
                camera_outputs.push(PlannedCameraOutput {
                    owner: entry.owner,
                    authored_enabled: hierarchy.effectively_enabled[entry.owner],
                    component_id: Arc::from(entry.component.id.as_str()),
                    output: Arc::new(entry.output.clone()),
                });
            }
        }
        base.lighting.validate_clustered()?;
        let (ui, ui_world) = crate::game_ui::UiDrawPlan::plans(scene, hierarchy);
        let rigged_sprites = (draw_skins.iter().enumerate())
            .filter_map(|(slot, skin): (usize, &Option<usize>)| {
                let mirror = skin_bindings[(*skin)?].mirror?;
                let material = base.objects[slot].material.as_deref()?;
                Some((slot, Arc::from(material), mirror))
            })
            .collect();
        Ok(Self {
            base_scene: Arc::new(base),
            draw_owners,
            draw_locals,
            draw_component_ids,
            draw_skins,
            lod_rows: MeshLodRows::new(lod_rows),
            foliage_rows: FoliageRows::new(foliage_rows),
            shadow_rows: crate::ShadowCastRows::new(shadow_rows),
            shape_rows: crate::ShapeRows::new(shape_rows),
            static_rows: static_rows.finish(),
            skin_bindings,
            rigged_sprites,
            light_owners,
            probe_owners,
            camera_looks: crate::camera_post::camera_looks(scene),
            camera_culling: crate::camera_culling::camera_culling(scene),
            needs_layers: crate::camera_culling::needs_layers(scene),
            sorting_layers: layers.clone(),
            pixel_snap: crate::camera_screen::pixel_snap_cameras(scene),
            cameras,
            chase_cameras,
            look_at_cameras,
            follow_cameras,
            confined_cameras,
            paths,
            path_cameras,
            active_camera,
            primary_viewport,
            camera_outputs,
            camera_areas: scene
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .any(|component| matches!(component.kind, Component::CameraArea(_))),
            light_budget_exceeded,
            ui_mirror: ui.as_ref().and_then(crate::game_ui::mirror::UiMirror::new),
            ui_fit: ui
                .as_ref()
                .and_then(|plan| crate::game_ui::fit::UiFitPlan::new(scene, plan)),
            ui_follow: ui.as_ref().and_then(|plan| {
                crate::game_ui::follow::UiFollowPlan::new(scene, hierarchy, plan).map(Arc::new)
            }),
            ui,
            ui_world,
            audio: crate::component_audio::AudioPlan::new(scene, hierarchy),
            sprites: crate::sprite::SpriteFrame::with_material_orders(
                crate::sprite::SpriteFrame::with_tilemap_orders(
                    crate::sprite::SpriteFrame::sorting_orders(ordered_sprites, layers),
                    &tilemaps,
                ),
                material_orders,
            ),
            meshes: crate::tilemap::GeneratedMeshes::new(generated),
            path_meshes: crate::path_mesh::PathMeshRows::plan(
                scene,
                &hierarchy.parents,
                &hierarchy.effectively_enabled,
                &BTreeMap::new(),
            ),
        })
    }

    pub fn light_budget_exceeded(&self) -> bool {
        self.light_budget_exceeded
    }

    /// Authored Sorting Orders, which runtime sprite frames start from.
    pub fn sprites(&self) -> Option<&Arc<crate::sprite::SpriteFrame>> {
        self.sprites.as_ref()
    }

    /// Whether a camera hides a layer or a light leaves one out, so frames
    /// need objects' layers.
    pub fn needs_layers(&self) -> bool {
        self.needs_layers
    }

    /// Whether the scene has a Camera Area, enabled or not.
    pub fn has_camera_areas(&self) -> bool {
        self.camera_areas
    }

    /// The object index of an enabled Audio Source, by its component ID.
    pub fn audio_source_owner(&self, id: &str) -> Option<usize> {
        self.audio.as_ref()?.source_owner(id)
    }

    /// The object index of each enabled Audio Listener, in Hierarchy order.
    pub fn audio_listener_owners(&self) -> &[usize] {
        self.audio
            .as_ref()
            .map_or(&[], |plan| plan.listener_owners())
    }

    /// The camera a Camera Area shows over every priority, if one does.
    pub fn raised_camera(&self) -> Option<&str> {
        self.active_camera
            .as_deref()
            .filter(|camera| camera.reason == CameraSelectionReason::CameraArea)
            .map(|camera| camera.component_id.as_str())
    }

    /// This plan with `camera` shown over every Camera priority, as a Camera
    /// Area does while its target is inside. `None`, or a camera that cannot
    /// be the gameplay camera, restores the choice by priority, which keeps
    /// following the scene's priorities and `set_active_camera` beneath.
    /// Only the active camera, its split region and the orbit view change.
    pub fn with_raised_camera(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        camera: Option<&str>,
    ) -> Self {
        let mut plan = self.clone();
        let selection = (!plan.cameras.is_empty())
            .then(|| scene.camera_selection_raised(hierarchy, camera))
            .flatten();
        let player_view = selection.and_then(|camera| match camera.view {
            CameraView::Orbit(view) => Some(view.clone()),
            _ => None,
        });
        Arc::make_mut(&mut plan.base_scene).player_view = player_view;
        plan.primary_viewport = selection.and_then(|camera| match &camera.component.kind {
            Component::Camera {
                output:
                    Some(CameraOutput::Viewport {
                        rect,
                        primary: true,
                        order,
                    }),
                ..
            } => Some((*rect, *order)),
            _ => None,
        });
        plan.active_camera =
            selection.map(|camera| Arc::new(ActiveCamera::from_selection(scene, camera)));
        plan
    }

    /// Puts this plan's active camera into `frame`, built from an earlier
    /// plan of the same scene and transforms, without rebuilding the rest.
    pub fn refresh_frame_camera(
        &self,
        frame: &mut SceneDrawFrame,
        world: &[DMat4],
        rotations: &[DQuat],
        overrides: &RuntimeVisualOverrides,
    ) -> Result<(), SceneError> {
        let (player_view, transform_camera) = match &self.active_camera {
            Some(camera) => {
                self.resolve_camera(&camera.component_id, world, rotations, Some(overrides))?
            }
            None => (None, None),
        };
        frame.active_camera = self.active_camera.clone();
        frame.primary_viewport = self.primary_viewport;
        frame.transform_camera = transform_camera;
        if let Some(hierarchy) = &mut frame.hierarchy {
            Arc::make_mut(hierarchy).player_view = player_view;
        }
        if frame.scene.player_view != self.base_scene.player_view {
            Arc::make_mut(&mut frame.scene).player_view = self.base_scene.player_view.clone();
        }
        Ok(())
    }

    pub fn has_transform_camera(&self) -> bool {
        self.active_camera.as_ref().is_some_and(|camera| {
            matches!(
                self.cameras.get(&camera.component_id),
                Some(RuntimeCamera::Transform { .. } | RuntimeCamera::Chase(_))
            )
        })
    }

    pub fn chase_cameras(&self) -> &[PlannedChaseCamera] {
        &self.chase_cameras
    }

    pub fn look_at_cameras(&self) -> &[PlannedLookAt] {
        &self.look_at_cameras
    }

    pub fn follow_cameras(&self) -> &[PlannedFollow2d] {
        &self.follow_cameras
    }

    pub fn confined_cameras(&self) -> &[PlannedConfine] {
        &self.confined_cameras
    }

    pub fn path_cameras(&self) -> &[crate::camera_path::PlannedPathCamera] {
        &self.path_cameras
    }

    pub fn paths(&self) -> &[crate::camera_path::PlannedPath] {
        &self.paths
    }

    /// The owner and lens of a Transform camera, for a Look At camera whose
    /// target was destroyed and which keeps its last direction.
    /// Whether the plan has a camera with this component ID.
    pub fn camera_exists(&self, id: &str) -> bool {
        self.cameras.contains_key(id)
    }

    pub fn transform_camera(&self, id: &str) -> Option<(usize, &TransformLens)> {
        match self.cameras.get(id)? {
            RuntimeCamera::Transform {
                owner_index, lens, ..
            } => Some((*owner_index, &**lens)),
            RuntimeCamera::Orbit { .. } | RuntimeCamera::Chase(_) => None,
        }
    }

    fn resolve_camera(
        &self,
        id: &str,
        world: &[DMat4],
        rotations: &[DQuat],
        overrides: Option<&RuntimeVisualOverrides>,
    ) -> Result<(Option<ResolvedPlayerView>, Option<TransformCameraPose>), SceneError> {
        let fov = overrides.and_then(|overrides| overrides.camera_fovs.get(id).copied());
        match self.cameras.get(id) {
            None => Ok((None, None)),
            Some(RuntimeCamera::Transform {
                owner_index,
                lens,
                look_target,
                follow_target,
                path,
            }) => {
                let lens: &TransformLens = lens;
                let rotation = lens
                    .look_at()
                    .zip(*look_target)
                    .and_then(|(look, target)| {
                        crate::camera_look_at::aim(
                            world[*owner_index].w_axis.truncate(),
                            look.aim_point(world[target].w_axis.truncate(), rotations[target]),
                            rotations[*owner_index],
                        )
                    })
                    .unwrap_or(rotations[*owner_index]);
                // Outside Play a 2D follow is centred on its target at once.
                let placed = match (lens, lens.follow().zip(*follow_target)) {
                    (TransformLens::Orthographic(ortho), Some((follow, target))) => {
                        crate::camera_follow_2d::stopped_placement(
                            ortho,
                            follow,
                            world[*owner_index],
                            rotation,
                            world[target].w_axis.truncate(),
                        )
                    }
                    _ => world[*owner_index],
                };
                // Outside Play a camera on a Path is at its goal at once.
                let fixed = overrides.and_then(|o| o.camera_lenses.get(id)?.path_position);
                let (placed, rotation) = path
                    .and_then(|index| {
                        let camera = &self.path_cameras[index];
                        let table = self.paths[camera.path?].table(world)?;
                        let track = camera.settings.stopped(
                            &table,
                            camera.target.as_ref().map(|t| world[t.1].w_axis.truncate()),
                            fixed.unwrap_or(camera.settings.position),
                        );
                        let (eye, along) =
                            crate::camera_path::pose_at(&table, track.distance, rotation);
                        let mut placed = placed;
                        placed.w_axis = eye.extend(1.0);
                        let aimed = lens.look_at().zip(*look_target).and_then(|(look, target)| {
                            crate::camera_look_at::aim(
                                eye,
                                look.aim_point(world[target].w_axis.truncate(), rotations[target]),
                                along,
                            )
                        });
                        Some((placed, aimed.unwrap_or(along)))
                    })
                    .unwrap_or((placed, rotation));
                let mut pose = lens.resolve_pose(placed, rotation)?;
                if let Some(fov) = fov {
                    if !matches!(lens, TransformLens::Perspective(_))
                        || !fov.is_finite()
                        || !(10.0..=120.0).contains(&fov)
                    {
                        return Err(SceneError::Invalid("Camera FOV requires a perspective Camera and a value from 10 to 120 degrees.".into()));
                    }
                    pose.projection = TransformProjection::Perspective {
                        vertical_fov_degrees: fov,
                    };
                }
                if let Some(lens) = overrides.and_then(|overrides| overrides.camera_lenses.get(id))
                {
                    lens.apply(&mut pose)?;
                }
                Ok((None, Some(pose)))
            }
            Some(RuntimeCamera::Orbit { view, follow_index }) => {
                let pos = follow_index.map(|i| world[i].w_axis.truncate().to_array());
                Ok((Some(view.resolve_world_anchor(pos)?), None))
            }
            Some(RuntimeCamera::Chase(index)) => {
                let plan = &self.chase_cameras[*index];
                let target = plan.target_index;
                let arm = plan.view.resolve_arm(world[target], rotations[target])?;
                Ok((None, Some(arm.pose(arm.distance, fov)?)))
            }
        }
    }

    pub fn camera_pose(
        &self,
        id: &str,
        world: &[DMat4],
        rotations: &[DQuat],
        overrides: &RuntimeVisualOverrides,
    ) -> Result<Option<TransformCameraPose>, SceneError> {
        let (orbit, pose) = self.resolve_camera(id, world, rotations, Some(overrides))?;
        Ok(pose.or_else(|| orbit.map(orbit_pose)))
    }

    fn frame_camera_outputs(
        &self,
        mut frame: SceneDrawFrame,
        world: &[DMat4],
        rotations: &[DQuat],
        effective: Option<&[bool]>,
        overrides: Option<&RuntimeVisualOverrides>,
    ) -> Result<SceneDrawFrame, SceneError> {
        frame.primary_viewport = self.primary_viewport;
        let mut outputs = Vec::new();
        for camera in &self.camera_outputs {
            if !effective.map_or(camera.authored_enabled, |effective| effective[camera.owner]) {
                continue;
            }
            let (orbit, pose) =
                self.resolve_camera(&camera.component_id, world, rotations, overrides)?;
            if let Some(pose) = pose.or_else(|| orbit.map(orbit_pose)) {
                outputs.push(CameraOutputView {
                    pose,
                    component_id: Arc::clone(&camera.component_id),
                    output: Arc::clone(&camera.output),
                });
            }
        }
        frame.camera_outputs = (!outputs.is_empty()).then(|| outputs.into());
        Ok(frame)
    }

    pub fn base_scene(&self) -> &Arc<Scene> {
        &self.base_scene
    }

    /// A draw's world matrix: its owner's, times its own when it has one.
    fn draw_world(&self, slot: usize, owner: DMat4) -> DMat4 {
        self.draw_locals[slot].map_or(owner, |local| owner * local)
    }

    pub fn draw_owners(&self) -> &[usize] {
        &self.draw_owners
    }

    /// Resolve an initial frame directly from a `ComponentScene` at its authored pose.
    pub fn build_initial_frame(
        scene: &ComponentScene,
        revision: u64,
        layers: &crate::sorting_layers::SortingLayers,
    ) -> Result<SceneDrawFrame, SceneError> {
        let hierarchy = ObjectHierarchy::build(&scene.objects)?;
        let indices: HashMap<String, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let local: Vec<Transform> = scene
            .objects
            .iter()
            .map(|object| object.transform.clone())
            .collect();
        let mut world = Vec::new();
        scene.resolve_world_matrices_into(&hierarchy, &local, &mut world)?;
        let mut rotations = Vec::new();
        scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
        Self::new(scene, &hierarchy, &indices, revision, layers)?
            .build_frame(scene, &world, &rotations)
    }

    /// Build an immutable draw frame from evaluated world transforms without mutating `base_scene`.
    pub fn build_frame(
        &self,
        scene: &ComponentScene,
        world: &[DMat4],
        rotations: &[DQuat],
    ) -> Result<SceneDrawFrame, SceneError> {
        self.build_frame_with_light_intensities(scene, world, rotations, |_| None)
    }

    /// Apply runtime visual component overrides when rebuilding from component poses.
    pub fn build_frame_with_overrides(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        world: &[DMat4],
        rotations: &[DQuat],
        overrides: &RuntimeVisualOverrides,
    ) -> Result<SceneDrawFrame, SceneError> {
        if overrides.is_empty() {
            return self.build_frame(scene, world, rotations);
        }
        let custom_enabled = (!overrides.object_enabled.is_empty()).then(|| {
            let mut effective = vec![false; scene.objects.len()];
            for &index in &hierarchy.order {
                let parent_enabled =
                    hierarchy.parents[index].is_none_or(|parent| effective[parent]);
                let local_enabled = overrides
                    .object_enabled
                    .get(&index)
                    .copied()
                    .unwrap_or(scene.objects[index].enabled);
                effective[index] = parent_enabled && local_enabled;
            }
            effective
        });
        let effective = custom_enabled
            .as_deref()
            .unwrap_or(&hierarchy.effectively_enabled);

        let needs_mesh_scene = !overrides.meshes.is_empty() || custom_enabled.is_some();
        let has_skins = !self.skin_bindings.is_empty();
        let mut skin_matrices = Vec::new();
        let mut skin_ranges = if has_skins {
            Vec::with_capacity(self.draw_owners.len())
        } else {
            Vec::new()
        };
        let mut kept = None;
        let (draw_scene, matrices, lod_rows, foliage_rows, shadow_rows, static_rows) =
            if needs_mesh_scene {
                let mut custom_scene = (*self.base_scene).clone();
                let mut kept_objects = Vec::with_capacity(self.draw_owners.len());
                let mut matrices = Vec::with_capacity(self.draw_owners.len());
                let mut lod_rows = Vec::new();
                let mut shadow_rows = Vec::new();
                let mut foliage_rows = Vec::new();
                let mut kept_slots = Vec::with_capacity(self.draw_owners.len());
                let base_foliage = self.foliage_rows.as_slice();
                let first_foliage = self.draw_owners.len() - base_foliage.len();
                for (slot, (&owner, comp_id)) in self
                    .draw_owners
                    .iter()
                    .zip(self.draw_component_ids.iter())
                    .enumerate()
                {
                    let mesh_ov = overrides.meshes.get(comp_id);
                    let mesh_enabled =
                        effective[owner] && mesh_ov.and_then(|ov| ov.enabled).unwrap_or(true);
                    if !mesh_enabled {
                        continue;
                    }
                    let mut obj = custom_scene.objects[slot].clone();
                    if let Some(tint) = mesh_ov.and_then(|ov| ov.tint) {
                        if !tint
                            .iter()
                            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                        {
                            return Err(SceneError::Invalid(format!(
                                "invalid runtime tint on component {comp_id}"
                            )));
                        }
                        obj.color = tint;
                    }
                    if let Some(material) = mesh_ov.and_then(|ov| ov.material.as_ref()) {
                        obj.material = Some(material.clone());
                    }
                    if let Some(values) = mesh_ov.and_then(|ov| ov.material_values.as_deref()) {
                        let shared = obj
                            .material
                            .as_ref()
                            .and_then(|id| custom_scene.materials.get(id));
                        if let Some(shared) = shared {
                            let mut copy = shared.clone();
                            values.apply(&mut copy);
                            let id = MeshRuntimeOverride::values_material_id(comp_id);
                            custom_scene.materials.insert(id.clone(), copy);
                            obj.material = Some(id);
                        }
                    }
                    if let Some(lods) = self.lod_rows.row(slot) {
                        MeshLodRows::set_row(&mut lod_rows, kept_objects.len(), lods.clone());
                    }
                    crate::ShadowCastRows::set_row(
                        &mut shadow_rows,
                        kept_objects.len(),
                        mesh_ov
                            .and_then(|ov| ov.cast_shadows)
                            .unwrap_or_else(|| self.shadow_rows.row(slot)),
                    );
                    if slot >= first_foliage {
                        foliage_rows.push(base_foliage[slot - first_foliage].clone());
                    }
                    kept_slots.push(slot);
                    kept_objects.push(obj);
                    matrices.push(component_draw_matrix(
                        self.draw_world(slot, world[owner]),
                        &scene.objects[owner].id,
                    )?);
                    if has_skins {
                        push_draw_skin(
                            self.draw_skins[slot],
                            &self.skin_bindings,
                            world,
                            &scene.objects[owner].id,
                            &mut skin_matrices,
                            &mut skin_ranges,
                        )?;
                    }
                }
                custom_scene.objects = kept_objects;
                let static_rows = self.static_rows.kept(&kept_slots);
                kept = Some(kept_slots);
                (
                    Arc::new(custom_scene),
                    matrices,
                    MeshLodRows::new(lod_rows),
                    FoliageRows::new(foliage_rows),
                    crate::ShadowCastRows::new(shadow_rows),
                    static_rows,
                )
            } else {
                let mut matrices = Vec::with_capacity(self.draw_owners.len());
                for (slot, &owner) in self.draw_owners.iter().enumerate() {
                    matrices.push(component_draw_matrix(
                        self.draw_world(slot, world[owner]),
                        &scene.objects[owner].id,
                    )?);
                    if has_skins {
                        push_draw_skin(
                            self.draw_skins[slot],
                            &self.skin_bindings,
                            world,
                            &scene.objects[owner].id,
                            &mut skin_matrices,
                            &mut skin_ranges,
                        )?;
                    }
                }
                (
                    Arc::clone(&self.base_scene),
                    matrices,
                    self.lod_rows.clone(),
                    self.foliage_rows.clone(),
                    self.shadow_rows.clone(),
                    self.static_rows.clone(),
                )
            };

        let mut lighting = self.base_scene.lighting.clone();
        if !self.light_owners.is_empty() {
            let Lighting::Authored { lights, .. } = &mut lighting else {
                unreachable!("light_owners require Authored lighting");
            };
            for entry in &self.light_owners {
                let pose = component_light_transform(
                    world[entry.owner_index],
                    (entry.is_directional, entry.has_cookie),
                    &scene.objects[entry.owner_index].id,
                    entry.is_turned.then_some(rotations[entry.owner_index]),
                )?;
                let light = lights.get_mut(&entry.id).expect("planned light");
                light.transform = pose;
                if !effective[entry.owner_index] {
                    light.enabled = false;
                }
                if let Some(ov) = overrides.lights.get(&entry.id) {
                    ov.validate(&entry.id)?;
                    if let Some(intensity) = ov.intensity {
                        light.intensity = intensity;
                    }
                    if let Some(color) = ov.color {
                        light.color = color;
                    }
                    if ov.shapes() {
                        light.kind = ov.shape(&light.kind);
                    }
                    if let Some(layers) = ov.affects_layers {
                        light.affects_layers = layers;
                    }
                    if let Some(on) = ov.light_shafts {
                        light.light_shafts = on;
                    }
                    if let Some(enabled) = ov.enabled {
                        light.enabled = enabled && effective[entry.owner_index];
                    }
                }
            }
            lighting.validate_clustered()?;
        }

        let (player_view, transform_camera) = match &self.active_camera {
            Some(camera) => {
                self.resolve_camera(&camera.component_id, world, rotations, Some(overrides))?
            }
            None => (None, None),
        };

        self.frame_camera_outputs(
            SceneDrawFrame::component_frame(
                draw_scene,
                Arc::new(
                    self.attach_probes(
                        HierarchyDraw::from_component_frame_with_skins(
                            matrices,
                            skin_matrices,
                            skin_ranges,
                            Arc::new(lighting),
                            player_view,
                            lod_rows,
                            foliage_rows,
                        )
                        .with_rig_rows(self.rig_rows(world, kept.as_deref()))
                        .with_shadow_rows(shadow_rows)
                        .with_shape_rows(self.shape_rows.played(
                            &self.draw_component_ids,
                            &overrides.shapes,
                            kept.as_deref(),
                        ))
                        .with_static_rows(static_rows),
                        scene,
                        world,
                        Some(effective),
                        Some(overrides),
                    ),
                ),
                transform_camera,
            )
            .with_active_camera(self.active_camera.clone())
            .with_audio(
                self.audio
                    .as_ref()
                    .map(|plan| plan.frame(world, rotations, Some(effective))),
            )
            .with_ui(
                self.ui.as_ref(),
                self.ui_fit.as_ref(),
                self.ui_mirror.as_ref(),
            )
            .with_ui_overrides(&overrides.ui)
            .with_ui_follow(
                self.ui_follow
                    .as_ref()
                    .and_then(|plan| plan.frame(world, Some(effective), &overrides.ui)),
            )
            .with_ui_world(
                self.ui_world
                    .as_ref()
                    .map(|plan| plan.frame(world, Some(effective), &overrides.ui)),
            )
            .with_sprites(self.sprites.clone())
            .with_meshes(&self.generated(world)),
            world,
            rotations,
            Some(effective),
            Some(overrides),
        )
    }

    /// Apply runtime intensity overrides when rebuilding from component poses.
    pub fn build_frame_with_light_intensities(
        &self,
        scene: &ComponentScene,
        world: &[DMat4],
        rotations: &[DQuat],
        intensity_for: impl Fn(&str) -> Option<f32>,
    ) -> Result<SceneDrawFrame, SceneError> {
        let mut matrices = Vec::with_capacity(self.draw_owners.len());
        let has_skins = !self.skin_bindings.is_empty();
        let mut skin_matrices = Vec::new();
        let mut skin_ranges = if has_skins {
            Vec::with_capacity(self.draw_owners.len())
        } else {
            Vec::new()
        };
        for (slot, &owner) in self.draw_owners.iter().enumerate() {
            matrices.push(component_draw_matrix(
                self.draw_world(slot, world[owner]),
                &scene.objects[owner].id,
            )?);
            if has_skins {
                push_draw_skin(
                    self.draw_skins[slot],
                    &self.skin_bindings,
                    world,
                    &scene.objects[owner].id,
                    &mut skin_matrices,
                    &mut skin_ranges,
                )?;
            }
        }
        let mut lighting = self.base_scene.lighting.clone();
        if !self.light_owners.is_empty() {
            let Lighting::Authored { lights, .. } = &mut lighting else {
                unreachable!("light_owners require Authored lighting");
            };
            for entry in &self.light_owners {
                let pose = component_light_transform(
                    world[entry.owner_index],
                    (entry.is_directional, entry.has_cookie),
                    &scene.objects[entry.owner_index].id,
                    entry.is_turned.then_some(rotations[entry.owner_index]),
                )?;
                let light = lights.get_mut(&entry.id).expect("planned light");
                light.transform = pose;
                if let Some(intensity) = intensity_for(&entry.id) {
                    light.intensity = intensity;
                }
            }
            lighting.validate_clustered()?;
        }
        let (player_view, transform_camera) = match &self.active_camera {
            Some(camera) => self.resolve_camera(&camera.component_id, world, rotations, None)?,
            None => (None, None),
        };
        self.frame_camera_outputs(
            SceneDrawFrame::component_frame(
                Arc::clone(&self.base_scene),
                Arc::new(
                    self.attach_probes(
                        HierarchyDraw::from_component_frame_with_skins(
                            matrices,
                            skin_matrices,
                            skin_ranges,
                            Arc::new(lighting),
                            player_view,
                            self.lod_rows.clone(),
                            self.foliage_rows.clone(),
                        )
                        .with_rig_rows(self.rig_rows(world, None))
                        .with_shadow_rows(self.shadow_rows.clone())
                        .with_shape_rows(self.shape_rows.clone())
                        .with_static_rows(self.static_rows.clone()),
                        scene,
                        world,
                        None,
                        None,
                    ),
                ),
                transform_camera,
            )
            .with_active_camera(self.active_camera.clone())
            .with_audio(
                self.audio
                    .as_ref()
                    .map(|plan| plan.frame(world, rotations, None)),
            )
            .with_ui(
                self.ui.as_ref(),
                self.ui_fit.as_ref(),
                self.ui_mirror.as_ref(),
            )
            .with_ui_follow(
                self.ui_follow
                    .as_ref()
                    .and_then(|plan| plan.frame(world, None, &BTreeMap::new())),
            )
            .with_ui_world(
                self.ui_world
                    .as_ref()
                    .map(|plan| plan.frame(world, None, &Arc::default())),
            )
            .with_sprites(self.sprites.clone())
            .with_meshes(&self.generated(world)),
            world,
            rotations,
            None,
            None,
        )
    }
}

/// The skin a sprite with a 2D rig draws with; none for any other.
fn sprite_skin(
    sprite: &crate::sprite::SpriteRenderer,
    owner: usize,
    object_skin: Option<usize>,
    bindings: &mut Vec<SkinBinding>,
) -> Option<usize> {
    let skin = object_skin.map(|index| {
        let held = &bindings[index];
        (&held.joint_indices[..], &held.inverse_bind_matrices[..])
    });
    let rigged = crate::sprite_rig::binding(sprite, owner, skin)?;
    bindings.push(SkinBinding {
        joint_indices: rigged.joints,
        inverse_bind_matrices: rigged.inverse_binds,
        mirror: Some(rigged.mirror),
    });
    Some(bindings.len() - 1)
}

#[path = "draw_placed.rs"]
mod placed;
pub use placed::PlacedPart;

fn push_draw_skin(
    skin_index: Option<usize>,
    bindings: &[SkinBinding],
    world: &[DMat4],
    owner_id: &str,
    skin_matrices: &mut Vec<Mat4>,
    skin_ranges: &mut Vec<(u32, u32)>,
) -> Result<(), SceneError> {
    let Some(skin_index) = skin_index else {
        skin_ranges.push((0, 0));
        return Ok(());
    };
    let binding = &bindings[skin_index];
    let mirror = binding.mirror.and_then(|m| m.matrix(world));
    let base = skin_matrices.len() as u32;
    let count = binding.joint_indices.len() as u32;
    for (&joint_index, &ibm) in binding
        .joint_indices
        .iter()
        .zip(&binding.inverse_bind_matrices)
    {
        let bent = world[joint_index] * ibm;
        let matrix = mirror.map_or(bent, |mirror| mirror * bent).as_mat4();
        if !matrix.is_finite() {
            return Err(SceneError::Invalid(format!(
                "skin matrix on {owner_id} exceeds renderer precision"
            )));
        }
        skin_matrices.push(matrix);
    }
    skin_ranges.push((base, count));
    Ok(())
}

fn component_draw_matrix(world: DMat4, id: &str) -> Result<Mat4, SceneError> {
    let matrix = world.as_mat4();
    let linear = Mat3::from_mat4(matrix);
    let determinant = linear.determinant();
    if !matrix.is_finite()
        || !determinant.is_finite()
        || determinant <= 0.0
        || !linear.inverse().is_finite()
    {
        return Err(SceneError::Invalid(format!(
            "world transform on {id} exceeds renderer precision"
        )));
    }
    Ok(matrix)
}

fn component_light_transform(
    world: DMat4,
    (is_directional, has_cookie): (bool, bool),
    id: &str,
    rotation: Option<DQuat>,
) -> Result<Transform, SceneError> {
    let mut transform = Transform {
        translation: world.w_axis.truncate().as_vec3().to_array(),
        ..Transform::default()
    };
    if let Some(rotation) = rotation {
        let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
        transform.rotation = [x as f32, y as f32, z as f32];
    } else if is_directional && has_cookie {
        transform.rotation = crate::lighting::turned_sun_rotation(world).ok_or_else(|| {
            SceneError::Invalid(format!(
                "world direction on {id} exceeds renderer precision"
            ))
        })?;
    } else if is_directional {
        let direction = world.z_axis.truncate();
        let magnitude = direction.abs().max_element();
        if !magnitude.is_finite() || magnitude == 0.0 {
            return Err(SceneError::Invalid(format!(
                "world direction on {id} exceeds renderer precision"
            )));
        }
        let axis = (direction / magnitude).normalize().as_vec3();
        let (z, y, x) = Quat::from_rotation_arc(Vec3::Z, axis).to_euler(EulerRot::ZYX);
        transform.rotation = [x, y, z];
    }
    transform.validate()?;
    Ok(transform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{Component, ComponentInstance, Geometry, ObjectNode};
    use crate::Session;

    #[test]
    fn mesh_lod_rows_follow_each_renderer_after_runtime_visibility_filtering() {
        let mut legacy = Scene::empty("lod-rows");
        legacy.objects.push(Object::cube("prop", None));
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        let first = scene.objects[0].components[0].id.clone();
        let lod = MeshLodLevel {
            screen_height: 0.4,
            geometry: Geometry::Primitive {
                shape: crate::Primitive::Plane,
            },
        };
        scene.objects[0].components.push(ComponentInstance {
            id: "other-renderer".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.; 4],
                material: None,
                lod_levels: vec![lod.clone()],
                cross_fade: true,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        let old_profile = serde_json::to_value(&scene.objects[0].components[0]).unwrap();
        assert!(old_profile.get("lod_levels").is_none());
        assert!(
            old_profile.get("cross_fade").is_none(),
            "off is not written"
        );
        assert_eq!(
            serde_json::from_value::<ComponentInstance>(old_profile).unwrap(),
            scene.objects[0].components[0],
        );
        let hierarchy = scene.validate().unwrap();
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
        let levels = frame.hierarchy().unwrap().lod_rows();
        assert!(levels.row(0).is_none());
        assert_eq!(
            levels.row(1).unwrap().levels.as_ref(),
            std::slice::from_ref(&lod)
        );
        assert!(levels.row(1).unwrap().cross_fade);
        let plan = ComponentDrawPlan::new(
            &scene,
            &hierarchy,
            &HashMap::from([("prop".into(), 0)]),
            0,
            &Default::default(),
        )
        .unwrap();
        let mut overrides = RuntimeVisualOverrides::default();
        overrides.meshes.insert(
            first,
            MeshRuntimeOverride {
                enabled: Some(false),
                ..Default::default()
            },
        );
        let frame = plan
            .build_frame_with_overrides(
                &scene,
                &hierarchy,
                &[DMat4::IDENTITY],
                &[DQuat::IDENTITY],
                &overrides,
            )
            .unwrap();
        assert_eq!(frame.scene().objects.len(), 1);
        let shown = frame.hierarchy().unwrap().lod_rows().row(0).unwrap();
        assert_eq!(shown.levels[..], [lod]);
        assert!(shown.cross_fade);
        assert!(frame.hierarchy().unwrap().lod_rows().row(1).is_none());
        assert!(matches!(
            scene.objects[0].collider_geometry(),
            Some(Geometry::Cube)
        ));
    }

    #[test]
    fn a_sprite_draws_as_a_plane_stood_up_with_its_own_unlit_material() {
        use crate::sprite::SpriteRenderer;
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("sprites")).unwrap()).unwrap();
        let object = |id: &str, translation: [f32; 3], components| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: None,
            transform: Transform {
                translation,
                ..Transform::default()
            },
            enabled: true,
            components,
        };
        let sprite = |id: &str, value: SpriteRenderer| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::SpriteRenderer(value),
        };
        scene.objects = vec![
            object(
                "hero",
                [1.0, 2.0, 3.0],
                vec![sprite(
                    "hero-sprite",
                    SpriteRenderer {
                        texture: Some("hero".into()),
                        color: [1.0, 0.5, 0.25, 0.75],
                        size: [2.0, 4.0],
                        flip_x: true,
                        flip_y: false,
                        sorting_order: 2,
                        ..SpriteRenderer::default()
                    },
                )],
            ),
            object(
                "crate",
                [0.0; 3],
                vec![ComponentInstance {
                    id: "crate-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                }],
            ),
            object("off", [0.0; 3], {
                let mut hidden = sprite("off-sprite", SpriteRenderer::default());
                hidden.enabled = false;
                vec![hidden]
            }),
        ];
        let hierarchy = scene.validate().unwrap();
        let indices = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let plan =
            ComponentDrawPlan::new(&scene, &hierarchy, &indices, 1, &Default::default()).unwrap();
        // One draw for the sprite and one for the cube; the disabled sprite has none.
        let draws = &plan.base_scene.objects;
        assert_eq!(draws.len(), 2);
        assert_eq!(plan.draw_component_ids, ["hero-sprite", "crate-mesh"]);
        assert_eq!(draws[0].primitive, Some(crate::Primitive::Plane));
        assert_eq!(draws[0].color, [1.0; 4], "the material carries the colour");
        let material = &plan.base_scene.materials[draws[0].material.as_deref().unwrap()];
        assert_eq!(draws[0].material.as_deref(), Some("sprite.hero-sprite"));
        assert_eq!(material.response, crate::MaterialResponse::Unlit);
        assert_eq!(material.alpha_mode, crate::AlphaMode::Blend);
        assert_eq!(material.base_color_texture.as_deref(), Some("hero"));
        assert_eq!((material.tint, material.opacity), ([1.0, 0.5, 0.25], 0.75));
        assert_eq!(material.uv_tiling, [-1.0, 1.0], "flipped left to right");
        assert!(draws[1].material.is_none() && plan.draw_locals[1].is_none());
        // The plane's corners land on the sprite's rectangle around the object.
        let world = scene.world_matrices_in(&hierarchy).unwrap();
        let matrix = plan.draw_world(0, world[0]);
        let top_left = matrix.transform_point3(glam::DVec3::new(-5.0, 0.0, -5.0));
        let bottom_right = matrix.transform_point3(glam::DVec3::new(5.0, 0.0, 5.0));
        assert!(
            (top_left - glam::DVec3::new(0.0, 4.0, 3.0)).length() < 1e-9,
            "{top_left}"
        );
        assert!(
            (bottom_right - glam::DVec3::new(2.0, 0.0, 3.0)).length() < 1e-9,
            "{bottom_right}"
        );
        component_draw_matrix(matrix, "hero").unwrap();
        // Every frame builder stands the sprite up: plain, with overrides
        // that hide a mesh, and with overrides that do not.
        let rotations = vec![DQuat::IDENTITY; scene.objects.len()];
        let expected = component_draw_matrix(matrix, "hero").unwrap();
        let plain = plan.build_frame(&scene, &world, &rotations).unwrap();
        let mut hides = RuntimeVisualOverrides::default();
        hides.meshes.insert(
            "crate-mesh".into(),
            MeshRuntimeOverride {
                enabled: Some(false),
                ..Default::default()
            },
        );
        let hidden = plan
            .build_frame_with_overrides(&scene, &hierarchy, &world, &rotations, &hides)
            .unwrap();
        let mut tints = RuntimeVisualOverrides::default();
        tints.camera_fovs.insert("none".into(), 60.0);
        let tinted = plan
            .build_frame_with_overrides(&scene, &hierarchy, &world, &rotations, &tints)
            .unwrap();
        for (name, frame) in [("plain", &plain), ("hidden", &hidden), ("tinted", &tinted)] {
            let matrices = frame.hierarchy().unwrap().matrices();
            assert_eq!(matrices[0], expected, "{name}");
            // Its Sorting Order reaches the renderer through every builder.
            let sprites = frame.sprites().expect(name);
            assert_eq!(sprites.0.len(), 1, "{name}");
            assert_eq!(sprites.get("sprite.hero-sprite").unwrap().sorting_order, 2);
        }
        assert_eq!(
            hidden.hierarchy().unwrap().matrices().len(),
            1,
            "the cube is hidden"
        );
        // The scene's own materials are untouched.
        assert!(scene.materials.is_empty());
        // With every order at 0 a frame carries no sprite table at all.
        if let Component::SpriteRenderer(sprite) = &mut scene.objects[0].components[0].kind {
            sprite.sorting_order = 0;
        }
        let plan =
            ComponentDrawPlan::new(&scene, &hierarchy, &indices, 2, &Default::default()).unwrap();
        assert!(plan.sprites().is_none());
        let frame = plan.build_frame(&scene, &world, &rotations).unwrap();
        assert!(frame.sprites().is_none());
    }

    #[test]
    fn water_draws_as_a_plane_at_its_size_with_a_shared_lit_blended_material() {
        use crate::water::Water;
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("water")).unwrap()).unwrap();
        let water = |object_id: &str, component_id: &str, at: [f32; 3], value: Water| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: object_id.into(),
            name: object_id.into(),
            parent: None,
            transform: Transform {
                translation: at,
                ..Transform::default()
            },
            enabled: true,
            components: vec![ComponentInstance {
                id: component_id.into(),
                enabled: true,
                kind: Component::Water(value),
            }],
        };
        scene.objects = vec![
            water(
                "pond",
                "pond-water",
                [1.0, -2.0, 3.0],
                Water {
                    size: [8.0, 30.0],
                    opacity: 0.5,
                    wave_height: 0.0,
                    ..Water::default()
                },
            ),
            water(
                "lake",
                "lake-water",
                [0.0; 3],
                Water {
                    wave_height: 0.4,
                    direction: 90.0,
                    ..Water::default()
                },
            ),
        ];
        let hierarchy = scene.validate().unwrap();
        let indices = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let plan =
            ComponentDrawPlan::new(&scene, &hierarchy, &indices, 1, &Default::default()).unwrap();
        let draws = &plan.base_scene.objects;
        assert_eq!(plan.draw_component_ids, ["pond-water", "lake-water"]);
        assert_eq!(draws[0].primitive, Some(crate::Primitive::Plane));
        assert_eq!(draws[0].material.as_deref(), Some("water.pond-water"));
        // Calm water is the Plane; water with waves is a grid its material
        // lifts, generated once and shared.
        assert_eq!(draws[0].mesh, None);
        assert_eq!(draws[1].primitive, None);
        assert_eq!(draws[1].mesh.as_deref(), Some("water.lake-water"));
        let grid = plan.meshes.get("water.lake-water").unwrap();
        assert!(Arc::ptr_eq(grid, &Water::default().surface_mesh().unwrap()));
        assert!(plan.meshes.get("water.pond-water").is_none());
        let pond = &plan.base_scene.materials["water.pond-water"];
        let lake = &plan.base_scene.materials["water.lake-water"];
        assert_eq!(pond.alpha_mode, crate::AlphaMode::Blend);
        assert_eq!(pond.opacity, 0.5);
        assert!(matches!(
            pond.response,
            crate::MaterialResponse::Dielectric { .. }
        ));
        // Both share one source; their values differ only as parameters.
        assert!(Arc::ptr_eq(
            pond.surface_shader.as_ref().unwrap(),
            lake.surface_shader.as_ref().unwrap()
        ));
        assert_ne!(
            pond.shader_parameters["waves"],
            lake.shader_parameters["waves"]
        );
        // The plane's corners land on the surface's rectangle around the object.
        let world = scene.world_matrices_in(&hierarchy).unwrap();
        let matrix = plan.draw_world(0, world[0]);
        let corner = matrix.transform_point3(glam::DVec3::new(5.0, 0.0, 5.0));
        assert!(
            (corner - glam::DVec3::new(5.0, -2.0, 18.0)).length() < 1e-9,
            "{corner}"
        );
        let rotations = vec![DQuat::IDENTITY; scene.objects.len()];
        let frame = plan.build_frame(&scene, &world, &rotations).unwrap();
        assert_eq!(
            frame.hierarchy().unwrap().matrices()[0],
            component_draw_matrix(matrix, "pond").unwrap()
        );
        assert!(scene.materials.is_empty(), "the scene's own are untouched");
        // A second Water, or one beside a mesh, is refused.
        let mut doubled = scene.clone();
        let extra = doubled.objects[1].components[0].clone();
        doubled.objects[0].components.push(ComponentInstance {
            id: "pond-water-2".into(),
            ..extra
        });
        assert!(doubled.validate().is_err());
    }

    #[test]
    fn the_sprites_sample_draws_two_blended_sprites_with_the_disc_in_front() {
        let source = include_str!("../../../examples/content/sprites/overlap.scene.json");
        let scene = ComponentScene::read_json(source.as_bytes()).unwrap();
        // A scene saved before sheets and Sorting Order re-saves unchanged.
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        assert_eq!(
            String::from_utf8(saved).unwrap().trim_end(),
            source.trim_end()
        );
        let hierarchy = scene.validate().unwrap();
        let indices = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let plan =
            ComponentDrawPlan::new(&scene, &hierarchy, &indices, 1, &Default::default()).unwrap();
        let world = scene.world_matrices_in(&hierarchy).unwrap();
        let rotations = vec![DQuat::IDENTITY; scene.objects.len()];
        let frame = plan.build_frame(&scene, &world, &rotations).unwrap();
        let draw = frame.scene();
        let matrices = frame.hierarchy().unwrap().matrices();
        // Each sprite is a Plane with its own unlit, blended, textured material.
        let sprites: Vec<_> = draw
            .objects
            .iter()
            .zip(matrices)
            .map(|(object, matrix)| {
                let material = &draw.materials[object.material.as_deref().unwrap()];
                assert_eq!(object.primitive, Some(crate::Primitive::Plane));
                assert_eq!(material.response, crate::MaterialResponse::Unlit);
                assert_eq!(material.alpha_mode, crate::AlphaMode::Blend);
                assert!(material.base_color_texture.is_some());
                (object.id.as_str(), *matrix)
            })
            .collect();
        assert_eq!(sprites.len(), 2);
        let of = |id: &str| sprites.iter().find(|(found, _)| *found == id).unwrap().1;
        let (frame_matrix, disc_matrix) = (of("frame"), of("disc"));
        // They stand in XY facing +Z, and the disc is nearer a camera at +Z.
        for matrix in [frame_matrix, disc_matrix] {
            let normal = matrix.transform_vector3(glam::Vec3::Y);
            assert!((normal - glam::Vec3::Z).length() < 1e-5, "{normal}");
        }
        assert!(disc_matrix.w_axis.z > frame_matrix.w_axis.z);
        // The frame is 3 wide: the plane's 10 units become 3.
        let width = frame_matrix.transform_vector3(glam::Vec3::X * 10.0);
        assert!((width - glam::Vec3::X * 3.0).length() < 1e-5, "{width}");
        // Its camera is orthographic.
        assert!(source.contains("transform_orthographic"));
    }

    #[test]
    fn component_draw_plan_evaluates_world_skin_matrices_and_respects_enabled_state() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("skinned-frame")).unwrap())
                .unwrap();
        scene.objects = vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "joint-root".into(),
                name: "JointRoot".into(),
                parent: None,
                transform: Transform {
                    translation: [1.0, 0.0, 0.0],
                    ..Transform::default()
                },
                enabled: true,
                components: vec![],
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "joint-tip".into(),
                name: "JointTip".into(),
                parent: Some("joint-root".into()),
                transform: Transform {
                    translation: [0.0, 2.0, 0.0],
                    rotation: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
                    ..Transform::default()
                },
                enabled: true,
                components: vec![],
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "mesh-node".into(),
                name: "MeshNode".into(),
                parent: None,
                transform: Transform {
                    translation: [5.0, 0.0, 0.0],
                    ..Transform::default()
                },
                enabled: true,
                components: vec![
                    ComponentInstance {
                        id: "skin".into(),
                        enabled: true,
                        kind: Component::Skin {
                            joints: vec!["joint-root".into(), "joint-tip".into()],
                            inverse_bind_matrices: vec![
                                Mat4::IDENTITY.to_cols_array(),
                                Mat4::from_translation(Vec3::new(-1.0, -2.0, 0.0)).to_cols_array(),
                            ],
                        },
                    },
                    ComponentInstance {
                        id: "mesh".into(),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry: Geometry::Cube,
                            tint: [1.0; 4],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    },
                ],
            },
        ];

        let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        let draw = frame.hierarchy().unwrap();
        assert_eq!(draw.skin_range(0), (0, 2));
        let skins = draw.skin_matrices();
        assert_eq!(skins.len(), 2);
        // joint-root at [1, 0, 0] with identity IBM -> maps origin to (1, 0, 0)
        assert!((skins[0].transform_point3(Vec3::ZERO) - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
        // joint-tip is translated to (1, 2, 0) and rotated +90 deg around Z; point at bind pose (1, 2, 0)
        // maps through IBM to origin in joint local space, then back to (1, 2, 0) in world space.
        assert!(
            (skins[1].transform_point3(Vec3::new(1.0, 2.0, 0.0)) - Vec3::new(1.0, 2.0, 0.0))
                .length()
                < 1e-5
        );
        // Point (2, 2, 0) at bind pose is +X from joint-tip -> rotates +90 deg around Z to (1, 3, 0).
        assert!(
            (skins[1].transform_point3(Vec3::new(2.0, 2.0, 0.0)) - Vec3::new(1.0, 3.0, 0.0))
                .length()
                < 1e-5
        );

        // Disabling Skin emits no skin matrices for the draw slot.
        scene.objects[2].components[0].enabled = false;
        let disabled =
            ComponentDrawPlan::build_initial_frame(&scene, 2, &Default::default()).unwrap();
        let disabled_draw = disabled.hierarchy().unwrap();
        assert_eq!(disabled_draw.skin_range(0), (0, 0));
        assert!(disabled_draw.skin_matrices().is_empty());
    }
}
