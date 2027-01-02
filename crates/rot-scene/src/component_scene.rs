//! Component scene data and hierarchy for C-02. The existing scene loader
//! remains the entry point until migration and consumer integration land.

pub use crate::chase_camera::{
    ChaseArm, ChaseLook, FramingExample, LookAxis, ThirdPersonFollowView, MOUSE_LOOK_TICK,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub use crate::camera_look_at::CameraLookAt;
use crate::camera_output::CameraOutput;
use glam::{DMat4, DQuat, EulerRot};
use serde::{Deserialize, Serialize};

use crate::{
    hud::Hud,
    input::{validate_action_map, ActionMap},
    strict_json, validate_id, validate_name, validate_screen_color_size, Ambient, AnimationBinding,
    AnimatorStateMachine, BackgroundColor, BehaviorBinding, BehaviorSource, BindingTarget,
    Collider, ColliderRole, ColliderShape, DisplayProfile, Fog, Light, LightKind, Lighting,
    OpaqueMaterial, PlayerView, PostProcess, Primitive, PropertyValue, SceneError, Session, Sky,
    SkyImage, SoundAssetReferences, Transform, MAX_SOURCES, MAX_SOURCE_BYTES,
};

#[path = "component_session.rs"]
mod session;
pub use session::{
    plan_scene_move, step_scene_move, CommittedAiEdit, ComponentSession, Crossing,
    DuplicatedObjects, FolderPlace, HistoryAction, HistoryOrigin, MoveStep, ObjectClip,
    PrefabApplyLevel, PrefabChange, PrefabDrop, PrefabDropChange, PrefabFileEdit, ProjectFileEdit,
    ProjectMaterialEdit, ProjectPlayerEdit, ProjectStringsEdit, SavedComponentPin,
    SavedComponentScene, SceneMove, TERRAIN_HISTORY_BYTES,
};
#[cfg(unix)]
pub use session::{ComponentSave, PreparedComponentSave};
#[path = "component_prefab.rs"]
mod prefab;
pub use prefab::{
    component_field, names_scene_ids, PrefabFields, PrefabInstance, PrefabPart, PrefabProperty,
    PrefabSource, RemovedObject, RuntimePrefab, RuntimePrefabInstance,
};
#[path = "component_prefab_nesting.rs"]
mod prefab_nesting;
pub use prefab_nesting::{PrefabLibrary, ResolvedPrefab, MAX_PREFAB_NESTING};
#[path = "component_beside.rs"]
mod beside;
#[path = "component_prefab_variant.rs"]
mod prefab_variant;
pub use beside::SceneBeside;
#[path = "component_folders.rs"]
mod folders;
pub use folders::{SceneFolder, SceneFolders};
#[path = "component_references.rs"]
mod references;
#[path = "component_scene_part.rs"]
mod scene_part;
pub use scene_part::{
    check_scene_part_chains, part_only_files, scene_part, scene_part_document, scene_part_key,
    scene_part_name,
};

pub const FORMAT_VERSION: u32 = 23;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentScene {
    pub id: String,
    pub objects: Vec<ObjectNode>,
    /// The Hierarchy's folders, for the editor alone.
    #[serde(default, skip_serializing_if = "SceneFolders::is_empty")]
    pub folders: SceneFolders,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prefabs: BTreeMap<String, PrefabInstance>,
    /// Prefab hierarchies baked by the project snapshot for runtime spawning.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runtime_prefabs: BTreeMap<String, RuntimePrefab>,
    /// The scenes the editor's Play starts beside this one, by their
    /// `runtime_prefabs` keys. Never in a file.
    #[serde(skip)]
    pub open_parts: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, OpaqueMaterial>,
    #[serde(default, skip_serializing_if = "DisplayProfile::is_legacy")]
    pub display: DisplayProfile,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub background: Option<BackgroundColor>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub sky: Option<Sky>,
    /// HDR panorama used instead of the sky colors while `sky` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky_image: Option<SkyImage>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub fog: Option<Fog>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub post_process: Option<PostProcess>,
    /// Exact source for the optional post-tonemapping color function.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_color: Option<std::sync::Arc<str>>,
    /// None preserves the implicit lighting used by legacy scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Ambient>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, BehaviorSource>,
    /// Accepted file content embedded for Play, Play Checks, and Build.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub script_files: BTreeMap<String, ScriptFile>,
    /// Project Lua modules keyed by their exact Assets/ path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub script_modules: BTreeMap<String, ScriptFile>,
    /// Animation Clip files by asset ID, embedded for Play, Play Checks and
    /// Build. A saved scene names clips by ID and holds none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub animation_clips: BTreeMap<String, crate::animation_clip::AnimationClip>,
    /// Timeline files by asset ID, embedded for Play, Play Checks and Build
    /// as clips are. A saved scene names them by ID and holds none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub timeline_sequences: BTreeMap<String, crate::timeline_sequence::TimelineSequence>,
    /// Physics Material files by asset ID, embedded for Play, Play Checks
    /// and Build as clips are. A saved scene names them by ID and holds none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub physics_materials: BTreeMap<String, crate::physics_material::PhysicsMaterial>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: ActionMap,
    #[serde(default, skip_serializing_if = "Hud::is_default")]
    pub hud: Hud,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gameplay_camera: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity: Option<[f32; 3]>,
    /// How far from the camera Sun shadows reach, in metres. None keeps the
    /// automatic reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_distance: Option<f32>,
    /// The scene's Wind for Foliage with a Wind Response. None is calm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<crate::wind::Wind>,
    /// Indirect light baked into the vertices of static Mesh Renderers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baked_lighting: Option<crate::baked_lighting::BakedLighting>,
    /// Lightmap texels along each metre of baked scenery. None is
    /// [`crate::baked_lighting::DEFAULT_TEXELS_PER_METRE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap_texels_per_metre: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptFile {
    pub asset_id: String,
    /// Exact project-relative provenance. The runtime never opens this path.
    pub path: String,
    pub text: String,
}

impl ScriptFile {
    pub fn validate(&self) -> Result<(), SceneError> {
        validate_id(&self.asset_id)?;
        if self.path.len() > 256
            || self.path.contains(['\\', '\0'])
            || self.path.split('/').any(|part| {
                part.is_empty() || part == "." || part == ".." || part.starts_with(".rot-")
            })
            || self.text.len() > MAX_SOURCE_BYTES
        {
            return Err(SceneError::Invalid(format!(
                "baked Lua files need project-relative provenance and at most {MAX_SOURCE_BYTES} bytes (MAX_SOURCE_BYTES) of UTF-8 text"
            )));
        }
        Ok(())
    }

    /// Runtime view for legacy update, debugger and audio consumers. Numbered
    /// host contracts are never serialized for baked file-backed scripts.
    pub fn compatibility_source(&self, movement: ScriptMovement) -> BehaviorSource {
        let label: String = self
            .path
            .chars()
            .map(|ch| if ch.is_control() { '�' } else { ch })
            .collect();
        let label = label.trim();
        let label = if label.len() <= 128 {
            label.to_owned()
        } else {
            let prefix = "…/";
            let cutoff = label.ceil_char_boundary(label.len() - (128 - prefix.len()));
            format!("{prefix}{}", &label[cutoff..])
        };
        BehaviorSource {
            label: (!label.is_empty()).then_some(label),
            language_id: "lua54".into(),
            host_api_version: match movement {
                ScriptMovement::Ordinary => crate::INPUT_HOST_API_VERSION,
                ScriptMovement::KinematicSphere => crate::KINEMATIC_HOST_API_VERSION,
            },
            text: self.text.clone(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SceneFile<S> {
    format: String,
    format_version: u32,
    /// Set once limits and motors are written as the owning object sees them.
    /// Files without it were saved with Rapier's convention and are converted
    /// when read.
    #[serde(default, skip_serializing_if = "is_false")]
    joints_follow_owner: bool,
    scene: S,
}

/// A v23 camera uses an orbit, the owner's pose or a target-driven arm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CameraView {
    Orbit(PlayerView),
    Transform(TransformLens),
    ThirdPersonFollow(ThirdPersonFollowView),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TransformLens {
    Perspective(TransformPerspective),
    Orthographic(TransformOrthographic),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransformOrthographic {
    #[serde(rename = "type")]
    kind: OrthographicKind,
    pub vertical_size: f32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub aspect_ratio: Option<f32>,
    pub clip: OrthographicClip,
    /// Turn toward an object every tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<CameraLookAt>,
    /// Slide across and up to keep an object in view, for 2D games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<crate::camera_follow_2d::CameraFollow2d>,
    /// Ride a Path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<crate::camera_path::CameraPath>,
    /// Draw from a position rounded to whole drawn pixels, so sprites and
    /// tiles do not shimmer as the view scrolls. Drawing only: the camera's
    /// position, what scripts read and what is saved are unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub snap_to_pixels: bool,
    /// Keep the camera's position inside an object's box in Play. Boxed,
    /// as most cameras have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confine: Option<Box<crate::camera_confine::CameraConfine>>,
}

impl TransformOrthographic {
    pub fn new(vertical_size: f32, aspect_ratio: Option<f32>, clip: OrthographicClip) -> Self {
        Self {
            kind: OrthographicKind::TransformOrthographic,
            vertical_size,
            aspect_ratio,
            clip,
            look_at: None,
            follow: None,
            path: None,
            snap_to_pixels: false,
            confine: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrthographicClip {
    pub near: f32,
    pub far: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OrthographicKind {
    TransformOrthographic,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum TransformProjection {
    Perspective { vertical_fov_degrees: f32 },
    Orthographic { vertical_size: f32 },
}

impl TransformProjection {
    pub fn mode(self) -> &'static str {
        match self {
            Self::Perspective { .. } => "transform_perspective",
            Self::Orthographic { .. } => "transform_orthographic",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransformPerspective {
    #[serde(rename = "type")]
    kind: PerspectiveKind,
    pub vertical_fov_degrees: f32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub aspect_ratio: Option<f32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub clip: Option<CameraClip>,
    /// Turn toward an object every tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<CameraLookAt>,
    /// Ride a Path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<crate::camera_path::CameraPath>,
    /// Keep the camera's position inside an object's box in Play. Boxed,
    /// as most cameras have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confine: Option<Box<crate::camera_confine::CameraConfine>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraClip {
    pub near: f32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_lens_value"
    )]
    pub far: Option<f32>,
}

fn present_lens_value<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PerspectiveKind {
    TransformPerspective,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct TransformCameraPose {
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    #[serde(flatten)]
    pub projection: TransformProjection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<CameraClip>,
}

impl TransformLens {
    /// The Look At setting, for either projection.
    pub fn look_at(&self) -> Option<&CameraLookAt> {
        match self {
            Self::Perspective(lens) => lens.look_at.as_ref(),
            Self::Orthographic(lens) => lens.look_at.as_ref(),
        }
    }

    pub fn look_at_mut(&mut self) -> &mut Option<CameraLookAt> {
        match self {
            Self::Perspective(lens) => &mut lens.look_at,
            Self::Orthographic(lens) => &mut lens.look_at,
        }
    }

    /// The Path the camera rides, for either projection.
    pub fn path(&self) -> Option<&crate::camera_path::CameraPath> {
        match self {
            Self::Perspective(lens) => lens.path.as_ref(),
            Self::Orthographic(lens) => lens.path.as_ref(),
        }
    }

    pub fn path_mut(&mut self) -> &mut Option<crate::camera_path::CameraPath> {
        match self {
            Self::Perspective(lens) => &mut lens.path,
            Self::Orthographic(lens) => &mut lens.path,
        }
    }

    /// The 2D follow setting; orthographic views only.
    pub fn follow(&self) -> Option<&crate::camera_follow_2d::CameraFollow2d> {
        match self {
            Self::Perspective(_) => None,
            Self::Orthographic(lens) => lens.follow.as_ref(),
        }
    }

    pub fn projection(&self) -> TransformProjection {
        match self {
            Self::Perspective(lens) => TransformProjection::Perspective {
                vertical_fov_degrees: lens.vertical_fov_degrees,
            },
            Self::Orthographic(lens) => TransformProjection::Orthographic {
                vertical_size: lens.vertical_size,
            },
        }
    }

    pub fn resolve_pose(
        &self,
        world: DMat4,
        rotation: glam::DQuat,
    ) -> Result<TransformCameraPose, SceneError> {
        let eye = world.w_axis.truncate().as_vec3();
        if !eye.is_finite() || !rotation.is_finite() {
            return Err(SceneError::Invalid(
                "Game Camera position or orientation exceeds renderer precision.".into(),
            ));
        }
        let rotation = rotation.normalize();
        let (aspect_ratio, clip) = match self {
            Self::Perspective(lens) => (lens.aspect_ratio, lens.clip),
            Self::Orthographic(lens) => (
                lens.aspect_ratio,
                Some(CameraClip {
                    near: lens.clip.near,
                    far: Some(lens.clip.far),
                }),
            ),
        };
        Ok(TransformCameraPose {
            eye: eye.to_array(),
            forward: (rotation * -glam::DVec3::Z).as_vec3().to_array(),
            up: (rotation * glam::DVec3::Y).as_vec3().to_array(),
            projection: self.projection(),
            aspect_ratio,
            clip,
        })
    }
}

impl From<PlayerView> for CameraView {
    fn from(value: PlayerView) -> Self {
        Self::Orbit(value)
    }
}

impl CameraView {
    pub fn transform_perspective(vertical_fov_degrees: f32) -> Self {
        Self::transform_perspective_with_lens(vertical_fov_degrees, None, None)
    }

    pub fn transform_perspective_with_lens(
        vertical_fov_degrees: f32,
        aspect_ratio: Option<f32>,
        clip: Option<CameraClip>,
    ) -> Self {
        Self::Transform(TransformLens::Perspective(TransformPerspective {
            kind: PerspectiveKind::TransformPerspective,
            vertical_fov_degrees,
            aspect_ratio,
            clip,
            look_at: None,
            path: None,
            confine: None,
        }))
    }

    pub fn followed_target(&self) -> Option<&str> {
        match self {
            Self::Orbit(view) => view.followed_target(),
            Self::Transform(_) => None,
            Self::ThirdPersonFollow(view) => Some(&view.target),
        }
    }

    pub fn followed_target_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Orbit(PlayerView {
                anchor: crate::PlayerAnchor::Follow { target_id, .. },
                ..
            }) => Some(target_id),
            Self::ThirdPersonFollow(view) => Some(&mut view.target),
            Self::Orbit(_) | Self::Transform(_) => None,
        }
    }

    pub fn is_fixed(&self) -> bool {
        matches!(self, Self::Orbit(view) if view.followed_target().is_none())
    }

    /// The object a Transform camera's Look At aims at.
    pub fn look_at_target(&self) -> Option<&str> {
        match self {
            Self::Transform(lens) => lens.look_at().map(|look| look.target.as_str()),
            Self::Orbit(_) | Self::ThirdPersonFollow(_) => None,
        }
    }

    pub fn look_at_target_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Transform(lens) => lens.look_at_mut().as_mut().map(|look| &mut look.target),
            Self::Orbit(_) | Self::ThirdPersonFollow(_) => None,
        }
    }

    /// The object an orthographic Transform camera's 2D follow keeps in view.
    pub fn follow_2d_target(&self) -> Option<&str> {
        match self {
            Self::Transform(lens) => lens.follow().map(|follow| follow.target.as_str()),
            Self::Orbit(_) | Self::ThirdPersonFollow(_) => None,
        }
    }

    pub fn follow_2d_target_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Transform(TransformLens::Orthographic(lens)) => {
                lens.follow.as_mut().map(|follow| &mut follow.target)
            }
            _ => None,
        }
    }

    /// The objects a Transform camera's Path part names: the path, then
    /// its target.
    pub fn path_objects(&self) -> impl Iterator<Item = &str> {
        let path = match self {
            Self::Transform(lens) => lens.path(),
            Self::Orbit(_) | Self::ThirdPersonFollow(_) => None,
        };
        path.into_iter()
            .flat_map(|path| std::iter::once(path.object.as_str()).chain(path.target.as_deref()))
    }

    pub fn path_objects_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let path = match self {
            Self::Transform(lens) => lens.path_mut().as_mut(),
            Self::Orbit(_) | Self::ThirdPersonFollow(_) => None,
        };
        path.into_iter()
            .flat_map(|path| std::iter::once(&mut path.object).chain(path.target.as_mut()))
    }

    /// The box the camera's position is held inside in Play, if any.
    pub fn confine(&self) -> Option<&crate::camera_confine::CameraConfine> {
        match self {
            Self::Transform(TransformLens::Perspective(lens)) => lens.confine.as_deref(),
            Self::Transform(TransformLens::Orthographic(lens)) => lens.confine.as_deref(),
            Self::Orbit(view) => view.confine.as_deref(),
            Self::ThirdPersonFollow(view) => view.confine.as_deref(),
        }
    }

    pub fn confine_mut(&mut self) -> &mut Option<Box<crate::camera_confine::CameraConfine>> {
        match self {
            Self::Transform(TransformLens::Perspective(lens)) => &mut lens.confine,
            Self::Transform(TransformLens::Orthographic(lens)) => &mut lens.confine,
            Self::Orbit(view) => &mut view.confine,
            Self::ThirdPersonFollow(view) => &mut view.confine,
        }
    }

    /// The object whose box holds the camera, if any.
    pub fn confine_object(&self) -> Option<&str> {
        self.confine().map(|confine| confine.object.as_str())
    }

    pub fn confine_object_mut(&mut self) -> Option<&mut String> {
        self.confine_mut()
            .as_mut()
            .map(|confine| &mut confine.object)
    }

    /// Clears a 2D follow; the camera stays where it was authored.
    pub fn clear_follow_2d(&mut self) {
        if let Self::Transform(TransformLens::Orthographic(lens)) = self {
            lens.follow = None;
        }
    }

    pub fn validate_settings(&self) -> Result<(), SceneError> {
        match self {
            Self::Orbit(view) => view.validate_settings(),
            Self::ThirdPersonFollow(view) => view.validate_settings(),
            Self::Transform(TransformLens::Perspective(lens)) => {
                let valid = (10. ..=120.).contains(&lens.vertical_fov_degrees)
                    && lens
                        .aspect_ratio
                        .is_none_or(|ratio| (0.01..=100.0).contains(&ratio))
                    && lens.clip.is_none_or(|clip| {
                        clip.near.is_finite()
                            && clip.near > 0.
                            && clip
                                .far
                                .is_none_or(|far| far.is_finite() && far > clip.near)
                            && clip.near <= f32::MAX / 4.
                            && clip.far.is_none_or(|far| {
                                let near = f64::from(clip.near);
                                let far = f64::from(far);
                                (2. * near * far / (far - near)) <= f64::from(f32::MAX)
                            })
                    });
                if valid {
                    Ok(())
                } else {
                    Err(SceneError::Invalid(
                        "Transform Perspective requires FOV 10..120 degrees, optional aspect 0.01..100, and positive ordered clip planes.".into(),
                    ))
                }
            }
            Self::Transform(TransformLens::Orthographic(lens)) => {
                let near = f64::from(lens.clip.near);
                let far = f64::from(lens.clip.far);
                let span = far - near;
                if (0.01..=10_000.).contains(&lens.vertical_size)
                    && lens
                        .aspect_ratio
                        .is_none_or(|ratio| (0.01..=100.).contains(&ratio))
                    && near > 0.
                    && near.is_finite()
                    && far.is_finite()
                    && far > near
                    // The GL overlay maps depth to [-1, 1], so its depth
                    // coefficients bound the corresponding Vulkan ones.
                    && ((2. / span) as f32).is_finite()
                    && (((far + near) / span) as f32).is_finite()
                {
                    Ok(())
                } else {
                    Err(SceneError::Invalid("Transform Orthographic requires Vertical Size 0.01..10000, optional aspect 0.01..100, and finite positive ordered clip planes with enough separation for rendering.".into()))
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraSelectionReason {
    OnlyEnabled,
    HighestPriority,
    PreferredTie,
    HierarchyTie,
    /// A Camera Area holding its target shows this camera over every
    /// priority while the game runs.
    CameraArea,
}

#[derive(Clone, Copy)]
pub struct CameraSelection<'a> {
    pub owner: usize,
    pub component: &'a ComponentInstance,
    pub view: &'a CameraView,
    pub priority: i32,
    pub reason: CameraSelectionReason,
}

impl ComponentScene {
    /// The lighting bake's Texels per Metre, or its default.
    pub fn texels_per_metre(&self) -> u32 {
        self.lightmap_texels_per_metre
            .unwrap_or(crate::baked_lighting::DEFAULT_TEXELS_PER_METRE)
    }

    /// Return the designated Camera's owner index, component and authored settings.
    pub fn designated_camera(&self) -> Option<(usize, &ComponentInstance, &CameraView)> {
        let id = self.gameplay_camera.as_deref()?;
        self.objects.iter().enumerate().find_map(|(index, object)| {
            object
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Camera { view, .. } if component.id == id => {
                        Some((index, component, view))
                    }
                    _ => None,
                })
        })
    }

    pub fn effective_camera(&self, hierarchy: &ObjectHierarchy) -> Option<(usize, &CameraView)> {
        self.camera_selection(hierarchy)
            .map(|camera| (camera.owner, camera.view))
    }

    /// The selection with `raised` shown over every priority, as a Camera
    /// Area does, when it names an enabled gameplay camera; otherwise the
    /// choice by priority.
    pub fn camera_selection_raised(
        &self,
        hierarchy: &ObjectHierarchy,
        raised: Option<&str>,
    ) -> Option<CameraSelection<'_>> {
        let raised = raised.and_then(|id| {
            self.objects
                .iter()
                .enumerate()
                .filter(|(owner, _)| hierarchy.effectively_enabled[*owner])
                .flat_map(|(owner, object)| {
                    object
                        .components
                        .iter()
                        .map(move |component| (owner, component))
                })
                .find_map(|(owner, component)| match &component.kind {
                    Component::Camera {
                        view,
                        priority,
                        output,
                        ..
                    } if component.id == id
                        && component.enabled
                        && CameraOutput::is_primary(output.as_ref()) =>
                    {
                        Some(CameraSelection {
                            owner,
                            component,
                            view,
                            priority: *priority,
                            reason: CameraSelectionReason::CameraArea,
                        })
                    }
                    _ => None,
                })
        });
        raised.or_else(|| self.camera_selection(hierarchy))
    }

    pub fn camera_selection(&self, hierarchy: &ObjectHierarchy) -> Option<CameraSelection<'_>> {
        let mut selected: Option<CameraSelection<'_>> = None;
        let mut enabled = 0;
        let mut tied = false;
        for (owner, object) in self.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] {
                continue;
            }
            for component in &object.components {
                let Component::Camera {
                    view,
                    priority,
                    output,
                    ..
                } = &component.kind
                else {
                    continue;
                };
                if !component.enabled || !CameraOutput::is_primary(output.as_ref()) {
                    continue;
                }
                enabled += 1;
                let preferred = self.gameplay_camera.as_deref() == Some(component.id.as_str());
                if let Some(current) = selected {
                    match priority.cmp(&current.priority) {
                        std::cmp::Ordering::Less => continue,
                        std::cmp::Ordering::Greater => tied = false,
                        std::cmp::Ordering::Equal => {
                            tied = true;
                            let current_preferred = self.gameplay_camera.as_deref()
                                == Some(current.component.id.as_str());
                            if !preferred
                                && (current_preferred || !hierarchy.precedes(owner, current.owner))
                            {
                                continue;
                            }
                        }
                    }
                }
                selected = Some(CameraSelection {
                    owner,
                    component,
                    view,
                    priority: *priority,
                    reason: CameraSelectionReason::HighestPriority,
                });
            }
        }
        selected.map(|mut camera| {
            camera.reason = if enabled == 1 {
                CameraSelectionReason::OnlyEnabled
            } else if tied && self.gameplay_camera.as_deref() == Some(camera.component.id.as_str())
            {
                CameraSelectionReason::PreferredTie
            } else if tied {
                CameraSelectionReason::HierarchyTie
            } else {
                CameraSelectionReason::HighestPriority
            };
            camera
        })
    }

    /// Whether scenes join this one without a script asking: those open
    /// beside it in the editor, or its World Parts'.
    pub fn brings_scenes(&self) -> bool {
        !self.open_parts.is_empty()
            || self
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .any(|component| matches!(component.kind, Component::WorldPart(_)))
    }

    pub fn validate(&self) -> Result<ObjectHierarchy, SceneError> {
        validate_id(&self.id)?;
        if let Some(source) = &self.screen_color {
            validate_screen_color_size(source)?;
        }
        let hierarchy = ObjectHierarchy::build(&self.objects)?;
        let mut has_camera_outputs = false;
        for (id, material) in &self.materials {
            has_camera_outputs |= material.base_color_render_texture.is_some();
            validate_id(id)?;
            material.validate()?;
        }
        self.display.validate()?;
        if let Some(sky) = &self.sky {
            sky.validate()?;
        }
        if let Some(image) = &self.sky_image {
            image.validate()?;
        }
        if let Some(fog) = &self.fog {
            fog.validate()?;
        }
        if let Some(post) = &self.post_process {
            post.validate()?;
        }
        if let Some(ambient) = &self.ambient {
            ambient.validate()?;
        }
        for (id, source) in &self.sources {
            validate_id(id)?;
            source.validate()?;
        }
        for (id, file) in &self.script_files {
            validate_id(id)?;
            file.validate()?;
            if self.sources.contains_key(id) {
                return Err(SceneError::Invalid(format!(
                    "duplicate script source ID: {id}"
                )));
            }
        }
        if !self.script_files.is_empty()
            && self.sources.len() + self.script_files.len() > MAX_SOURCES
        {
            return Err(SceneError::Invalid("script source limit exceeded".into()));
        }
        for (id, clip) in &self.animation_clips {
            validate_id(id)?;
            clip.validate()?;
        }
        for (path, file) in &self.script_modules {
            file.validate()?;
            if path != &file.path || !path.starts_with("Assets/") || !path.ends_with(".lua") {
                return Err(SceneError::Invalid(format!(
                    "invalid Lua module path: {path}"
                )));
            }
        }
        validate_action_map(&self.actions)?;
        self.hud.validate()?;
        crate::shadows::validate_shadow_distance(self.shadow_distance)?;
        if let Some(wind) = &self.wind {
            wind.validate()?;
        }
        if let Some(baked) = &self.baked_lighting {
            baked.validate()?;
        }
        crate::baked_lighting::validate_texels_per_metre(self.lightmap_texels_per_metre)?;
        if let Some(gravity) = self.gravity {
            if !gravity
                .iter()
                .all(|value| value.is_finite() && (-1_000.0..=1_000.0).contains(value))
            {
                return Err(SceneError::Invalid(
                    "scene gravity components must be finite in -1000..=1000".into(),
                ));
            }
        }
        let object_indices: HashMap<_, _> = self
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        self.folders.validate(&self.objects, &object_indices)?;
        prefab::validate_instances(self, &object_indices)?;
        crate::particles::validate_sub_emitters(&self.objects, &object_indices)?;
        for (id, prefab) in &self.runtime_prefabs {
            validate_id(id)?;
            prefab.validate()?;
        }
        let mut ids = HashSet::new();
        let mut driven = HashSet::new();
        let mut baked_movements = HashMap::new();
        let mut gameplay_camera_found = self.gameplay_camera.is_none();
        let mut foliage_count = 0;
        for (owner, object) in self.objects.iter().enumerate() {
            let canvas_allowed = !object
                .components
                .iter()
                .any(|component| matches!(component.kind, Component::UiCanvas(_)))
                || crate::game_ui::canvas_allowed(&self.objects, &hierarchy.parents, owner);
            crate::game_ui::validate_ui(&object.components, canvas_allowed)?;
            crate::navigation::validate_nav_agents(&object.id, &object.components)?;
            crate::ai_controller::validate_owner(&object.id, &object.components)?;
            crate::behavior_tree::validate_owner(&object.id, &object.components)?;
            crate::net_sync::validate_net_sync(&object.id, &object.components)?;
            crate::water::validate_water(&object.id, &object.components)?;
            crate::decal::validate_decal(&object.id, &object.components)?;
            crate::lens_flare::validate_owner(object)?;
            crate::light_2d::validate_owner(object)?;
            crate::two_bone_ik::validate_two_bone_ik(
                owner,
                &self.objects,
                &hierarchy.parents,
                &object_indices,
            )?;
            crate::look_at::validate_look_at(
                owner,
                &self.objects,
                &hierarchy.parents,
                &object_indices,
            )?;
            crate::vehicle::validate_vehicle(
                owner,
                &self.objects,
                &hierarchy.parents,
                &object_indices,
            )?;

            let mut rigid_body_count = 0usize;
            let mut cc_count = 0usize;
            let mut skin_count = 0usize;
            let mut has_foliage = false;
            for component in &object.components {
                validate_id(&component.id)?;
                if !ids.insert(component.id.as_str()) {
                    return Err(SceneError::Invalid(format!(
                        "duplicate component ID: {}",
                        component.id
                    )));
                }
                match &component.kind {
                    Component::AudioSource(source) => source.validate(&component.id)?,
                    Component::AudioListener | Component::KeepAcrossScenes => {}
                    Component::AudioReverbZone(zone) => zone.validate(&component.id)?,
                    Component::PostProcessVolume(volume) => volume.validate(&component.id)?,
                    Component::CameraArea(area) => area.validate(&component.id)?,
                    Component::ForceVolume(volume) => volume.validate(&component.id)?,
                    Component::WindZone(zone) => zone.validate(&component.id)?,
                    Component::Breakable(breakable) => breakable.validate(&component.id)?,
                    Component::AnimationPlayer(player) => player.validate(&component.id)?,
                    Component::Path(_) => {
                        crate::path::validate_owner(owner, &object.components, &hierarchy.parents)?
                    }
                    Component::PathMesh(settings) => {
                        settings.validate(&component.id)?;
                        crate::path_mesh::validate_owner(&object.components)?
                    }
                    Component::TargetGroup(_) => {
                        crate::target_group::validate_owner(owner, object, &hierarchy.parents)?
                    }
                    Component::WorldPart(part) => {
                        part.validate(&component.id)?;
                        crate::world_part::validate_owner(&object.id, &object.components)?
                    }
                    Component::ParticleSystem(system) => {
                        system.validate(&component.id)?;
                        if let Some(mesh) = &system.mesh {
                            self.validate_render_resources(
                                &component.id,
                                &mesh.geometry,
                                &mesh.material,
                            )?;
                        }
                    }
                    Component::SpriteRenderer(sprite) => sprite.validate(&component.id)?,
                    Component::NavLink(link) => link.validate(&component.id)?,
                    Component::NavArea(area) => area.validate(&component.id)?,
                    Component::NavObstacle(obstacle) => obstacle.validate(&component.id)?,
                    Component::Tilemap(tilemap) => tilemap.validate(&component.id)?,
                    Component::LineRenderer(line) => line.validate(&component.id)?,
                    Component::TrailRenderer(trail) => trail.validate(&component.id)?,
                    Component::UiCanvas(_)
                    | Component::UiRect(_)
                    | Component::UiText(_)
                    | Component::UiButton(_)
                    | Component::UiSlider(_)
                    | Component::UiToggle(_)
                    | Component::UiDropdown(_)
                    | Component::UiInputField(_)
                    | Component::UiLayout(_)
                    | Component::UiOnScreenControl(_)
                    | Component::NavAgent(_)
                    | Component::AiController(_)
                    | Component::BehaviorTree(_)
                    | Component::NetSync(_)
                    | Component::Water(_)
                    | Component::Decal(_)
                    | Component::LensFlare(_)
                    | Component::Light2d(_)
                    | Component::TwoBoneIk(_)
                    | Component::LookAt(_)
                    | Component::Vehicle(_)
                    | Component::UiImage(_) => {}
                    Component::ReflectionProbe(probe) => probe.validate()?,
                    Component::LightProbe(probe) => probe.validate()?,
                    Component::LightProbeVolume(volume) => volume.validate()?,
                    Component::Timeline(timeline) => timeline.validate(
                        &component.id,
                        &crate::timeline::SceneLookup {
                            scene: self,
                            indices: &object_indices,
                            parents: &hierarchy.parents,
                            owner,
                        },
                    )?,

                    Component::Foliage(foliage) => {
                        if has_foliage {
                            return Err(SceneError::Invalid(format!(
                                "Object {} can have one Foliage component.",
                                object.id
                            )));
                        }
                        has_foliage = true;
                        foliage.validate_settings()?;
                        self.validate_render_resources(
                            &component.id,
                            &foliage.geometry,
                            &foliage.material,
                        )?;
                        foliage_count += foliage.placements.len();
                        if foliage_count > crate::foliage::MAX_PLACEMENTS {
                            return Err(crate::foliage::limit_error());
                        }
                    }
                    Component::MeshRenderer {
                        geometry,
                        tint,
                        material,
                        lod_levels,
                        cross_fade: _,
                        shapes,
                        cast_shadows: _,
                        is_static: _,
                    } => {
                        if !tint.iter().all(|value| (0.0..=1.0).contains(value)) {
                            return Err(SceneError::Invalid(format!(
                                "invalid tint on component {}",
                                component.id
                            )));
                        }
                        self.validate_render_resources(&component.id, geometry, material)?;
                        MeshLodLevel::validate_levels(lod_levels)?;
                        shapes.validate()?;
                    }
                    Component::Script {
                        binding,
                        source_kind,
                        movement,
                    } => {
                        binding.validate()?;
                        let baked_file = source_kind.is_none()
                            && self.script_files.contains_key(&binding.source_id);
                        let file_backed = source_kind.is_some() || baked_file;
                        if baked_file
                            && baked_movements
                                .insert(binding.source_id.as_str(), *movement)
                                .is_some_and(|previous| previous != *movement)
                        {
                            return Err(SceneError::Invalid(format!(
                                "baked Lua source {} has conflicting movement modes",
                                binding.source_id
                            )));
                        }
                        if !file_backed && !movement.is_ordinary() {
                            return Err(SceneError::Invalid(format!(
                                "Kinematic Sphere mode requires a file-backed Object Lua script ({})",
                                component.id
                            )));
                        }
                        if file_backed
                            && (!matches!(binding.target, BindingTarget::Object(_))
                                || binding.properties.values().any(|property| {
                                    matches!(property, PropertyValue::SensorRef(_) if *movement != ScriptMovement::KinematicSphere)
                                })
                                || !binding.state_defaults.is_empty()
                                || !binding.commands.is_empty())
                        {
                            return Err(SceneError::Invalid(format!(
                                "file-backed script {} requires an object target, with sensor properties available in Kinematic Sphere mode",
                                component.id
                            )));
                        }
                        if !file_backed
                            && binding.properties.values().any(|property| {
                                matches!(property, crate::PropertyValue::SensorRef(_))
                            })
                            && !self.sources.get(&binding.source_id).is_some_and(|source| {
                                source.host_api_version == crate::KINEMATIC_HOST_API_VERSION
                            })
                        {
                            return Err(SceneError::Invalid(format!(
                                "Script {} requires Kinematic Sphere for sensor bindings",
                                component.id
                            )));
                        }
                        if binding.enabled != component.enabled
                            || binding
                                .scene_owner_id()
                                .is_some_and(|owner| owner != object.id)
                        {
                            return Err(SceneError::Invalid(format!(
                                "invalid owner or enabled state on script {}",
                                component.id
                            )));
                        }
                    }
                    Component::Camera {
                        view,
                        output,
                        post_processing,
                        ..
                    } => {
                        has_camera_outputs |= output.is_some();
                        view.validate_settings()?;
                        post_processing.validate(&component.id)?;
                        if view
                            .followed_target()
                            .is_some_and(|id| !object_indices.contains_key(id))
                        {
                            return Err(SceneError::Invalid(format!(
                                "camera {} references a missing follow target",
                                component.id
                            )));
                        }
                        if let Some(confine) = view.confine() {
                            confine.validate(&component.id)?;
                            if !object_indices.contains_key(confine.object.as_str()) {
                                return Err(SceneError::Invalid(format!(
                                    "Camera {} Confine To object {} is missing.",
                                    component.id, confine.object
                                )));
                            }
                        }
                        if let CameraView::Transform(lens) = view {
                            if let Some(look) = lens.look_at() {
                                look.validate(&component.id)?;
                                if let Some(fit) = &look.fit {
                                    if matches!(lens, TransformLens::Orthographic(_)) {
                                        return Err(SceneError::Invalid(format!(
                                            "Camera {} Look At fits a perspective view; use Follow's Fit Group.",
                                            component.id
                                        )));
                                    }
                                    fit.validate(&component.id, crate::camera_fit::GroupFit::FOV)?;
                                }
                                if !object_indices.contains_key(look.target.as_str()) {
                                    return Err(SceneError::Invalid(format!(
                                        "Camera {} Look At target {} is missing.",
                                        component.id, look.target
                                    )));
                                }
                            }
                            if let Some(path) = lens.path() {
                                // A missing path or target is not refused:
                                // the camera holds still with one warning.
                                path.validate(&component.id)?;
                                if lens.follow().is_some() {
                                    return Err(SceneError::Invalid(format!(
                                        "Camera {} has a Path and Follow; choose one.",
                                        component.id
                                    )));
                                }
                            }
                            if let Some(follow) = lens.follow() {
                                follow.validate(&component.id)?;
                                if lens.look_at().is_some() {
                                    return Err(SceneError::Invalid(format!(
                                        "Camera {} has Look At and Follow; choose one.",
                                        component.id
                                    )));
                                }
                                if !object_indices.contains_key(follow.target.as_str()) {
                                    return Err(SceneError::Invalid(format!(
                                        "Camera {} Follow target {} is missing.",
                                        component.id, follow.target
                                    )));
                                }
                            }
                        }
                        if self.gameplay_camera.as_deref() == Some(&component.id) {
                            if !CameraOutput::is_primary(output.as_ref()) {
                                return Err(SceneError::Invalid(format!(
                                    "Camera {} has an auxiliary output and cannot be the gameplay Camera.", component.id
                                )));
                            }
                            gameplay_camera_found = true;
                        }
                    }
                    Component::Animator {
                        binding,
                        start_playback,
                        playback_speed,
                        state_machine,
                        root_motion,
                    } => {
                        if !valid_animator_playback_speed(*playback_speed) {
                            return Err(SceneError::Invalid(format!(
                                "Animator {} Playback Speed must be positive and finite.",
                                component.id
                            )));
                        }
                        if let AnimatorStart::OnButtonPress { action_id } = start_playback {
                            validate_id(action_id)?;
                        }
                        binding.validate_settings()?;
                        if let Some(sm) = state_machine {
                            sm.validate(&object.id)?;
                            sm.validate_mask_roots(&object.id, binding)?;
                        }
                        if let Some(root) = root_motion {
                            root.validate(&component.id, binding)?;
                            if let Some(target) = &root.target {
                                let mut at = Some(owner);
                                while at.is_some_and(|index| self.objects[index].id != *target) {
                                    at = at.and_then(|index| hierarchy.parents[index]);
                                }
                                if at.is_none() {
                                    return Err(SceneError::Invalid(format!(
                                        "Animator {} Root Motion target {target:?} must be its own object or one of that object's parents",
                                        component.id
                                    )));
                                }
                            }
                        }
                        for id in binding.targets.values() {
                            let mut ancestor = object_indices
                                .get(id.as_str())
                                .and_then(|&index| hierarchy.parents[index]);
                            while let Some(index) = ancestor {
                                if index == owner {
                                    break;
                                }
                                ancestor = hierarchy.parents[index];
                            }
                            if ancestor.is_none() || !driven.insert(id.as_str()) {
                                return Err(SceneError::Invalid(format!(
                                    "animation target {id} must be a descendant driven by only one animation"
                                )));
                            }
                        }
                    }
                    Component::Light {
                        color,
                        intensity,
                        kind,
                        affects_layers,
                        cookie,
                        light_shafts,
                    } => Light {
                        name: None,
                        transform: Transform::default(),
                        enabled: component.enabled,
                        color: *color,
                        intensity: *intensity,
                        kind: kind.clone(),
                        affects_layers: *affects_layers,
                        cookie: cookie.clone(),
                        light_shafts: *light_shafts,
                    }
                    .validate()?,
                    Component::Collider {
                        role,
                        offset,
                        shape,
                        friction,
                        bounciness,
                        material,
                        ..
                    } => {
                        Collider {
                            enabled: component.enabled,
                            role: *role,
                            offset: *offset,
                            shape: *shape,
                        }
                        .validate()?;
                        crate::collider::validate_collider_material(*friction, *bounciness)?;
                        if material.as_deref().is_some_and(|id| {
                            id.trim().is_empty()
                                || id.len() > 256
                                || id.chars().any(char::is_control)
                        }) {
                            return Err(SceneError::Invalid(format!(
                                "collider {} needs a Physics Material asset ID or none",
                                component.id
                            )));
                        }
                    }
                    Component::RigidBody {
                        body_type: _,
                        mass,
                        linear_damping,
                        angular_damping,
                        gravity_scale,
                        lock_translation: _,
                        lock_rotation: _,
                        ccd: _,
                        wind,
                    } => {
                        rigid_body_count += 1;
                        if rigid_body_count > 1 {
                            return Err(SceneError::Invalid(format!(
                                "object {} cannot have more than one RigidBody component",
                                object.id
                            )));
                        }
                        if cc_count > 0 {
                            return Err(SceneError::Invalid(format!(
                                "object {} cannot combine RigidBody and CharacterController components",
                                object.id
                            )));
                        }
                        validate_rigid_body_fields(
                            &component.id,
                            *mass,
                            *linear_damping,
                            *angular_damping,
                            *gravity_scale,
                        )?;
                        if !crate::wind_zone::AMOUNT.contains(wind) {
                            return Err(SceneError::Invalid(format!(
                                "RigidBody {} wind must be finite in 0..=100",
                                component.id
                            )));
                        }
                    }
                    Component::Joint {
                        kind,
                        connected_body,
                        anchor,
                        connected_anchor,
                        axis,
                        limits,
                        rest_length,
                        stiffness,
                        damping,
                        collide_connected: _,
                        motor,
                        break_force,
                        break_torque,
                    } => {
                        if let Some(motor) = motor {
                            motor.validate(&component.id, *kind)?;
                        }
                        crate::breakable::validate_joint_limits(
                            &component.id,
                            *break_force,
                            *break_torque,
                        )?;
                        if let Some(target) = connected_body {
                            validate_id(target)?;
                            if target == &object.id {
                                return Err(SceneError::Invalid(format!(
                                    "Joint {} cannot connect {} to itself",
                                    component.id, object.id
                                )));
                            }
                            if !object_indices.contains_key(target.as_str()) {
                                return Err(SceneError::Invalid(format!(
                                    "Joint {} references missing connected_body {target}",
                                    component.id
                                )));
                            }
                        }
                        validate_joint_fields(
                            &component.id,
                            *anchor,
                            *connected_anchor,
                            *axis,
                            *limits,
                            *rest_length,
                            *stiffness,
                            *damping,
                        )?;
                    }
                    Component::CharacterController {
                        radius,
                        height,
                        offset,
                        slope_limit_degrees,
                        step_height,
                        skin_width,
                        snap_to_ground,
                    } => {
                        cc_count += 1;
                        if cc_count > 1 {
                            return Err(SceneError::Invalid(format!(
                                "object {} cannot have more than one CharacterController component",
                                object.id
                            )));
                        }
                        if rigid_body_count > 0 {
                            return Err(SceneError::Invalid(format!(
                                "object {} cannot combine RigidBody and CharacterController components",
                                object.id
                            )));
                        }
                        validate_character_controller_fields(
                            &component.id,
                            *radius,
                            *height,
                            *offset,
                            *slope_limit_degrees,
                            *step_height,
                            *skin_width,
                            *snap_to_ground,
                        )?;
                    }
                    Component::Skin {
                        joints,
                        inverse_bind_matrices,
                    } => {
                        skin_count += 1;
                        if skin_count > 1 {
                            return Err(SceneError::Invalid(format!(
                                "object {} cannot have more than one Skin component",
                                object.id
                            )));
                        }
                        if joints.is_empty() || joints.len() > MAX_SKIN_JOINTS {
                            return Err(SceneError::Invalid(format!(
                                "Skin {} must reference between 1 and {MAX_SKIN_JOINTS} joints",
                                component.id
                            )));
                        }
                        if inverse_bind_matrices.len() != joints.len() {
                            return Err(SceneError::Invalid(format!(
                                "Skin {} inverse_bind_matrices length ({}) does not match joints length ({})",
                                component.id,
                                inverse_bind_matrices.len(),
                                joints.len()
                            )));
                        }
                        for joint in joints {
                            validate_id(joint)?;
                            if !object_indices.contains_key(joint.as_str()) {
                                return Err(SceneError::Invalid(format!(
                                    "Skin {} references missing joint {joint}",
                                    component.id
                                )));
                            }
                        }
                        for (joint_index, matrix) in inverse_bind_matrices.iter().enumerate() {
                            if !matrix.iter().all(|value| value.is_finite()) {
                                return Err(SceneError::Invalid(format!(
                                    "Skin {} inverse_bind_matrices[{joint_index}] contains non-finite values",
                                    component.id
                                )));
                            }
                        }
                    }
                }
            }
        }
        if !gameplay_camera_found {
            return Err(SceneError::Invalid(
                "gameplay camera must reference a Camera component".into(),
            ));
        }
        if has_camera_outputs {
            crate::camera_output::ordered_outputs(self, &object_indices)?;
        }
        self.validate_camera_areas(&object_indices)?;
        Ok(hierarchy)
    }

    /// A Camera Area names a Camera that can be the gameplay camera, and a
    /// target object that exists.
    fn validate_camera_areas(&self, objects: &HashMap<&str, usize>) -> Result<(), SceneError> {
        let components = || self.objects.iter().flat_map(|object| &object.components);
        for component in components() {
            let Component::CameraArea(area) = &component.kind else {
                continue;
            };
            if let Some(camera) = &area.camera {
                let output = components().find_map(|other| match &other.kind {
                    Component::Camera { output, .. } if &other.id == camera => Some(output),
                    _ => None,
                });
                match output {
                    None => {
                        return Err(SceneError::Invalid(format!(
                            "Camera Area {} camera {camera} is missing.",
                            component.id
                        )))
                    }
                    Some(output) if !CameraOutput::is_primary(output.as_ref()) => {
                        return Err(SceneError::Invalid(format!(
                            "Camera Area {} camera {camera} has an auxiliary output; choose a gameplay camera.",
                            component.id
                        )))
                    }
                    Some(_) => {}
                }
            }
            if let Some(target) = &area.target {
                if !objects.contains_key(target.as_str()) {
                    return Err(SceneError::Invalid(format!(
                        "Camera Area {} target {target} is missing.",
                        component.id
                    )));
                }
            }
        }
        Ok(())
    }

    fn validate_render_resources(
        &self,
        component: &str,
        geometry: &Geometry,
        material: &Option<String>,
    ) -> Result<(), SceneError> {
        geometry.validate()?;
        if let Some(id) = material {
            if !self.materials.contains_key(id) {
                return Err(SceneError::Invalid(format!(
                    "component {component} references missing material {id}"
                )));
            }
        }
        Ok(())
    }

    /// The look a scene the editor creates starts with: a daylight sky that
    /// lights it, Surface HDR and neutral tone mapping. Scene Display can
    /// change all of it. Scenes that already exist are never given this.
    pub fn apply_new_scene_look(&mut self) {
        self.display = DisplayProfile::SurfaceHdr {
            exposure_stops: 0.0,
        };
        self.sky = Some(Sky::daylight());
        self.post_process = Some(PostProcess::default());
    }

    /// Convert a supported legacy session in memory. The caller retains the
    /// original document and decides where to publish the converted scene.
    pub fn from_legacy(session: &Session) -> Result<Self, SceneError> {
        let scene = session.scene();
        let authoring = session.authoring();
        let parent = |id: &str| scene.hierarchy.parents.get(id).cloned();
        let mut objects = Vec::with_capacity(
            scene.objects.len() + scene.hierarchy.groups.len() + scene.lighting.light_count(),
        );
        let mut ids: HashSet<String> = authoring.bindings.keys().cloned().collect();
        let mut component_id = |owner: &str, role: &str| {
            // Legacy IDs may already occupy the whole ID budget.
            let stem = &owner[..owner.len().min(100)];
            let base = format!("{stem}_{role}");
            if ids.insert(base.clone()) {
                return base;
            }
            for suffix in 1.. {
                let id = format!("{base}_{suffix}");
                if ids.insert(id.clone()) {
                    return id;
                }
            }
            unreachable!()
        };
        for object in &scene.objects {
            let geometry = match (&object.mesh, object.primitive) {
                (Some(asset), _) => Geometry::Imported {
                    asset: asset.clone(),
                },
                (None, Some(shape)) => Geometry::Primitive { shape },
                (None, None) => Geometry::Cube,
            };
            let mut components = vec![ComponentInstance {
                id: component_id(&object.id, "mesh"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry,
                    tint: object.color,
                    material: object.material.clone(),
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }];
            if let Some(collider) = object.collider {
                components.push(ComponentInstance {
                    id: component_id(&object.id, "collider"),
                    enabled: collider.enabled,
                    kind: Component::Collider {
                        role: collider.role,
                        offset: collider.offset,
                        shape: collider.shape,
                        friction: crate::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                });
            }
            objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: object.id.clone(),
                name: object.name.clone().unwrap_or_else(|| object.id.clone()),
                enabled: true,
                parent: parent(&object.id),
                transform: object.transform.clone(),
                components,
            });
        }
        for (id, group) in &scene.hierarchy.groups {
            objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.clone(),
                name: group.name.clone().unwrap_or_else(|| id.clone()),
                enabled: true,
                parent: parent(id),
                transform: group.transform.clone(),
                components: Vec::new(),
            });
        }
        let ambient = match &scene.lighting {
            Lighting::Legacy => None,
            Lighting::Authored { ambient, lights } => {
                objects.extend(lights.iter().map(|(id, light)| ObjectNode {
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    id: id.clone(),
                    name: light.display_name(id).into(),
                    enabled: true,
                    parent: parent(id),
                    transform: light.transform.clone(),
                    components: vec![ComponentInstance {
                        id: component_id(id, "light"),
                        enabled: light.enabled,
                        kind: Component::Light {
                            color: light.color,
                            intensity: light.intensity,
                            kind: light.kind.clone(),
                            affects_layers: light.affects_layers,
                            cookie: light.cookie.clone(),
                            light_shafts: light.light_shafts,
                        },
                    }],
                }));
                Some(ambient.clone())
            }
        };
        let application = if authoring
            .bindings
            .values()
            .any(|binding| binding.target == BindingTarget::Application)
        {
            let id = available_object_id(&objects, "application");
            let index = objects.len();
            objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id,
                name: "Application".into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: Vec::new(),
            });
            Some(index)
        } else {
            None
        };
        let indices: HashMap<_, _> = objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        for (id, binding) in &authoring.bindings {
            let index = match binding.scene_owner_id() {
                Some(owner) => *indices.get(owner).ok_or_else(|| {
                    SceneError::Invalid(format!("script {id} has missing owner {owner}"))
                })?,
                None => application
                    .ok_or_else(|| SceneError::Invalid("missing Application object".into()))?,
            };
            objects[index].components.push(ComponentInstance {
                id: id.clone(),
                enabled: binding.enabled,
                kind: Component::Script {
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                    binding: binding.clone(),
                },
            });
        }
        for (owner, binding) in &scene.animations {
            let index = *indices.get(owner).ok_or_else(|| {
                SceneError::Invalid(format!("animation has missing owner {owner}"))
            })?;
            objects[index].components.push(ComponentInstance {
                id: component_id(owner, "animator"),
                enabled: true,
                kind: Component::Animator {
                    playback_speed: 1.0,
                    start_playback: Default::default(),
                    binding: binding.clone(),
                    state_machine: None,
                    root_motion: None,
                },
            });
        }
        let gameplay_camera = scene.player_view.as_ref().map(|view| {
            let id = available_object_id(&objects, "gameplay_camera");
            let camera = component_id(&id, "camera");
            objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id,
                name: "Gameplay Camera".into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: camera.clone(),
                    enabled: true,
                    kind: Component::Camera {
                        priority: 0,
                        output: None,
                        view: view.clone().into(),
                        post_processing: Default::default(),
                        hidden_layers: 0,
                    },
                }],
            });
            camera
        });
        let converted = Self {
            id: scene.id.clone(),
            objects,
            folders: SceneFolders::default(),
            prefabs: BTreeMap::new(),
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials: scene.materials.clone(),
            display: scene.display,
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: scene.screen_color.clone(),
            ambient,
            sources: authoring.sources.clone(),
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            actions: authoring.actions.clone(),
            hud: authoring.hud.clone(),
            gameplay_camera,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
        };
        converted.validate()?;
        Ok(converted)
    }

    /// Resolve indexed world matrices in parent-first order without recursion.
    pub fn world_matrices(&self) -> Result<Vec<DMat4>, SceneError> {
        let hierarchy = ObjectHierarchy::build(&self.objects)?;
        self.world_matrices_in(&hierarchy)
    }

    /// Reuse the hierarchy already validated by the projection caller.
    pub fn world_matrices_in(&self, hierarchy: &ObjectHierarchy) -> Result<Vec<DMat4>, SceneError> {
        let mut world = vec![DMat4::IDENTITY; self.objects.len()];
        for &index in &hierarchy.order {
            let local = self.objects[index].transform.affine_matrix();
            let matrix = hierarchy.parents[index].map_or(local, |parent| world[parent] * local);
            if !matrix.is_finite() {
                return Err(SceneError::Invalid(format!(
                    "world transform overflow on {}",
                    self.objects[index].id
                )));
            }
            world[index] = matrix;
        }
        Ok(world)
    }

    /// Collect all WAV sound asset IDs referenced by Audio Sources and Script bindings.
    pub fn sound_asset_references(&self) -> SoundAssetReferences {
        let mut refs = self.object_sound_references();
        for prefab in self.runtime_prefabs.values() {
            let nested = prefab.scene().sound_asset_references();
            refs.uses_sound |= nested.uses_sound;
            refs.assets.extend(nested.assets);
        }
        refs
    }

    /// The same of the scene's own objects, without what is baked in it.
    pub fn object_sound_references(&self) -> SoundAssetReferences {
        let mut refs = SoundAssetReferences::default();
        for component in self.objects.iter().flat_map(|object| &object.components) {
            if let Component::AudioSource(source) = &component.kind {
                refs.uses_sound |= source.clip.is_some();
                refs.assets.extend(source.clip_ids().map(str::to_owned));
            }
            let Component::Script { binding, .. } = &component.kind else {
                continue;
            };
            for property in binding.properties.values() {
                if let PropertyValue::SoundRef(sound) = property {
                    refs.uses_sound = true;
                    if let Some(id) = &sound.asset_id {
                        refs.assets.insert(id.clone());
                    }
                }
            }
        }
        refs
    }

    /// Clip IDs required by active Animator components on effectively-enabled
    /// objects, and by the clips of active Timelines there, their Timeline
    /// files' among them once embedded.
    pub fn active_animation_clip_ids(&self, hierarchy: &ObjectHierarchy) -> BTreeSet<&str> {
        let mut clips = BTreeSet::new();
        for component in self
            .objects
            .iter()
            .enumerate()
            .filter(|(index, _)| hierarchy.effectively_enabled[*index])
            .flat_map(|(_, object)| &object.components)
            .filter(|component| component.enabled)
        {
            if let Component::Animator {
                binding,
                state_machine,
                ..
            } = &component.kind
            {
                clips.insert(binding.clip.as_str());
                if let Some(sm) = state_machine {
                    clips.extend(sm.clip_ids());
                }
            }
            if let Component::Timeline(timeline) = &component.kind {
                clips.extend(crate::timeline_sequence::timeline_clip_ids(
                    timeline,
                    &self.timeline_sequences,
                ));
            }
        }
        clips
    }

    /// Clip IDs referenced by any Animator or Timeline component in the scene
    /// (including disabled ones).
    pub fn all_animation_clip_ids(&self) -> BTreeSet<&str> {
        let mut clips = self.object_animation_clip_ids();
        clips.extend(
            self.runtime_prefabs
                .values()
                .flat_map(|prefab| prefab.scene().all_animation_clip_ids()),
        );
        clips
    }

    /// The same of the scene's own objects, without what is baked in it.
    pub fn object_animation_clip_ids(&self) -> BTreeSet<&str> {
        let mut clips = BTreeSet::new();
        for component in self.objects.iter().flat_map(|object| &object.components) {
            if let Component::Animator {
                binding,
                state_machine,
                ..
            } = &component.kind
            {
                clips.insert(binding.clip.as_str());
                if let Some(sm) = state_machine {
                    clips.extend(sm.clip_ids());
                }
            }
            if let Component::Timeline(timeline) = &component.kind {
                clips.extend(crate::timeline_sequence::timeline_clip_ids(
                    timeline,
                    &self.timeline_sequences,
                ));
            }
        }
        clips
    }

    /// Resolve world affine matrices into a reusable flat buffer in parent-first order.
    pub fn resolve_world_matrices_into(
        &self,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        out: &mut Vec<DMat4>,
    ) -> Result<(), SceneError> {
        out.resize(local.len(), DMat4::IDENTITY);
        for &index in &hierarchy.order {
            let affine = local[index].affine_matrix();
            let matrix = hierarchy.parents[index].map_or(affine, |parent| out[parent] * affine);
            if !matrix.is_finite() {
                return Err(SceneError::Invalid(format!(
                    "world transform overflow on {}",
                    self.objects[index].id
                )));
            }
            out[index] = matrix;
        }
        Ok(())
    }

    /// Resolve composed world rotations into a reusable flat buffer in parent-first order.
    pub fn resolve_world_rotations_into(
        &self,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        out: &mut Vec<DQuat>,
    ) {
        out.resize(local.len(), DQuat::IDENTITY);
        for &index in &hierarchy.order {
            let [x, y, z] = local[index].rotation.map(f64::from);
            let local_rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x);
            out[index] = hierarchy.parents[index]
                .map_or(local_rotation, |parent| out[parent] * local_rotation);
        }
    }

    /// Resolve composed world matrices and rotations in a single pass, skipping trig on unrotated objects.
    pub fn resolve_world_matrices_and_rotations_into(
        &self,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        out_world: &mut Vec<DMat4>,
        out_rotations: &mut Vec<DQuat>,
    ) -> Result<(), SceneError> {
        out_world.resize(local.len(), DMat4::IDENTITY);
        out_rotations.resize(local.len(), DQuat::IDENTITY);
        for &index in &hierarchy.order {
            let pose = &local[index];
            let translation = glam::DVec3::from(pose.translation.map(f64::from));
            let unrotated = pose.rotation == [0.0; 3];
            let translation_only = unrotated && pose.scale == [1.0; 3];
            if translation_only && hierarchy.parents[index].is_none() && translation.is_finite() {
                out_world[index] = DMat4::from_translation(translation);
                out_rotations[index] = DQuat::IDENTITY;
                continue;
            }
            let local_rot = if unrotated {
                DQuat::IDENTITY
            } else {
                let [x, y, z] = pose.rotation.map(f64::from);
                DQuat::from_euler(EulerRot::ZYX, z, y, x)
            };
            let affine = if translation_only {
                DMat4::from_translation(translation)
            } else {
                DMat4::from_scale_rotation_translation(
                    glam::DVec3::from(pose.scale.map(f64::from)),
                    local_rot,
                    translation,
                )
            };
            let (matrix, world_rot) = match hierarchy.parents[index] {
                None => (affine, local_rot),
                Some(parent) => (
                    out_world[parent] * affine,
                    out_rotations[parent] * local_rot,
                ),
            };
            if !matrix.is_finite() {
                return Err(SceneError::Invalid(format!(
                    "world transform overflow on {}",
                    self.objects[index].id
                )));
            }
            out_world[index] = matrix;
            out_rotations[index] = world_rot;
        }
        Ok(())
    }

    /// Snapshot both stored sources and the runtime compatibility view of baked files.
    pub fn script_sources_snapshot(&self) -> BTreeMap<String, BehaviorSource> {
        let mut sources = self.sources.clone();
        if self.script_files.is_empty() {
            return sources;
        }
        for component in self.objects.iter().flat_map(|object| &object.components) {
            if let Component::Script {
                binding,
                source_kind: None,
                movement,
            } = &component.kind
            {
                if let Some(file) = self.script_files.get(&binding.source_id) {
                    sources
                        .entry(binding.source_id.clone())
                        .or_insert_with(|| file.compatibility_source(*movement));
                }
            }
        }
        sources
    }

    /// Build a runtime authoring view where script binding enabled states reflect object hierarchy.
    pub fn authoring_snapshot(&self, hierarchy: &ObjectHierarchy) -> crate::Authoring {
        let mut bindings = BTreeMap::new();
        for (index, object) in self.objects.iter().enumerate() {
            for component in &object.components {
                if let Component::Script { binding, .. } = &component.kind {
                    let mut entry = binding.clone();
                    entry.enabled = binding.enabled
                        && component.enabled
                        && hierarchy.effectively_enabled[index];
                    bindings.insert(component.id.clone(), entry);
                }
            }
        }
        crate::Authoring {
            sources: self.script_sources_snapshot(),
            bindings,
            actions: self.actions.clone(),
            hud: self.hud.clone(),
        }
    }

    /// Project-authored Lua IDs are independent of embedded source IDs.
    pub fn script_asset_ids(&self) -> BTreeSet<&str> {
        self.objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script {
                    binding,
                    source_kind: Some(_),
                    ..
                } => Some(binding.source_id.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Replace file references on a detached runtime/build copy. The caller
    /// establishes authority for every distinct accepted source before binding.
    pub fn bake_script_assets(
        &mut self,
        sources: BTreeMap<String, ScriptFile>,
    ) -> Result<(), SceneError> {
        self.bake_script_assets_with_keys(sources).map(drop)
    }

    /// The baked source IDs for each authored asset and movement mode.
    pub fn bake_script_assets_with_keys(
        &mut self,
        mut sources: BTreeMap<String, ScriptFile>,
    ) -> Result<BTreeMap<String, BTreeMap<ScriptMovement, String>>, SceneError> {
        let required = self.script_asset_ids();
        if let Some(id) = required.iter().find(|id| !sources.contains_key(**id)) {
            return Err(SceneError::Invalid(format!(
                "Lua asset {id} is unavailable"
            )));
        }
        if sources.len() != required.len() {
            return Err(SceneError::Invalid(
                "Lua assets do not match the script references".into(),
            ));
        }
        if sources.is_empty() {
            return Ok(BTreeMap::new());
        }
        let variants: BTreeSet<_> = self
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script {
                    binding,
                    source_kind: Some(_),
                    movement,
                } => Some((binding.source_id.clone(), *movement)),
                _ => None,
            })
            .collect();
        if self
            .sources
            .len()
            .saturating_add(self.script_files.len())
            .saturating_add(variants.len())
            > MAX_SOURCES
        {
            return Err(SceneError::Invalid("script source limit exceeded".into()));
        }
        drop(required);
        let reserved: HashSet<_> = self
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::Script {
                    binding,
                    source_kind: None,
                    ..
                } => Some(binding.source_id.as_str()),
                _ => None,
            })
            .collect();
        for (id, source) in &sources {
            source.validate()?;
            if id != &source.asset_id {
                return Err(SceneError::Invalid(format!(
                    "Lua asset {id} has mismatched provenance"
                )));
            }
        }
        let mut keys = BTreeMap::new();
        let mut index = 1;
        let mut variants = variants.into_iter().peekable();
        while let Some((asset, movement)) = variants.next() {
            let source = if variants.peek().is_some_and(|(next, _)| next == &asset) {
                sources[&asset].clone()
            } else {
                sources.remove(&asset).expect("verified asset source")
            };
            let key = loop {
                let candidate = format!("file-lua-{index}");
                index += 1;
                if !self.sources.contains_key(&candidate)
                    && !self.script_files.contains_key(&candidate)
                    && !reserved.contains(candidate.as_str())
                {
                    break candidate;
                }
            };
            self.script_files.insert(key.clone(), source);
            keys.entry(asset)
                .or_insert_with(BTreeMap::new)
                .insert(movement, key);
        }
        for component in self
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Script {
                binding,
                source_kind,
                movement,
            } = &mut component.kind
            {
                if source_kind.is_some() {
                    binding.source_id = keys[&binding.source_id][movement].clone();
                    *source_kind = None;
                }
            }
        }
        Ok(keys)
    }

    /// The eye uses the full affine position. Compose authored rotations
    /// separately so scale and shear never change the lens orientation.
    pub fn transform_camera_pose(
        &self,
        index: usize,
        hierarchy: &ObjectHierarchy,
        world: &[DMat4],
        lens: &TransformLens,
    ) -> Result<TransformCameraPose, SceneError> {
        let rotation = self.world_rotation(index, &hierarchy.parents);
        // Look At aims at once here; Play adds the damping.
        let aimed = lens.look_at().and_then(|look| {
            let target = self
                .objects
                .iter()
                .position(|object| object.id == look.target)?;
            let point = look.aim_point(
                world[target].w_axis.truncate(),
                self.world_rotation(target, &hierarchy.parents),
            );
            crate::camera_look_at::aim(world[index].w_axis.truncate(), point, rotation)
        });
        // A 2D follow is centred on its target at once here; Play adds the
        // dead zone, damping and look-ahead.
        let placed = match lens {
            TransformLens::Orthographic(ortho) => ortho
                .follow
                .as_ref()
                .and_then(|follow| {
                    let target = self
                        .objects
                        .iter()
                        .position(|object| object.id == follow.target)?;
                    Some(crate::camera_follow_2d::stopped_placement(
                        ortho,
                        follow,
                        world[index],
                        rotation,
                        world[target].w_axis.truncate(),
                    ))
                })
                .unwrap_or(world[index]),
            TransformLens::Perspective(_) => world[index],
        };
        if let Some((eye, along)) = self.stopped_path_pose(lens, hierarchy, world, rotation) {
            let mut placed = placed;
            placed.w_axis = eye.extend(1.0);
            let aimed = lens.look_at().and_then(|look| {
                let target = self
                    .objects
                    .iter()
                    .position(|object| object.id == look.target)?;
                let point = look.aim_point(
                    world[target].w_axis.truncate(),
                    self.world_rotation(target, &hierarchy.parents),
                );
                crate::camera_look_at::aim(eye, point, along)
            });
            return lens.resolve_pose(placed, aimed.unwrap_or(along));
        }
        lens.resolve_pose(placed, aimed.unwrap_or(rotation))
    }

    /// Where a camera on a Path is outside Play, and its rotation facing
    /// along the path: at the place nearest its target, or at Position.
    /// `None` without a Path part or with a path too short to ride.
    fn stopped_path_pose(
        &self,
        lens: &TransformLens,
        hierarchy: &ObjectHierarchy,
        world: &[DMat4],
        rotation: glam::DQuat,
    ) -> Option<(glam::DVec3, glam::DQuat)> {
        let settings = lens.path()?;
        let index_of = |id: &str| self.objects.iter().position(|object| object.id == id);
        let owner = index_of(&settings.object)?;
        let path =
            self.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Path(path) if component.enabled => Some(*path),
                    _ => None,
                })?;
        let points: Vec<_> =
            crate::path::point_indices(owner, &hierarchy.parents, &hierarchy.effectively_enabled)
                .into_iter()
                .map(|index| world[index].w_axis.truncate())
                .collect();
        let table = crate::path::PathTable::build(&points, path)?;
        let target = settings
            .target
            .as_deref()
            .and_then(index_of)
            .map(|index| world[index].w_axis.truncate());
        let track = settings.stopped(&table, target, settings.position);
        Some(crate::camera_path::pose_at(
            &table,
            track.distance,
            rotation,
        ))
    }

    /// Resolve a camera without a running physics world, including stopped Game
    /// and the selected-camera preview.
    pub fn camera_view_pose(
        &self,
        owner: usize,
        hierarchy: &ObjectHierarchy,
        world: &[DMat4],
        view: &CameraView,
    ) -> Result<TransformCameraPose, SceneError> {
        let target = view
            .followed_target()
            .and_then(|id| self.objects.iter().position(|object| object.id == id));
        match view {
            CameraView::Transform(lens) => {
                self.transform_camera_pose(owner, hierarchy, world, lens)
            }
            CameraView::Orbit(orbit) => orbit
                .resolve_world_anchor(target.map(|index| world[index].w_axis.truncate().to_array()))
                .map(crate::draw_frame::orbit_pose),
            CameraView::ThirdPersonFollow(view) => {
                let index = target.ok_or_else(|| {
                    SceneError::Invalid("Third Person Follow target is missing.".into())
                })?;
                let arm =
                    view.resolve_arm(world[index], self.world_rotation(index, &hierarchy.parents))?;
                arm.pose(arm.distance, None)
            }
        }
    }

    /// Compose rotations from the authored hierarchy independently of scale.
    pub fn world_rotation(&self, index: usize, parents: &[Option<usize>]) -> glam::DQuat {
        use glam::{DQuat, EulerRot};
        let mut rotation = DQuat::IDENTITY;
        let mut current = Some(index);
        while let Some(index) = current {
            let [x, y, z] = self.objects[index].transform.rotation.map(f64::from);
            rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x) * rotation;
            current = parents[index];
        }
        rotation
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let path = path.as_ref();
        crate::reject_nonregular(path)?;
        Self::read_json(File::open(path)?)
    }

    /// Export to a new path. The legacy editor can continue opening its original file.
    pub fn save_new(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        let lock = crate::SceneLock::acquire(path.as_ref())?;
        crate::write_scene_atomically(&lock.path, true, |writer| self.write_json(writer))
    }

    /// Read a saved scene and give it its project's Input Actions, as Play
    /// and Build do. For tests and tools that run a project's scene.
    pub fn read_project_scene(path: &std::path::Path) -> Result<Self, SceneError> {
        let mut scene = Self::read_json(std::fs::File::open(path)?)?;
        if !scene.actions.is_empty() {
            let file = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            return Err(SceneError::Invalid(crate::input::scene_actions_refusal(
                &file,
            )));
        }
        scene.actions = crate::input::read_project_actions(
            path.parent().unwrap_or_else(|| std::path::Path::new(".")),
        )
        .map_err(SceneError::Invalid)?;
        Ok(scene)
    }

    pub fn read_json(reader: impl Read) -> Result<Self, SceneError> {
        let value = strict_json::parse_deserializer_with_array_limit(
            serde_json::Deserializer::from_reader(std::io::BufReader::new(reader)),
            "placements",
            crate::foliage::MAX_PLACEMENTS,
        )?;
        if value.get("format").and_then(serde_json::Value::as_str) != Some("rot-scene") {
            return Err(SceneError::Invalid("expected a rot-scene document".into()));
        }
        if let Some(version) = value
            .get("format_version")
            .and_then(serde_json::Value::as_u64)
        {
            if version != u64::from(FORMAT_VERSION) {
                return Err(SceneError::UnsupportedVersion(version));
            }
        }
        let file: SceneFile<Self> = serde_json::from_value(value)?;
        let mut scene = file.scene;
        if !file.joints_follow_owner {
            scene.flip_joint_directions();
        }
        scene.validate()?;
        Ok(scene)
    }

    /// Whether any Joint has limits or a motor, whose sign the file marker
    /// describes.
    fn has_directional_joints(&self) -> bool {
        self.objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| {
                matches!(
                    component.kind,
                    Component::Joint {
                        limits: Some(_),
                        ..
                    } | Component::Joint { motor: Some(_), .. }
                )
            })
            || self
                .runtime_prefabs
                .values()
                .any(|prefab| prefab.scene().has_directional_joints())
    }

    /// Convert joints saved before they followed the owning object. The
    /// conversion negates and swaps limits and negates motor velocity, so it
    /// is its own inverse. It runs only while reading an unmarked file.
    fn flip_joint_directions(&mut self) {
        for component in self
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Joint { limits, motor, .. } = &mut component.kind {
                if let Some([min, max]) = limits {
                    *limits = Some([0.0 - *max, 0.0 - *min]);
                }
                if let Some(motor) = motor {
                    motor.target_velocity = 0.0 - motor.target_velocity;
                }
            }
        }
        for prefab in self.runtime_prefabs.values_mut() {
            prefab.flip_joint_directions();
        }
    }

    pub fn write_json(&self, mut writer: impl Write) -> Result<(), SceneError> {
        self.validate()?;
        serde_json::to_writer_pretty(
            &mut writer,
            &SceneFile {
                format: "rot-scene".into(),
                format_version: FORMAT_VERSION,
                joints_follow_owner: self.has_directional_joints(),
                scene: self,
            },
        )?;
        writer.write_all(b"\n")?;
        Ok(())
    }
}

fn available_object_id(objects: &[ObjectNode], stem: &str) -> String {
    let used: HashSet<_> = objects.iter().map(|object| object.id.as_str()).collect();
    if !used.contains(stem) {
        return stem.into();
    }
    (1..)
        .map(|suffix| format!("{stem}_{suffix}"))
        .find(|id| !used.contains(id.as_str()))
        .expect("finite object list")
}

/// Playback policy of a v23 Animator. Default-On-Play files omit the policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnimatorStart {
    OnPlay {},
    OnButtonPress { action_id: String },
}

impl Default for AnimatorStart {
    fn default() -> Self {
        Self::OnPlay {}
    }
}
impl AnimatorStart {
    pub fn is_on_play(&self) -> bool {
        matches!(self, Self::OnPlay {})
    }

    pub fn validate_action(&self, actions: &ActionMap, owner: &str) -> Result<(), SceneError> {
        if let Self::OnButtonPress { action_id } = self {
            if !actions.get(action_id).is_some_and(|action| {
                matches!(action.kind, crate::input::ActionKind::Button { .. })
            }) {
                return Err(SceneError::Invalid(format!(
                    "Animator on {owner} needs Button action {action_id:?}. Choose an existing Button or On Play."
                )));
            }
        }
        Ok(())
    }
}

pub fn valid_animator_playback_speed(speed: f32) -> bool {
    speed.is_finite() && speed > 0.0
}

fn default_animator_playback_speed() -> f32 {
    1.0
}

fn is_default_animator_playback_speed(speed: &f32) -> bool {
    *speed == default_animator_playback_speed()
}

fn default_rigid_body_mass() -> f32 {
    1.0
}

fn is_default_rigid_body_mass(mass: &f32) -> bool {
    *mass == default_rigid_body_mass()
}

fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

fn default_rigid_body_angular_damping() -> f32 {
    0.05
}

fn is_default_rigid_body_angular_damping(damping: &f32) -> bool {
    *damping == default_rigid_body_angular_damping()
}

fn default_rigid_body_gravity_scale() -> f32 {
    1.0
}

fn is_default_rigid_body_gravity_scale(scale: &f32) -> bool {
    *scale == default_rigid_body_gravity_scale()
}

fn is_all_false(flags: &[bool; 3]) -> bool {
    !flags.iter().any(|&flag| flag)
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

fn is_zero_vec3(vec: &[f32; 3]) -> bool {
    *vec == [0.0; 3]
}

fn default_joint_axis() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

fn is_default_joint_axis(axis: &[f32; 3]) -> bool {
    *axis == default_joint_axis()
}

fn default_joint_rest_length() -> f32 {
    1.0
}

fn is_default_joint_rest_length(len: &f32) -> bool {
    *len == default_joint_rest_length()
}

fn default_joint_stiffness() -> f32 {
    10.0
}

fn is_default_joint_stiffness(value: &f32) -> bool {
    *value == default_joint_stiffness()
}

fn default_joint_damping() -> f32 {
    1.0
}

fn is_default_joint_damping(value: &f32) -> bool {
    *value == default_joint_damping()
}

fn default_cc_radius() -> f32 {
    0.4
}

fn is_default_cc_radius(value: &f32) -> bool {
    *value == default_cc_radius()
}

fn default_cc_height() -> f32 {
    1.8
}

fn is_default_cc_height(value: &f32) -> bool {
    *value == default_cc_height()
}

fn default_cc_slope_limit() -> f32 {
    45.0
}

fn is_default_cc_slope_limit(value: &f32) -> bool {
    *value == default_cc_slope_limit()
}

fn default_cc_step_height() -> f32 {
    0.35
}

fn is_default_cc_step_height(value: &f32) -> bool {
    *value == default_cc_step_height()
}

fn default_cc_skin_width() -> f32 {
    0.02
}

fn is_default_cc_skin_width(value: &f32) -> bool {
    *value == default_cc_skin_width()
}

fn default_cc_snap_to_ground() -> f32 {
    0.2
}

fn is_default_cc_snap_to_ground(value: &f32) -> bool {
    *value == default_cc_snap_to_ground()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum JointKind {
    #[default]
    Fixed,
    Hinge,
    Slider,
    Ball,
    Spring,
}

impl JointKind {
    fn is_fixed(&self) -> bool {
        *self == Self::Fixed
    }
}

/// A velocity drive on a Hinge or Slider joint.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointMotor {
    /// Radians per second about a Hinge's axis, or units per second along a
    /// Slider's.
    pub target_velocity: f32,
    /// The most force (torque for a Hinge) the motor may apply.
    pub max_force: f32,
}

impl Default for JointMotor {
    fn default() -> Self {
        Self {
            target_velocity: 1.0,
            max_force: 100.0,
        }
    }
}

impl JointMotor {
    pub const MAX_VELOCITY: f32 = 10_000.0;
    pub const MAX_FORCE: f32 = 1.0e9;

    pub fn validate(&self, component_id: &str, kind: JointKind) -> Result<(), SceneError> {
        if !matches!(kind, JointKind::Hinge | JointKind::Slider) {
            return Err(SceneError::Invalid(format!(
                "Joint {component_id} motor needs a hinge or slider joint"
            )));
        }
        if !(-Self::MAX_VELOCITY..=Self::MAX_VELOCITY).contains(&self.target_velocity) {
            return Err(SceneError::Invalid(format!(
                "Joint {component_id} motor target velocity must be finite in -10000..=10000"
            )));
        }
        if !(0.0..=Self::MAX_FORCE).contains(&self.max_force) {
            return Err(SceneError::Invalid(format!(
                "Joint {component_id} motor max force must be finite in 0..=1000000000"
            )));
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn validate_joint_fields(
    component_id: &str,
    anchor: [f32; 3],
    connected_anchor: [f32; 3],
    axis: [f32; 3],
    limits: Option<[f32; 2]>,
    rest_length: f32,
    stiffness: f32,
    damping: f32,
) -> Result<(), SceneError> {
    if !anchor
        .iter()
        .chain(&connected_anchor)
        .all(|v| v.is_finite() && (-10_000.0_f32..=10_000.0).contains(v))
    {
        return Err(SceneError::Invalid(format!(
            "Joint {component_id} anchors must be finite in -10000..=10000"
        )));
    }
    let axis_sq = axis
        .iter()
        .map(|v| f64::from(*v) * f64::from(*v))
        .sum::<f64>();
    if !axis.iter().all(|v| v.is_finite()) || !axis_sq.is_finite() || axis_sq <= 1e-8 {
        return Err(SceneError::Invalid(format!(
            "Joint {component_id} axis must be finite and non-zero"
        )));
    }
    if let Some([min, max]) = limits {
        if !min.is_finite() || !max.is_finite() || min > max {
            return Err(SceneError::Invalid(format!(
                "Joint {component_id} limits must be finite and ordered (min <= max)"
            )));
        }
    }
    if !rest_length.is_finite() || !(0.0_f32..=10_000.0).contains(&rest_length) {
        return Err(SceneError::Invalid(format!(
            "Joint {component_id} rest_length must be finite in 0..=10000"
        )));
    }
    if !stiffness.is_finite()
        || !(0.0_f32..=1_000_000.0).contains(&stiffness)
        || !damping.is_finite()
        || !(0.0_f32..=1_000_000.0).contains(&damping)
    {
        return Err(SceneError::Invalid(format!(
            "Joint {component_id} stiffness and damping must be finite in 0..=1000000"
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn validate_character_controller_fields(
    component_id: &str,
    radius: f32,
    height: f32,
    offset: [f32; 3],
    slope_limit_degrees: f32,
    step_height: f32,
    skin_width: f32,
    snap_to_ground: f32,
) -> Result<(), SceneError> {
    if !radius.is_finite() || !(0.05_f32..=100.0).contains(&radius) {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} radius must be finite in 0.05..=100"
        )));
    }
    if !height.is_finite() || !(0.1_f32..=200.0).contains(&height) || height < 2.0 * radius {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} height must be finite in (2*radius)..=200"
        )));
    }
    if !offset
        .iter()
        .all(|v| v.is_finite() && (-10_000.0_f32..=10_000.0).contains(v))
    {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} offset must be finite in -10000..=10000"
        )));
    }
    if !slope_limit_degrees.is_finite() || !(0.0_f32..=89.0).contains(&slope_limit_degrees) {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} slope limit must be finite in 0..=89 degrees"
        )));
    }
    if !step_height.is_finite() || !(0.0_f32..=10.0).contains(&step_height) {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} step height must be finite in 0..=10"
        )));
    }
    if !skin_width.is_finite() || !(0.001_f32..=1.0).contains(&skin_width) {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} skin width must be finite in 0.001..=1"
        )));
    }
    if !snap_to_ground.is_finite() || !(0.0_f32..=10.0).contains(&snap_to_ground) {
        return Err(SceneError::Invalid(format!(
            "CharacterController {component_id} snap_to_ground must be finite in 0..=10"
        )));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RigidBodyType {
    #[default]
    Dynamic,
    Kinematic,
    Static,
}

impl RigidBodyType {
    fn is_dynamic(&self) -> bool {
        *self == Self::Dynamic
    }
}

pub fn validate_rigid_body_fields(
    component_id: &str,
    mass: f32,
    linear_damping: f32,
    angular_damping: f32,
    gravity_scale: f32,
) -> Result<(), SceneError> {
    if !mass.is_finite() || !(0.001_f32..=1_000_000.0).contains(&mass) {
        return Err(SceneError::Invalid(format!(
            "RigidBody {component_id} mass must be finite in 0.001..=1000000"
        )));
    }
    if !linear_damping.is_finite() || !(0.0_f32..=1_000.0).contains(&linear_damping) {
        return Err(SceneError::Invalid(format!(
            "RigidBody {component_id} linear damping must be finite in 0..=1000"
        )));
    }
    if !angular_damping.is_finite() || !(0.0_f32..=1_000.0).contains(&angular_damping) {
        return Err(SceneError::Invalid(format!(
            "RigidBody {component_id} angular damping must be finite in 0..=1000"
        )));
    }
    if !gravity_scale.is_finite() || !(-100.0_f32..=100.0).contains(&gravity_scale) {
        return Err(SceneError::Invalid(format!(
            "RigidBody {component_id} gravity scale must be finite in -100..=100"
        )));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentInstance {
    pub id: String,
    pub enabled: bool,
    #[serde(flatten)]
    pub kind: Component,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Component {
    AudioSource(crate::component_audio::AudioSource),
    AudioListener,
    /// Marks an object to carry, with its children, into the next scene a
    /// script loads. A script can also mark one with `host.keep`.
    KeepAcrossScenes,
    ParticleSystem(crate::particles::ParticleSystem),
    SpriteRenderer(crate::sprite::SpriteRenderer),
    Tilemap(crate::tilemap::Tilemap),
    Water(crate::water::Water),
    Decal(crate::decal::Decal),
    LensFlare(crate::lens_flare::LensFlare),
    #[serde(rename = "light_2d")]
    Light2d(crate::light_2d::Light2d),
    LineRenderer(crate::ribbon::LineRenderer),
    TrailRenderer(crate::ribbon::TrailRenderer),
    ReflectionProbe(crate::ReflectionProbe),
    LightProbe(crate::LightProbe),
    LightProbeVolume(crate::LightProbeVolume),
    UiCanvas(crate::game_ui::UiCanvas),
    UiRect(crate::game_ui::UiRect),
    UiText(crate::game_ui::UiText),
    UiImage(crate::game_ui::UiImage),
    UiButton(crate::game_ui::UiButton),
    UiSlider(crate::game_ui::UiSlider),
    UiInputField(crate::game_ui::UiInputField),
    UiToggle(crate::game_ui::UiToggle),
    UiLayout(crate::game_ui::UiLayout),
    UiDropdown(crate::game_ui::UiDropdown),
    UiOnScreenControl(crate::game_ui::UiOnScreenControl),
    NavAgent(crate::navigation::NavAgent),
    NavLink(crate::navigation::NavLink),
    NavArea(crate::navigation::NavArea),
    NavObstacle(crate::navigation::NavObstacle),
    AiController(crate::ai_controller::AiController),
    BehaviorTree(crate::behavior_tree::BehaviorTree),
    NetSync(crate::net_sync::NetSync),
    Timeline(crate::timeline::Timeline),
    Foliage(crate::foliage::Foliage),
    TwoBoneIk(crate::two_bone_ik::TwoBoneIk),
    LookAt(crate::look_at::LookAt),
    Vehicle(crate::vehicle::Vehicle),
    AudioReverbZone(crate::audio_zone::AudioReverbZone),
    PostProcessVolume(crate::post_volume::PostProcessVolume),
    CameraArea(crate::camera_area::CameraArea),
    ForceVolume(crate::force_volume::ForceVolume),
    WindZone(crate::wind_zone::WindZone),
    /// Breaks into the pieces of a prefab when hit hard enough.
    Breakable(crate::breakable::Breakable),
    AnimationPlayer(crate::animation_clip::AnimationPlayer),
    Path(crate::path::Path),
    PathMesh(crate::path_mesh::PathMesh),
    TargetGroup(crate::target_group::TargetGroup),
    /// A scene that is in the game while the camera is near.
    WorldPart(crate::world_part::WorldPart),

    Camera {
        view: CameraView,
        #[serde(default, skip_serializing_if = "camera_priority_is_default")]
        priority: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<CameraOutput>,
        /// Scene, Off, or Own values over the scene's look.
        #[serde(
            default,
            skip_serializing_if = "crate::camera_post::CameraPostProcessing::is_scene"
        )]
        post_processing: crate::camera_post::CameraPostProcessing,
        /// Culling Layers: bit `n` leaves objects on layer `n` out of this
        /// camera's view. Empty draws every layer and is not written.
        #[serde(default, skip_serializing_if = "no_hidden_layers")]
        hidden_layers: u32,
    },
    Animator {
        binding: AnimationBinding,
        #[serde(default, skip_serializing_if = "AnimatorStart::is_on_play")]
        start_playback: AnimatorStart,
        #[serde(
            default = "default_animator_playback_speed",
            skip_serializing_if = "is_default_animator_playback_speed"
        )]
        playback_speed: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state_machine: Option<AnimatorStateMachine>,
        /// Take the root bone's ground travel from the clip and move an object with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root_motion: Option<crate::RootMotion>,
    },
    Script {
        binding: BehaviorBinding,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_kind: Option<ScriptSourceKind>,
        #[serde(default, skip_serializing_if = "ScriptMovement::is_ordinary")]
        movement: ScriptMovement,
    },
    MeshRenderer {
        geometry: Geometry,
        tint: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lod_levels: Vec<MeshLodLevel>,
        /// In Play the object fades from one level of detail to the next in
        /// place of changing at once. Saved only when on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cross_fade: bool,
        /// Blend shape weights by name, from 0 to 1. A shape at 0 is left out.
        #[serde(default, skip_serializing_if = "crate::ShapeWeights::is_empty")]
        shapes: crate::ShapeWeights,
        /// Whether it casts a shadow and whether it is drawn.
        #[serde(default, skip_serializing_if = "crate::CastShadows::is_on")]
        cast_shadows: crate::CastShadows,
        /// Scenery that does not move. Saved only when on.
        #[serde(rename = "static", default, skip_serializing_if = "std::ops::Not::not")]
        is_static: bool,
    },
    Light {
        color: [f32; 3],
        intensity: f32,
        kind: LightKind,
        /// Affects Layers: bit `n` lights objects on collision layer `n`.
        /// Saved only when a layer is left out.
        #[serde(
            default = "crate::lighting::affects_all_layers",
            skip_serializing_if = "crate::lighting::is_affects_all_layers"
        )]
        affects_layers: u32,
        /// Cookie: the picture a Spot or Directional light shines through.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cookie: Option<crate::LightCookie>,
        /// Light Shafts: a Point or Spot light shows in fog whose own Light
        /// Shafts are on. Saved only when on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        light_shafts: bool,
    },
    Collider {
        role: ColliderRole,
        offset: [f32; 3],
        shape: ColliderShape,
        #[serde(
            default = "crate::collider::default_collider_friction",
            deserialize_with = "crate::collider::deserialize_collider_coefficient",
            skip_serializing_if = "crate::collider::is_default_collider_friction"
        )]
        friction: f32,
        #[serde(
            default,
            deserialize_with = "crate::collider::deserialize_collider_coefficient",
            skip_serializing_if = "is_zero_f32"
        )]
        bounciness: f32,
        /// A platform bodies land on from this side and pass through from
        /// the others. Absent is an ordinary collider.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        one_way: Option<crate::OneWay>,
        /// Asset ID of a shared Physics Material file. When set, the file's
        /// friction, bounciness and combine rules replace this Collider's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<String>,
    },
    RigidBody {
        #[serde(default, skip_serializing_if = "RigidBodyType::is_dynamic")]
        body_type: RigidBodyType,
        #[serde(
            default = "default_rigid_body_mass",
            skip_serializing_if = "is_default_rigid_body_mass"
        )]
        mass: f32,
        #[serde(default, skip_serializing_if = "is_zero_f32")]
        linear_damping: f32,
        #[serde(
            default = "default_rigid_body_angular_damping",
            skip_serializing_if = "is_default_rigid_body_angular_damping"
        )]
        angular_damping: f32,
        #[serde(
            default = "default_rigid_body_gravity_scale",
            skip_serializing_if = "is_default_rigid_body_gravity_scale"
        )]
        gravity_scale: f32,
        #[serde(default, skip_serializing_if = "is_all_false")]
        lock_translation: [bool; 3],
        #[serde(default, skip_serializing_if = "is_all_false")]
        lock_rotation: [bool; 3],
        #[serde(default, skip_serializing_if = "is_false")]
        ccd: bool,
        /// How much the wind pushes the body: at 1, wind of strength 1 speeds
        /// it up by [`crate::wind_zone::PUSH`] whatever its mass.
        #[serde(default, skip_serializing_if = "is_zero_f32")]
        wind: f32,
    },
    Joint {
        #[serde(default, skip_serializing_if = "JointKind::is_fixed")]
        kind: JointKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connected_body: Option<String>,
        #[serde(default, skip_serializing_if = "is_zero_vec3")]
        anchor: [f32; 3],
        #[serde(default, skip_serializing_if = "is_zero_vec3")]
        connected_anchor: [f32; 3],
        #[serde(
            default = "default_joint_axis",
            skip_serializing_if = "is_default_joint_axis"
        )]
        axis: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limits: Option<[f32; 2]>,
        #[serde(
            default = "default_joint_rest_length",
            skip_serializing_if = "is_default_joint_rest_length"
        )]
        rest_length: f32,
        #[serde(
            default = "default_joint_stiffness",
            skip_serializing_if = "is_default_joint_stiffness"
        )]
        stiffness: f32,
        #[serde(
            default = "default_joint_damping",
            skip_serializing_if = "is_default_joint_damping"
        )]
        damping: f32,
        #[serde(default, skip_serializing_if = "is_false")]
        collide_connected: bool,
        /// Drives a Hinge or Slider at a velocity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        motor: Option<JointMotor>,
        /// The pull in newtons past which the joint lets go for the rest of
        /// Play. `None` never breaks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        break_force: Option<f32>,
        /// The same for the twist about the anchor, in newton metres.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        break_torque: Option<f32>,
    },
    CharacterController {
        #[serde(
            default = "default_cc_radius",
            skip_serializing_if = "is_default_cc_radius"
        )]
        radius: f32,
        #[serde(
            default = "default_cc_height",
            skip_serializing_if = "is_default_cc_height"
        )]
        height: f32,
        #[serde(default, skip_serializing_if = "is_zero_vec3")]
        offset: [f32; 3],
        #[serde(
            default = "default_cc_slope_limit",
            skip_serializing_if = "is_default_cc_slope_limit"
        )]
        slope_limit_degrees: f32,
        #[serde(
            default = "default_cc_step_height",
            skip_serializing_if = "is_default_cc_step_height"
        )]
        step_height: f32,
        #[serde(
            default = "default_cc_skin_width",
            skip_serializing_if = "is_default_cc_skin_width"
        )]
        skin_width: f32,
        #[serde(
            default = "default_cc_snap_to_ground",
            skip_serializing_if = "is_default_cc_snap_to_ground"
        )]
        snap_to_ground: f32,
    },
    Skin {
        joints: Vec<String>,
        inverse_bind_matrices: Vec<[f32; 16]>,
    },
}

pub const MAX_SKIN_JOINTS: usize = 256;

/// An omitted script source kind keeps the embedded source interpretation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptSourceKind {
    Asset,
}

/// Movement authority used when a file-backed script is baked for runtime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptMovement {
    #[default]
    Ordinary,
    KinematicSphere,
}
impl ScriptMovement {
    fn is_ordinary(&self) -> bool {
        *self == Self::Ordinary
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometry {
    #[default]
    Cube,
    Primitive {
        shape: Primitive,
    },
    Imported {
        asset: String,
    },
}

impl Geometry {
    pub(crate) fn is_cube(&self) -> bool {
        *self == Self::Cube
    }

    fn validate(&self) -> Result<(), SceneError> {
        if let Self::Imported { asset } = self {
            validate_id(asset)?;
        }
        Ok(())
    }
}

impl Component {
    /// Prototype resources used by geometry components, including Mesh Renderer LODs
    /// and what a Particle System draws while it Renders As Mesh.
    pub fn render_geometry(&self) -> Option<(&Geometry, &Option<String>, &[MeshLodLevel])> {
        match self {
            Self::MeshRenderer {
                geometry,
                material,
                lod_levels,
                ..
            } => Some((geometry, material, lod_levels)),
            Self::Foliage(foliage) => Some((&foliage.geometry, &foliage.material, &[])),
            Self::ParticleSystem(system) => system
                .mesh
                .as_ref()
                .map(|mesh| (&mesh.geometry, &mesh.material, [].as_slice())),
            _ => None,
        }
    }

    /// The material slot [`Self::render_geometry`] reads.
    pub fn render_material_mut(&mut self) -> Option<&mut Option<String>> {
        match self {
            Self::MeshRenderer { material, .. } => Some(material),
            Self::Foliage(foliage) => Some(&mut foliage.material),
            Self::ParticleSystem(system) => system.mesh.as_mut().map(|mesh| &mut mesh.material),
            _ => None,
        }
    }
}

/// Geometry used once the object occupies less than this fraction of view height.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshLodLevel {
    pub screen_height: f32,
    pub geometry: Geometry,
}

pub const MAX_MESH_LOD_LEVELS: usize = 32;

impl MeshLodLevel {
    fn validate_levels(levels: &[Self]) -> Result<(), SceneError> {
        let mut previous = f32::INFINITY;
        if levels.len() > MAX_MESH_LOD_LEVELS {
            return Err(SceneError::Invalid(format!(
                "Mesh Renderer supports up to {MAX_MESH_LOD_LEVELS} additional LOD levels"
            )));
        }
        for level in levels {
            let height = level.screen_height;
            if !(height > 0.0 && height <= 1.0 && height < previous) {
                return Err(SceneError::Invalid(
                    "Mesh LOD screen heights must be strictly descending and within (0, 1]".into(),
                ));
            }
            level.geometry.validate()?;
            previous = height;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectNode {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::physics_settings::is_default_layer",
        deserialize_with = "crate::physics_settings::deserialize_layer"
    )]
    pub layer: u8,
    #[serde(
        default,
        skip_serializing_if = "crate::physics_settings::is_zero_generation"
    )]
    pub layer_generation: u32,
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub parent: Option<String>,
    pub transform: Transform,
    pub components: Vec<ComponentInstance>,
}

impl ObjectNode {
    pub fn layer_assignment(&self) -> crate::physics_settings::LayerAssignment {
        crate::physics_settings::LayerAssignment {
            layer: self.layer,
            layer_generation: self.layer_generation,
        }
    }

    pub fn set_layer_assignment(&mut self, assignment: crate::physics_settings::LayerAssignment) {
        self.layer = assignment.layer;
        self.layer_generation = assignment.layer_generation;
    }

    /// The first Mesh Renderer supplies an object's collision geometry even if hidden.
    pub fn collider_geometry(&self) -> Option<&Geometry> {
        self.components
            .iter()
            .find_map(|component| match &component.kind {
                Component::MeshRenderer { geometry, .. } => Some(geometry),
                _ => None,
            })
    }

    /// Eligible authored shape and composition for a stationary kinematic sensor.
    /// Callers also rule out children and self-binding.
    pub fn is_stationary_box_sensor(&self) -> bool {
        if !self.enabled || self.parent.is_some() {
            return false;
        }
        let mut renderers = 0;
        let mut colliders = 0;
        for component in &self.components {
            match &component.kind {
                Component::MeshRenderer { .. } => renderers += 1,
                Component::Collider {
                    role: ColliderRole::Sensor,
                    shape: ColliderShape::Box { .. },
                    ..
                } if component.enabled => colliders += 1,
                Component::Collider { .. }
                | Component::Light { .. }
                | Component::RigidBody { .. }
                | Component::Joint { .. }
                | Component::CharacterController { .. } => return false,
                Component::Script { binding, .. } if binding.enabled => return false,
                Component::Animator { .. } if component.enabled => return false,
                _ => {}
            }
        }
        renderers <= 1 && colliders == 1
    }
}

/// Validated indices into the original object slice. Rebuild after topology
/// or enabled-state edits.
#[derive(Clone, Debug)]
pub struct ObjectHierarchy {
    pub order: Vec<usize>,
    pub parents: Vec<Option<usize>>,
    pub effectively_enabled: Vec<bool>,
}

impl ObjectHierarchy {
    // Parents precede their descendants. Siblings follow authored order.
    pub(crate) fn precedes(&self, first: usize, second: usize) -> bool {
        if first == second {
            return false;
        }
        let path = |index| {
            std::iter::successors(Some(index), |&index| self.parents[index]).collect::<Vec<_>>()
        };
        path(first)
            .iter()
            .rev()
            .cmp(path(second).iter().rev())
            .is_lt()
    }

    pub fn build(objects: &[ObjectNode]) -> Result<Self, SceneError> {
        let mut indices = HashMap::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            validate_id(&object.id)?;
            validate_name(Some(&object.name))?;
            object
                .layer_assignment()
                .validate()
                .map_err(SceneError::Invalid)?;
            let mut tags = HashSet::new();
            for tag in &object.tags {
                validate_name(Some(tag))?;
                if !tags.insert(tag) {
                    return Err(SceneError::Invalid(format!(
                        "duplicate tag {tag:?} on {}",
                        object.id
                    )));
                }
            }
            object.transform.validate()?;
            if indices.insert(object.id.as_str(), index).is_some() {
                return Err(SceneError::Invalid(format!(
                    "duplicate object ID: {}",
                    object.id
                )));
            }
        }

        let mut order = Vec::with_capacity(objects.len());
        let mut parents = Vec::with_capacity(objects.len());
        let mut children = vec![Vec::new(); objects.len()];
        for (index, object) in objects.iter().enumerate() {
            let parent = if let Some(id) = &object.parent {
                let parent = *indices.get(id.as_str()).ok_or_else(|| {
                    SceneError::Invalid(format!("object {} has missing parent {id}", object.id))
                })?;
                children[parent].push(index);
                Some(parent)
            } else {
                order.push(index);
                None
            };
            parents.push(parent);
        }

        let mut effectively_enabled = vec![false; objects.len()];
        let mut cursor = 0;
        while let Some(&index) = order.get(cursor) {
            effectively_enabled[index] = objects[index].enabled
                && parents[index].is_none_or(|parent| effectively_enabled[parent]);
            order.extend_from_slice(&children[index]);
            cursor += 1;
        }
        if order.len() != objects.len() {
            return Err(SceneError::Invalid(
                "object hierarchy contains a cycle".into(),
            ));
        }

        Ok(Self {
            order,
            parents,
            effectively_enabled,
        })
    }
}

fn camera_priority_is_default(priority: &i32) -> bool {
    *priority == 0
}

fn no_hidden_layers(hidden_layers: &u32) -> bool {
    *hidden_layers == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AnimatorCondition, AnimatorParam, AnimatorState, AnimatorStateMachine, AnimatorTransition,
    };

    #[test]
    fn a_scrolling_layout_group_marks_its_content_and_what_it_clips() {
        use crate::game_ui::{UiCanvas, UiDrawPlan, UiLayout, UiLayoutDirection, UiRect, UiScroll};
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let node = |id: &str, parent: &str, layout: Option<UiLayout>, height: f32| {
            let mut node = object(id.into(), Some(parent.into()), true);
            node.components = vec![part(
                &format!("{id}-rect"),
                Component::UiRect(UiRect::anchored(
                    [0.5; 2],
                    [0.5; 2],
                    [0.0; 2],
                    [100.0, height],
                )),
            )];
            node.components.extend(
                layout.map(|layout| part(&format!("{id}-layout"), Component::UiLayout(layout))),
            );
            node
        };
        let build = |list: UiLayout, inner: Option<UiLayout>| {
            let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut canvas = object("canvas".into(), None, true);
            canvas
                .components
                .push(part("canvas-ui", Component::UiCanvas(UiCanvas::default())));
            scene.objects.push(canvas);
            scene
                .objects
                .push(node("list", "canvas", Some(list), 200.0));
            for index in 0..8 {
                scene
                    .objects
                    .push(node(&format!("item-{index}"), "list", None, 40.0));
            }
            // A group inside the last item, with two rows of its own.
            scene.objects.push(node("inner", "item-7", inner, 30.0));
            scene.objects.push(node("leaf-a", "inner", None, 10.0));
            scene.objects.push(node("leaf-b", "inner", None, 10.0));
            let hierarchy = scene.validate().unwrap();
            UiDrawPlan::new(&scene, &hierarchy).unwrap()
        };
        let column = UiLayout {
            spacing: 10.0,
            padding: [4.0, 6.0, 4.0, 6.0],
            scroll: true,
            ..UiLayout::default()
        };
        let plan = build(column.clone(), None);
        let rows = &plan.layers[0].rows;
        // Row 0 is the list; rows 1 to 8 its items; 9 the inner box; 10, 11 its leaves.
        assert_eq!(
            rows[0].scroll,
            Some(UiScroll {
                id: "list".into(),
                component: "list-layout".into(),
                horizontal: false,
                padding: [4.0, 6.0, 4.0, 6.0],
                // Eight 40-high items with 10 between them.
                content: 390.0,
                mirrored: false,
            })
        );
        assert_eq!(rows[0].clip, None, "nothing clips the list itself");
        assert!(
            rows[1..].iter().all(|row| row.clip == Some(0)),
            "everything under it"
        );
        assert!(rows[1..].iter().all(|row| row.scroll.is_none()));
        assert_eq!(rows[0].scroll.as_ref().unwrap().limit(188.0), 202.0);
        assert_eq!(
            rows[0].scroll.as_ref().unwrap().limit(500.0),
            0.0,
            "it fits: no scrolling"
        );

        // Without Scroll nothing is marked.
        let plain = build(
            UiLayout {
                scroll: false,
                ..column.clone()
            },
            None,
        );
        assert!(plain.layers[0]
            .rows
            .iter()
            .all(|row| row.scroll.is_none() && row.clip.is_none()));

        // A scrolling row inside it: the leaves are clipped by the inner one,
        // which is itself clipped by the list.
        let nested = build(
            column.clone(),
            Some(UiLayout {
                direction: UiLayoutDirection::Horizontal,
                spacing: 5.0,
                scroll: true,
                ..UiLayout::default()
            }),
        );
        let rows = &nested.layers[0].rows;
        assert_eq!(rows[9].clip, Some(0));
        let inner = rows[9].scroll.as_ref().unwrap();
        assert_eq!(
            (inner.id.as_str(), inner.horizontal, inner.content),
            ("inner", true, 205.0)
        );
        assert_eq!((rows[10].clip, rows[11].clip), (Some(9), Some(9)));

        // A grid's content is its rows of cells.
        let grid = UiLayout {
            direction: UiLayoutDirection::Grid,
            columns: 3,
            cell_size: [50.0, 20.0],
            spacing: 5.0,
            scroll: true,
            ..UiLayout::default()
        };
        // Eight children in three columns: three rows of 20 with 5 between.
        assert_eq!(
            build(grid, None).layers[0].rows[0]
                .scroll
                .as_ref()
                .unwrap()
                .content,
            70.0
        );
        // An old file has no Scroll.
        assert!(
            !serde_json::from_str::<UiLayout>(r#"{"spacing":4.0}"#)
                .unwrap()
                .scroll
        );
    }

    #[test]
    fn a_grid_layout_fills_equal_cells_left_to_right_then_down() {
        use crate::game_ui::{UiLayout, UiLayoutDirection, UiRect};
        let grid = UiLayout {
            direction: UiLayoutDirection::Grid,
            spacing: 10.0,
            padding: [20.0, 30.0, 0.0, 0.0],
            columns: 3,
            cell_size: [80.0, 60.0],
            ..UiLayout::default()
        };
        assert!(grid.is_valid());
        // A child's own size and anchors are ignored: every cell is 80 by 60.
        let child = UiRect::anchored([0.5, 0.5], [0.5, 0.5], [-200.0, -5.0], [200.0, 5.0]);
        let mut offset = 0.0;
        let mut cells = Vec::new();
        for _ in 0..7 {
            let (rect, next) = grid.place(offset, &child);
            cells.push(rect);
            offset = next;
        }
        let cell = |column: f32, row: f32| {
            let (x, y) = (20.0 + column * 90.0, 30.0 + row * 70.0);
            UiRect::anchored([0.0, 1.0], [0.0, 1.0], [x, -y - 60.0], [x + 80.0, -y])
        };
        assert_eq!(
            cells,
            [
                cell(0.0, 0.0),
                cell(1.0, 0.0),
                cell(2.0, 0.0),
                cell(0.0, 1.0),
                cell(1.0, 1.0),
                cell(2.0, 1.0),
                cell(0.0, 2.0),
            ],
            "rows of 3, 3 and 1"
        );
        // One column is a stack.
        let stack = UiLayout {
            columns: 1,
            ..grid.clone()
        };
        let (first, next) = stack.place(0.0, &child);
        let (second, _) = stack.place(next, &child);
        assert_eq!((first.offset_min[0], second.offset_min[0]), (20.0, 20.0));
        assert_eq!(second.offset_max[1], first.offset_max[1] - 70.0);

        for bad in [
            UiLayout {
                columns: 0,
                ..grid.clone()
            },
            UiLayout {
                columns: UiLayout::MAX_COLUMNS + 1,
                ..grid.clone()
            },
            UiLayout {
                cell_size: [0.0, 60.0],
                ..grid.clone()
            },
            UiLayout {
                cell_size: [80.0, f32::NAN],
                ..grid.clone()
            },
            UiLayout {
                cell_size: [80.0, 10_001.0],
                ..grid.clone()
            },
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
        }
        // A file from before the grid reads with the defaults and is a column.
        let old: UiLayout =
            serde_json::from_str(r#"{"direction":"horizontal","spacing":4.0}"#).unwrap();
        assert_eq!(
            (old.direction, old.columns, old.cell_size),
            (UiLayoutDirection::Horizontal, 3, [100.0, 100.0])
        );
        assert_eq!(
            serde_json::from_str::<UiLayout>(r#"{"direction":"grid"}"#)
                .unwrap()
                .direction,
            UiLayoutDirection::Grid
        );
    }

    #[test]
    fn layout_group_places_its_children_and_validates() {
        use crate::game_ui::{
            UiCanvas, UiChildAlign, UiDrawPlan, UiLayout, UiLayoutDirection, UiRect,
        };
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        // A rect of a given size; its anchors and position are deliberately odd.
        let sized = |width: f32, height: f32| {
            UiRect::anchored(
                [0.2, 0.3],
                [0.2, 0.3],
                [7.0, 9.0],
                [7.0 + width, 9.0 + height],
            )
        };
        let scene_with = |layout: UiLayout, children: &[(&str, Option<UiRect>, bool)]| {
            let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut canvas = object("canvas".into(), None, true);
            canvas
                .components
                .push(part("canvas-ui", Component::UiCanvas(UiCanvas::default())));
            let mut panel = object("panel".into(), Some("canvas".into()), true);
            panel.components = vec![
                part("panel-rect", Component::UiRect(UiRect::default())),
                part("panel-layout", Component::UiLayout(layout)),
            ];
            scene.objects.extend([canvas, panel]);
            for (id, rect, enabled) in children {
                let mut child = object((*id).into(), Some("panel".into()), *enabled);
                child.components = rect
                    .iter()
                    .map(|rect| part(&format!("{id}-rect"), Component::UiRect(rect.clone())))
                    .collect();
                scene.objects.push(child);
            }
            scene
        };
        let rects = |scene: &ComponentScene| -> Vec<UiRect> {
            let hierarchy = scene.validate().unwrap();
            let plan = UiDrawPlan::new(scene, &hierarchy).unwrap();
            plan.layers[0]
                .rows
                .iter()
                .map(|row| row.rect.clone().unwrap())
                .collect()
        };
        let three = [
            ("a", Some(sized(100.0, 40.0)), true),
            ("b", Some(sized(60.0, 20.0)), true),
            ("c", Some(sized(80.0, 30.0)), true),
        ];
        let layout = UiLayout {
            spacing: 10.0,
            padding: [5.0, 6.0, 7.0, 8.0],
            ..UiLayout::default()
        };

        // Vertical, stretched: full padded width, stacked from the top.
        let placed = rects(&scene_with(layout.clone(), &three));
        assert_eq!(
            placed[0],
            UiRect::default(),
            "the group's own rect is untouched"
        );
        assert_eq!(
            placed[1..],
            [
                UiRect::anchored([0.0, 1.0], [1.0, 1.0], [5.0, -46.0], [-7.0, -6.0]),
                UiRect::anchored([0.0, 1.0], [1.0, 1.0], [5.0, -76.0], [-7.0, -56.0]),
                UiRect::anchored([0.0, 1.0], [1.0, 1.0], [5.0, -116.0], [-7.0, -86.0]),
            ]
        );
        // Start, center and end keep each child's width.
        let across = |child_align| {
            let scene = scene_with(
                UiLayout {
                    child_align,
                    ..layout.clone()
                },
                &three,
            );
            let b = rects(&scene)[2].clone();
            (
                b.anchor_min[0],
                b.anchor_max[0],
                b.offset_min[0],
                b.offset_max[0],
            )
        };
        assert_eq!(across(UiChildAlign::Start), (0.0, 0.0, 5.0, 65.0));
        assert_eq!(across(UiChildAlign::Center), (0.5, 0.5, -31.0, 29.0));
        assert_eq!(across(UiChildAlign::End), (1.0, 1.0, -67.0, -7.0));

        // Horizontal: stacked from the left, heights kept or stretched.
        let row = |child_align| {
            rects(&scene_with(
                UiLayout {
                    direction: UiLayoutDirection::Horizontal,
                    child_align,
                    ..layout.clone()
                },
                &three,
            ))
        };
        assert_eq!(
            row(UiChildAlign::Stretch)[1..],
            [
                UiRect::anchored([0.0, 0.0], [0.0, 1.0], [5.0, 8.0], [105.0, -6.0]),
                UiRect::anchored([0.0, 0.0], [0.0, 1.0], [115.0, 8.0], [175.0, -6.0]),
                UiRect::anchored([0.0, 0.0], [0.0, 1.0], [185.0, 8.0], [265.0, -6.0]),
            ]
        );
        assert_eq!(
            row(UiChildAlign::Start)[2],
            UiRect::anchored([0.0, 1.0], [0.0, 1.0], [115.0, -26.0], [175.0, -6.0]),
            "start is the top"
        );
        assert_eq!(
            row(UiChildAlign::End)[2],
            UiRect::anchored([0.0, 0.0], [0.0, 0.0], [115.0, 8.0], [175.0, 28.0])
        );
        assert_eq!(
            row(UiChildAlign::Center)[2],
            UiRect::anchored([0.0, 0.5], [0.0, 0.5], [115.0, -9.0], [175.0, 11.0])
        );

        // A disabled child and one without a rect take no room.
        let gaps = rects(&scene_with(
            layout.clone(),
            &[
                ("a", Some(sized(100.0, 40.0)), true),
                ("hidden", Some(sized(60.0, 20.0)), false),
                ("bare", None, true),
                ("c", Some(sized(80.0, 30.0)), true),
            ],
        ));
        assert_eq!(gaps.len(), 3);
        assert_eq!(gaps[2].offset_max[1], -56.0, "c follows a directly");

        // A nested group lays out inside the slot its parent gave it.
        let mut nested = scene_with(layout.clone(), &three);
        nested.objects[3]
            .components
            .push(part("b-layout", Component::UiLayout(UiLayout::default())));
        let mut leaf = object("leaf".into(), Some("b".into()), true);
        leaf.components = vec![part("leaf-rect", Component::UiRect(sized(10.0, 12.0)))];
        nested.objects.push(leaf);
        let placed = rects(&nested);
        assert_eq!(
            placed[2].offset_min,
            [5.0, -76.0],
            "b is still placed by the panel"
        );
        assert_eq!(
            placed[3],
            UiRect::anchored([0.0, 1.0], [1.0, 1.0], [0.0, -12.0], [0.0, 0.0])
        );
        assert_eq!(placed[4].offset_max[1], -86.0, "c is unaffected");

        // Round trip, defaults and refusals.
        let scene = scene_with(layout.clone(), &three);
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"type\": \"ui_layout\""));
        assert_eq!(ComponentScene::read_json(text.as_bytes()).unwrap(), scene);
        for bad in [
            UiLayout {
                spacing: f32::NAN,
                ..UiLayout::default()
            },
            UiLayout {
                spacing: 20_000.0,
                ..UiLayout::default()
            },
            UiLayout {
                padding: [0.0, -1.0, 0.0, 0.0],
                ..UiLayout::default()
            },
        ] {
            assert!(
                scene_with(bad.clone(), &three).validate().is_err(),
                "{bad:?}"
            );
        }
        let mut no_rect = scene_with(layout.clone(), &three);
        no_rect.objects[1].components.remove(0);
        assert!(
            no_rect.validate().is_err(),
            "a group needs a Rect Transform"
        );
        let mut two = scene_with(layout, &three);
        two.objects[1]
            .components
            .push(part("again", Component::UiLayout(UiLayout::default())));
        assert!(two.validate().is_err(), "one group per object");
    }

    #[test]
    fn joint_motor_roundtrips_and_is_left_out_of_files_without_one() {
        let scene_with = |kind, motor| {
            let session = crate::Session::new(crate::Scene::empty("motor")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut wheel = object("wheel".into(), None, true);
            wheel.components.push(ComponentInstance {
                id: "wheel-body".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                    wind: 0.0,
                },
            });
            wheel.components.push(ComponentInstance {
                id: "wheel-joint".into(),
                enabled: true,
                kind: Component::Joint {
                    kind,
                    connected_body: None,
                    anchor: [0.0; 3],
                    connected_anchor: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    limits: None,
                    rest_length: 1.0,
                    stiffness: 10.0,
                    damping: 1.0,
                    collide_connected: false,
                    motor,
                    break_force: None,
                    break_torque: None,
                },
            });
            scene.objects.push(wheel);
            scene
        };
        let write = |scene: &ComponentScene| {
            let mut bytes = Vec::new();
            scene.write_json(&mut bytes).unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let plain = scene_with(JointKind::Hinge, None);
        plain.validate().unwrap();
        assert!(
            !write(&plain).contains("\"motor\":"),
            "old files stay as they were"
        );

        let motor = JointMotor {
            target_velocity: -3.5,
            max_force: 250.0,
        };
        let powered = scene_with(JointKind::Hinge, Some(motor));
        powered.validate().unwrap();
        let text = write(&powered);
        assert!(
            text.contains("\"target_velocity\": -3.5") && text.contains("\"max_force\": 250.0")
        );
        assert_eq!(ComponentScene::read_json(text.as_bytes()).unwrap(), powered);
        assert!(ComponentScene::read_json(
            text.replacen("\"max_force\"", "\"torque\"", 1).as_bytes()
        )
        .is_err());
        scene_with(JointKind::Slider, Some(motor))
            .validate()
            .unwrap();
        for kind in [JointKind::Fixed, JointKind::Ball, JointKind::Spring] {
            assert!(
                scene_with(kind, Some(motor)).validate().is_err(),
                "{kind:?}"
            );
        }
        assert!(scene_with(
            JointKind::Hinge,
            Some(JointMotor {
                max_force: 2.0e9,
                ..motor
            })
        )
        .validate()
        .is_err());
    }

    #[test]
    fn timeline_roundtrips_and_validates_against_the_scene() {
        use crate::timeline::{Timeline, TimelineEase, TimelineKey, TimelineTrack};
        let scene_with = |timeline: Timeline| {
            let session = crate::Session::new(crate::Scene::empty("timeline")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut director = object("director".into(), None, true);
            director.components.push(ComponentInstance {
                id: "director-timeline".into(),
                enabled: true,
                kind: Component::Timeline(timeline),
            });
            scene
                .objects
                .extend([object("door".into(), None, true), director]);
            scene
        };
        let key = |time: f32, ease| TimelineKey {
            time,
            translation: [time, 0.0, 0.0],
            rotation: [0.0, 0.5, 0.0],
            scale: [1.0; 3],
            ease,
            curve: None,
        };
        let timeline = Timeline {
            duration: 2.0,
            looping: true,
            tracks: vec![
                TimelineTrack {
                    target: "door".into(),
                    keys: vec![
                        key(0.0, TimelineEase::Smooth),
                        key(2.0, TimelineEase::Linear),
                    ],
                },
                TimelineTrack {
                    target: "director".into(),
                    keys: vec![key(1.0, TimelineEase::Step)],
                },
            ],
            ..Timeline::default()
        };
        let good = scene_with(timeline.clone());
        good.validate().unwrap();
        let mut bytes = Vec::new();
        good.write_json(&mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"type\": \"timeline\""));
        assert!(text.contains("\"ease\": \"smooth\"") && !text.contains("\"linear\""));
        assert_eq!(ComponentScene::read_json(text.as_bytes()).unwrap(), good);
        // A key may leave its pose and ease out.
        let bare = ComponentScene::read_json(
            text.replacen("\"ease\": \"smooth\"", "\"ease\": \"linear\"", 1)
                .as_bytes(),
        )
        .unwrap();
        assert_ne!(bare, good);
        assert!(
            ComponentScene::read_json(text.replacen("\"looping\"", "\"loop\"", 1).as_bytes())
                .is_err()
        );
        scene_with(Timeline::default()).validate().unwrap();

        let mut missing = timeline.clone();
        missing.tracks[0].target = "gate".into();
        let error = scene_with(missing).validate().unwrap_err().to_string();
        assert!(
            error.contains("director-timeline") && error.contains("gate"),
            "{error}"
        );
        let mut backwards = timeline;
        backwards.tracks[0].keys.swap(0, 1);
        assert!(scene_with(backwards).validate().is_err());
    }

    #[test]
    fn nav_agent_roundtrips_and_validates_its_fields_and_its_object() {
        use crate::navigation::NavAgent;
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let scene_with = |components: Vec<ComponentInstance>| {
            let session = crate::Session::new(crate::Scene::empty("nav")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut walker = object("walker".into(), None, true);
            walker.components = components;
            scene.objects.push(walker);
            scene
        };
        let agent = |id: &str, value: NavAgent| part(id, Component::NavAgent(value));
        let body = |body_type| {
            part(
                "body",
                Component::RigidBody {
                    body_type,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                    wind: 0.0,
                },
            )
        };

        let good = scene_with(vec![
            agent(
                "nav",
                NavAgent {
                    speed: 6.0,
                    stopping_distance: 0.0,
                    radius: 0.05,
                    max_slope_degrees: 89.0,
                    avoidance: false,
                },
            ),
            body(RigidBodyType::Kinematic),
        ]);
        good.validate().unwrap();
        let mut bytes = Vec::new();
        good.write_json(&mut bytes).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"type\": \"nav_agent\""));
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), good);
        // A scene file may leave every field out.
        let text = String::from_utf8(bytes).unwrap();
        let start = text.find("\"type\": \"nav_agent\"").unwrap();
        let end = start + text[start..].find('}').unwrap();
        let bare = format!(
            "{}\"type\": \"nav_agent\"\n{}",
            &text[..start],
            &text[end..]
        );
        let read = ComponentScene::read_json(bare.as_bytes()).unwrap();
        assert!(read.objects.iter().any(|object| object
            .components
            .iter()
            .any(|component| component.kind == Component::NavAgent(NavAgent::default()))));
        let unknown = text.replacen("\"speed\"", "\"pace\"", 1);
        assert!(ComponentScene::read_json(unknown.as_bytes()).is_err());

        for bad in [
            NavAgent {
                speed: -1.0,
                ..NavAgent::default()
            },
            NavAgent {
                speed: 1000.5,
                ..NavAgent::default()
            },
            NavAgent {
                speed: f32::NAN,
                ..NavAgent::default()
            },
            NavAgent {
                stopping_distance: -0.1,
                ..NavAgent::default()
            },
            NavAgent {
                radius: 0.01,
                ..NavAgent::default()
            },
            NavAgent {
                radius: f32::INFINITY,
                ..NavAgent::default()
            },
            NavAgent {
                max_slope_degrees: 90.0,
                ..NavAgent::default()
            },
        ] {
            assert!(
                scene_with(vec![agent("nav", bad.clone())])
                    .validate()
                    .is_err(),
                "{bad:?}"
            );
        }
        let two = scene_with(vec![
            agent("nav", NavAgent::default()),
            agent("nav-2", NavAgent::default()),
        ]);
        assert!(two.validate().is_err());
        let falling = scene_with(vec![
            agent("nav", NavAgent::default()),
            body(RigidBodyType::Dynamic),
        ]);
        assert!(falling.validate().is_err());
        let controlled = scene_with(vec![
            agent("nav", NavAgent::default()),
            part(
                "cc",
                Component::CharacterController {
                    radius: default_cc_radius(),
                    height: default_cc_height(),
                    offset: [0.0; 3],
                    slope_limit_degrees: default_cc_slope_limit(),
                    step_height: default_cc_step_height(),
                    skin_width: default_cc_skin_width(),
                    snap_to_ground: default_cc_snap_to_ground(),
                },
            ),
        ]);
        assert!(controlled.validate().is_err());
    }

    #[test]
    fn ui_toggle_roundtrips_and_validates_its_colours_and_its_object() {
        use crate::game_ui::{UiButton, UiCanvas, UiRect, UiSlider, UiToggle};
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let scene_with = |components: Vec<ComponentInstance>| {
            let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut canvas = object("canvas".into(), None, true);
            canvas.components = vec![part("canvas", Component::UiCanvas(UiCanvas::default()))];
            let mut toggle = object("mute".into(), Some("canvas".into()), true);
            toggle.components = components;
            scene.objects.extend([canvas, toggle]);
            scene
        };
        let rect = || part("rect", Component::UiRect(UiRect::default()));
        let toggle = |value: UiToggle| part("toggle", Component::UiToggle(value));
        let scene = scene_with(vec![
            rect(),
            toggle(UiToggle {
                is_on: true,
                check_color: [0.1, 0.8, 0.2, 1.0],
                ..UiToggle::default()
            }),
        ]);
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"type\": \"ui_toggle\""));
        assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), scene);

        let invalid = |components: Vec<ComponentInstance>| {
            scene_with(components)
                .write_json(Vec::new())
                .unwrap_err()
                .to_string()
        };
        assert!(invalid(vec![
            rect(),
            toggle(UiToggle {
                check_color: [0.0, 0.0, 0.0, 1.5],
                ..UiToggle::default()
            })
        ])
        .contains("Invalid UI fields"));
        assert!(invalid(vec![toggle(UiToggle::default())])
            .contains("A Toggle requires a Rect Transform"));
        for other in [
            Component::UiButton(UiButton::default()),
            Component::UiSlider(UiSlider::default()),
        ] {
            assert!(invalid(vec![
                rect(),
                toggle(UiToggle::default()),
                part("other", other)
            ])
            .contains("one of a Button, a Slider, an Input Field and a Toggle"));
        }
        // An omitted field takes its default.
        let read: UiToggle = serde_json::from_str("{}").unwrap();
        assert_eq!(read, UiToggle::default());
        assert!(!read.is_on && read.interactable);
    }

    #[test]
    fn ui_toggle_group_roundtrips_is_optional_and_bounded() {
        use crate::game_ui::UiToggle;
        let plain = serde_json::to_value(UiToggle::default()).unwrap();
        assert_eq!(plain["group"], "", "no group by default: {plain}");
        let earlier: UiToggle = serde_json::from_str(r#"{"is_on": true}"#).unwrap();
        assert_eq!(earlier.group, "");
        let grouped = UiToggle {
            group: "difficulty".into(),
            ..UiToggle::default()
        };
        let wire = serde_json::to_value(&grouped).unwrap();
        assert_eq!(wire["group"], "difficulty");
        assert_eq!(serde_json::from_value::<UiToggle>(wire).unwrap(), grouped);
        let named = |group: String| UiToggle {
            group,
            ..UiToggle::default()
        };
        assert!(named("g".repeat(64)).is_valid());
        assert!(!named("g".repeat(65)).is_valid());
        assert!(!named(" padded".into()).is_valid());
        assert!(!named("padded ".into()).is_valid());
    }

    #[test]
    fn a_text_shows_script_text_then_its_language_then_its_own() {
        use crate::game_ui::{UiDrawPlan, UiFrame, UiOverride, UiText, MAX_UI_KEY_BYTES};
        use std::sync::Arc;
        let keyed = UiText {
            text: "Play".into(),
            key: "menu.play".into(),
            ..UiText::default()
        };
        let plain = UiText {
            text: "Version 1".into(),
            ..UiText::default()
        };
        let mut frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                layers: Vec::new(),
                has_buttons: false,
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        };
        // No language: the authored text.
        assert_eq!(frame.text("play-text", &keyed), "Play");
        frame.strings = Arc::new(
            [("menu.play".to_owned(), "Jouer".to_owned())]
                .into_iter()
                .collect(),
        );
        assert_eq!(frame.text("play-text", &keyed), "Jouer");
        assert_eq!(frame.text("version-text", &plain), "Version 1", "no key");
        let missing = UiText {
            key: "menu.quit".into(),
            ..keyed.clone()
        };
        assert_eq!(
            frame.text("quit-text", &missing),
            "Play",
            "no string for it"
        );
        // A script's own text wins over the language.
        frame.overrides = Arc::new(
            [(
                "play-text".to_owned(),
                UiOverride {
                    text: Some("Continue".into()),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
        );
        assert_eq!(frame.text("play-text", &keyed), "Continue");

        // The key is stored, optional in older files, and bounded.
        let wire = serde_json::to_value(&keyed).unwrap();
        assert_eq!(wire["key"], "menu.play");
        assert_eq!(serde_json::from_value::<UiText>(wire).unwrap(), keyed);
        let earlier: UiText = serde_json::from_str(r#"{"text": "Play"}"#).unwrap();
        assert_eq!(earlier.key, "");
        assert_eq!(MAX_UI_KEY_BYTES, 128);
    }

    #[test]
    fn ui_slider_roundtrips_and_validates_its_range_and_its_object() {
        use crate::game_ui::{UiButton, UiCanvas, UiRect, UiSlider};
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let scene_with = |components: Vec<ComponentInstance>| {
            let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut canvas = object("canvas".into(), None, true);
            canvas
                .components
                .push(part("canvas-ui", Component::UiCanvas(UiCanvas::default())));
            let mut slider = object("volume".into(), Some("canvas".into()), true);
            slider.components = components;
            scene.objects.extend([canvas, slider]);
            scene
        };
        let rect = || part("rect", Component::UiRect(UiRect::default()));
        let slider = |value: UiSlider| part("slider", Component::UiSlider(value));
        let good = scene_with(vec![
            rect(),
            slider(UiSlider {
                min_value: -5.0,
                max_value: 5.0,
                value: 2.0,
                whole_numbers: true,
                direction: crate::game_ui::UiFillDirection::Up,
                ..UiSlider::default()
            }),
        ]);
        good.validate().unwrap();
        let mut bytes = Vec::new();
        good.write_json(&mut bytes).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"type\": \"ui_slider\""));
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), good);

        for bad in [
            UiSlider {
                min_value: 1.0,
                max_value: 1.0,
                value: 1.0,
                ..UiSlider::default()
            },
            UiSlider {
                value: 1.5,
                ..UiSlider::default()
            },
            UiSlider {
                max_value: f32::INFINITY,
                ..UiSlider::default()
            },
            UiSlider {
                value: f32::NAN,
                ..UiSlider::default()
            },
            UiSlider {
                handle_color: [0.0, 0.0, 0.0, 1.5],
                ..UiSlider::default()
            },
        ] {
            assert!(
                scene_with(vec![rect(), slider(bad.clone())])
                    .validate()
                    .is_err(),
                "{bad:?}"
            );
        }
        assert!(scene_with(vec![slider(UiSlider::default())])
            .validate()
            .is_err());
        assert!(scene_with(vec![
            rect(),
            slider(UiSlider::default()),
            part("button", Component::UiButton(UiButton::default())),
        ])
        .validate()
        .is_err());

        let whole = UiSlider {
            max_value: 10.0,
            whole_numbers: true,
            ..UiSlider::default()
        };
        assert_eq!(
            (whole.clamp(4.6), whole.clamp(-3.0), whole.clamp(f32::NAN)),
            (5.0, 0.0, 0.0)
        );
        assert_eq!((whole.step(), UiSlider::default().step()), (1.0, 0.1));
        assert_eq!(whole.fraction(2.5), 0.3);
    }

    #[test]
    fn ui_input_field_roundtrips_and_validates_its_text_and_its_object() {
        use crate::game_ui::{UiButton, UiCanvas, UiInputField, UiRect, UiSlider};
        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let scene_with = |components: Vec<ComponentInstance>| {
            let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
            let mut scene = ComponentScene::from_legacy(&session).unwrap();
            let mut canvas = object("canvas".into(), None, true);
            canvas
                .components
                .push(part("canvas-ui", Component::UiCanvas(UiCanvas::default())));
            let mut field = object("name".into(), Some("canvas".into()), true);
            field.components = components;
            scene.objects.extend([canvas, field]);
            scene
        };
        let rect = || part("rect", Component::UiRect(UiRect::default()));
        let field = |value: UiInputField| part("input", Component::UiInputField(value));
        let good = scene_with(vec![
            rect(),
            field(UiInputField {
                text: "Ada".into(),
                placeholder: "Your name".into(),
                max_length: 12,
                ..UiInputField::default()
            }),
        ]);
        good.validate().unwrap();
        let mut bytes = Vec::new();
        good.write_json(&mut bytes).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"type\": \"ui_input_field\""));
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), good);
        scene_with(vec![rect(), field(UiInputField::default())])
            .validate()
            .unwrap();

        for bad in [
            UiInputField {
                max_length: 0,
                ..UiInputField::default()
            },
            UiInputField {
                max_length: UiInputField::MAX_LENGTH + 1,
                ..UiInputField::default()
            },
            UiInputField {
                text: "four".into(),
                max_length: 3,
                ..UiInputField::default()
            },
            UiInputField {
                text: "two\nlines".into(),
                ..UiInputField::default()
            },
            UiInputField {
                placeholder: "tab\there".into(),
                ..UiInputField::default()
            },
            UiInputField {
                font_size: 0.0,
                ..UiInputField::default()
            },
            UiInputField {
                text_color: [0.0, 0.0, 0.0, 1.5],
                ..UiInputField::default()
            },
        ] {
            assert!(
                scene_with(vec![rect(), field(bad.clone())])
                    .validate()
                    .is_err(),
                "{bad:?}"
            );
        }
        // It needs a Rect, and shares its object with no Button or Slider.
        assert!(scene_with(vec![field(UiInputField::default())])
            .validate()
            .is_err());
        for other in [
            Component::UiButton(UiButton::default()),
            Component::UiSlider(UiSlider::default()),
        ] {
            let error = scene_with(vec![
                rect(),
                field(UiInputField::default()),
                part("other", other),
            ])
            .validate()
            .unwrap_err()
            .to_string();
            assert!(
                error.contains("one of a Button, a Slider, an Input Field and a Toggle"),
                "{error}"
            );
        }

        // Typing: characters count, not bytes; control characters are dropped.
        let short = UiInputField {
            max_length: 3,
            ..UiInputField::default()
        };
        assert_eq!(short.typed("é", "ñ\u{8}x!"), "éñx");
        assert_eq!(short.typed("abc", "d"), "abc");
        assert!(short.accepts("éñx") && !short.accepts("abcd") && !short.accepts("a\n"));
    }

    #[test]
    fn sky_image_roundtrips_validates_and_is_absent_from_older_scenes() {
        let session = crate::Session::new(crate::Scene::authored_empty("sky")).unwrap();
        let plain = ComponentScene::from_legacy(&session).unwrap();
        let mut bytes = Vec::new();
        plain.write_json(&mut bytes).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("sky_image"));
        assert_eq!(
            ComponentScene::read_json(&bytes[..]).unwrap().sky_image,
            None
        );

        let mut scene = plain.clone();
        scene.sky = Some(Sky::daylight());
        scene.sky_image = Some(SkyImage {
            texture: "harbor".into(),
            rotation_degrees: 0.0,
        });
        scene.validate().unwrap();
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(text.contains("\"sky_image\"") && !text.contains("rotation_degrees"));
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), scene);

        scene.sky_image.as_mut().unwrap().rotation_degrees = 212.5;
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), scene);
        for (texture, degrees) in [
            ("harbor", -1.0),
            ("harbor", 360.5),
            ("harbor", f32::NAN),
            ("bad id", 0.0),
            ("", 0.0),
        ] {
            let mut invalid = scene.clone();
            invalid.sky_image = Some(SkyImage {
                texture: texture.into(),
                rotation_degrees: degrees,
            });
            assert!(invalid.validate().is_err(), "{texture:?} {degrees}");
        }
        assert_eq!(SkyImage::wrap_degrees(-90.0), 270.0);
        assert_eq!(SkyImage::wrap_degrees(725.0), 5.0);
        assert_eq!(SkyImage::wrap_degrees(f32::INFINITY), 0.0);
    }

    #[test]
    fn new_scene_look_is_valid_roundtrips_and_leaves_content_alone() {
        let session = crate::Session::new(crate::Scene::authored_empty("fresh")).unwrap();
        let legacy = ComponentScene::from_legacy(&session).unwrap();
        assert_eq!(legacy.display, DisplayProfile::LegacySdr);
        let mut fresh = legacy.clone();
        fresh.apply_new_scene_look();
        fresh.validate().unwrap();
        assert_eq!(
            fresh.display,
            DisplayProfile::SurfaceHdr {
                exposure_stops: 0.0
            }
        );
        assert_eq!(fresh.sky, Some(Sky::daylight()));
        assert_eq!(fresh.post_process, Some(PostProcess::default()));
        let mut bytes = Vec::new();
        fresh.write_json(&mut bytes).unwrap();
        assert_eq!(ComponentScene::read_json(&bytes[..]).unwrap(), fresh);
        // Nothing but the three look settings differs from the plain scene.
        let mut plain = fresh.clone();
        plain.display = legacy.display;
        plain.sky = None;
        plain.post_process = None;
        assert_eq!(plain, legacy);
    }

    fn object(id: String, parent: Option<String>, enabled: bool) -> ObjectNode {
        ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            name: id.clone(),
            id,
            enabled,
            parent,
            transform: Transform::default(),
            components: Vec::new(),
        }
    }

    #[test]
    fn camera_priority_defaults_to_zero_and_uses_visible_hierarchy_order_for_ties() {
        use serde_json::json;
        let mut scene = ComponentScene::from_legacy(
            &crate::Session::new(crate::Scene::empty("camera-order")).unwrap(),
        )
        .unwrap();
        let camera = |id: &str, priority| {
            let mut value = json!({
                "id": id, "enabled": true, "type": "camera",
                "view": {"type": "transform_perspective", "vertical_fov_degrees": 45.0}
            });
            if let Some(priority) = priority {
                value["priority"] = json!(priority);
            }
            serde_json::from_value::<ComponentInstance>(value).unwrap()
        };
        let mut left = object("left".into(), None, true);
        let mut right = object("right".into(), None, true);
        let mut child = object("child".into(), Some("left".into()), true);
        right.components.push(camera("right-lens", None::<i32>));
        child.components = vec![camera("child-first", Some(0)), camera("child-second", None)];
        scene.objects = vec![left.clone(), right, child];
        let selection = |scene: &ComponentScene| {
            scene
                .camera_selection(&scene.validate().unwrap())
                .map(|camera| (camera.component.id.clone(), camera.priority, camera.reason))
        };
        assert_eq!(
            selection(&scene),
            Some(("child-first".into(), 0, CameraSelectionReason::HierarchyTie))
        );
        scene.gameplay_camera = Some("right-lens".into());
        assert_eq!(
            selection(&scene),
            Some(("right-lens".into(), 0, CameraSelectionReason::PreferredTie))
        );
        scene.objects[2].components[1] = camera("child-second", Some(12));
        assert_eq!(
            selection(&scene),
            Some((
                "child-second".into(),
                12,
                CameraSelectionReason::HighestPriority
            ))
        );
        assert!(serde_json::to_value(&scene.objects[1].components[0])
            .unwrap()
            .get("priority")
            .is_none());
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let reopened = ComponentScene::read_json(bytes.as_slice()).unwrap();
        assert_eq!(selection(&reopened), selection(&scene));

        left.enabled = false;
        scene.objects[0] = left;
        assert_eq!(
            selection(&scene),
            Some(("right-lens".into(), 0, CameraSelectionReason::OnlyEnabled))
        );
        scene.objects[1].components[0].enabled = false;
        assert!(selection(&scene).is_none());
    }

    #[test]
    fn collider_wire_round_trips_new_shapes_and_validates_materials() {
        use serde_json::json;
        let make = |shape| {
            json!({
                "id": "body-shape", "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.125, 0.0], "shape": shape
            })
        };
        let old = make(json!({"type": "sphere", "radius": 0.5}));
        let component: ComponentInstance = serde_json::from_value(old.clone()).unwrap();
        assert!(matches!(
            component.kind,
            Component::Collider {
                friction: 0.5,
                bounciness: 0.0,
                ..
            }
        ));
        assert_eq!(serde_json::to_value(component).unwrap(), old);

        for shape in [
            json!({"type": "capsule", "radius": 0.25, "height": 1.5}),
            json!({"type": "mesh", "convex": true}),
        ] {
            let mut authored = make(shape);
            authored["friction"] = json!(0.25);
            authored["bounciness"] = json!(0.75);
            let instance: ComponentInstance = serde_json::from_value(authored.clone()).unwrap();
            assert_eq!(serde_json::to_value(instance).unwrap(), authored);
        }

        let mut bad = make(json!({"type": "mesh"}));
        bad["friction"] = json!(-1.0e-50);
        assert!(serde_json::from_value::<ComponentInstance>(bad).is_err());
        let mut scene =
            ComponentScene::from_legacy(&crate::Session::new(crate::Scene::demo()).unwrap())
                .unwrap();
        let short = make(json!({"type": "capsule", "radius": 0.75, "height": 0.5}));
        scene.objects[0]
            .components
            .push(serde_json::from_value(short).unwrap());
        assert!(scene.validate().is_err());
    }

    #[test]
    fn calibrated_transform_lens_wire_is_strict() {
        use serde_json::json;
        let lens = |clip| {
            json!({"type":"transform_perspective","vertical_fov_degrees":49,
            "aspect_ratio":1.5,"clip":clip})
        };
        let infinite = lens(json!({"near":0.35}));
        let view: CameraView = serde_json::from_value(infinite).unwrap();
        view.validate_settings().unwrap();
        let written = serde_json::to_value(view).unwrap();
        assert_eq!(written["clip"], json!({"near":0.35_f32}));
        for clip in [
            json!(null),
            json!({"near":0.35,"far":null}),
            json!({"near":0.35,"extra":3}),
        ] {
            assert!(serde_json::from_value::<CameraView>(lens(clip)).is_err());
        }
        for clip in [json!({"near":0}), json!({"near":0.35,"far":0.35})] {
            assert!(serde_json::from_value::<CameraView>(lens(clip))
                .unwrap()
                .validate_settings()
                .is_err());
        }
        let mut null_aspect = lens(json!({"near":0.35,"far":21}));
        null_aspect["aspect_ratio"] = json!(null);
        assert!(serde_json::from_value::<CameraView>(null_aspect).is_err());
    }

    #[test]
    fn orthographic_camera_wire_requires_height_and_finite_ordered_clips() {
        use serde_json::json;
        let value = json!({
            "type":"transform_orthographic", "vertical_size":8.0, "aspect_ratio":1.5,
            "clip":{"near":0.5, "far":64.0}
        });
        let decoded: CameraView = serde_json::from_value(value.clone()).unwrap();
        decoded.validate_settings().unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), value);
        for (field, invalid) in [
            ("vertical_fov_degrees", json!(45)),
            ("aspect_ratio", json!(null)),
            ("clip", json!({"near":0.5})),
            ("clip", json!({"near":0.5,"far":null})),
        ] {
            let mut bad = value.clone();
            bad[field] = invalid;
            assert!(
                serde_json::from_value::<CameraView>(bad).is_err(),
                "{field}"
            );
        }
        for (field, invalid) in [
            ("vertical_size", json!(0)),
            ("vertical_size", json!(10_001)),
            ("aspect_ratio", json!(0)),
            ("clip", json!({"near":0,"far":64})),
            ("clip", json!({"near":5,"far":4})),
            ("clip", json!({"near":1.0,"far":1.000000001})),
            ("clip", json!({"near":1e-38,"far":1.4e-38})),
        ] {
            let mut bad = value.clone();
            bad[field] = invalid;
            assert!(
                serde_json::from_value::<CameraView>(bad)
                    .unwrap()
                    .validate_settings()
                    .is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn camera_view_wire_keeps_orbit_and_rejects_mixed_settings() {
        let orbit = |anchor| {
            serde_json::json!({
                "anchor": anchor, "yaw":0.25, "pitch":0.125, "distance":10.0, "vertical_fov_degrees":45.0
            })
        };
        for value in [
            orbit(serde_json::json!({"type":"fixed", "position":[1.0,2.0,3.0]})),
            orbit(
                serde_json::json!({"type":"follow", "target_id":"target", "offset":[0.0,1.0,0.0]}),
            ),
            serde_json::json!({"type":"transform_perspective","vertical_fov_degrees":45.0}),
        ] {
            let decoded: CameraView = serde_json::from_value(value.clone()).unwrap();
            decoded.validate_settings().unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), value);
        }
        for bad in [
            serde_json::json!({"type":"transform_perspective","vertical_fov_degrees":45.0,"yaw":0.0}),
            serde_json::json!({"type":"transform_perspective"}),
            serde_json::json!({"type":"unknown","vertical_fov_degrees":45.0}),
        ] {
            assert!(serde_json::from_value::<CameraView>(bad).is_err());
        }
        for fov in [10., 120.] {
            assert!(CameraView::transform_perspective(fov)
                .validate_settings()
                .is_ok());
        }
        for fov in [9.9, 120.1, f32::NAN] {
            assert!(CameraView::transform_perspective(fov)
                .validate_settings()
                .is_err());
        }
    }

    #[test]
    fn tracked_examples_read_canonically_and_legacy_scenes_migrate() {
        for bytes in [
            include_bytes!("../../../examples/arrangement.scene.json").as_slice(),
            include_bytes!("../../../examples/content/scene.json").as_slice(),
            include_bytes!("../../../examples/motion-lab/resources/generic.scene.json").as_slice(),
        ] {
            let scene = ComponentScene::read_json(bytes).unwrap();
            scene.validate().unwrap();
            let mut canonical = Vec::new();
            scene.write_json(&mut canonical).unwrap();
            assert_eq!(canonical.as_slice(), bytes);
        }

        let mut scripted = crate::Scene::demo();
        scripted.objects[0].mesh = Some("pyramid".into());
        let mut legacy = Session::new(scripted).unwrap();
        legacy
            .create_behavior(
                0,
                "follower",
                crate::BehaviorSource {
                    label: Some("Follower".into()),
                    language_id: "lua54".into(),
                    host_api_version: 1,
                    text: "return { update = function(t) return t end }".into(),
                },
                "motion",
                crate::BehaviorBinding {
                    target: crate::BindingTarget::Object("left".into()),
                    source_id: "follower".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
            )
            .unwrap();
        let legacy = Session::from_snapshot_bytes(&legacy.snapshot_bytes().unwrap()).unwrap();
        let migrated = ComponentScene::from_legacy(&legacy).unwrap();
        assert_eq!(migrated.sources, legacy.authoring().sources);
        assert_eq!(migrated.objects.len(), legacy.scene().objects.len());
        for (old, new) in legacy.scene().objects.iter().zip(&migrated.objects) {
            assert_eq!(old.id, new.id);
            assert_eq!(old.transform, new.transform);
            assert!(
                matches!(&new.components[0].kind, Component::MeshRenderer { tint, .. } if *tint == old.color)
            );
        }
        for (id, old) in &legacy.authoring().bindings {
            assert!(migrated
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .any(|component| {
                    component.id == *id
                        && matches!(&component.kind, Component::Script { binding, .. } if binding == old)
                }));
        }
        let mut json = Vec::new();
        migrated.write_json(&mut json).unwrap();
        assert_eq!(
            ComponentScene::read_json(json.as_slice()).unwrap(),
            migrated
        );
    }

    #[test]
    fn camera_and_animation_preserve_legacy_hierarchy_and_targets() {
        let mut scene = crate::Scene::demo();
        scene.hierarchy.groups.insert(
            "rig".into(),
            crate::Group {
                name: None,
                transform: Transform::default(),
            },
        );
        scene.hierarchy.parents.insert("left".into(), "rig".into());
        let animation = AnimationBinding {
            clip: "walk".into(),
            looping: true,
            targets: BTreeMap::from([("track".into(), "left".into())]),
        };
        scene.animations.insert("rig".into(), animation.clone());
        let view = PlayerView {
            anchor: crate::PlayerAnchor::Follow {
                target_id: "left".into(),
                offset: [0., 1., 0.],
            },
            yaw: 1.,
            pitch: 0.2,
            distance: 6.,
            vertical_fov_degrees: 60.,
            confine: None,
        };
        scene.player_view = Some(view.clone());

        let migrated = ComponentScene::from_legacy(&Session::new(scene).unwrap()).unwrap();
        let rig = migrated
            .objects
            .iter()
            .find(|object| object.id == "rig")
            .unwrap();
        assert_eq!(
            rig.components[0].kind,
            Component::Animator {
                binding: animation,
                start_playback: AnimatorStart::OnPlay {},
                playback_speed: 1.0,
                state_machine: None,
                root_motion: None,
            }
        );
        let camera = &migrated.objects.last().unwrap().components[0];
        assert_eq!(migrated.gameplay_camera.as_ref(), Some(&camera.id));
        assert_eq!(
            camera.kind,
            Component::Camera {
                view: view.into(),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            }
        );
        let mut json = Vec::new();
        migrated.write_json(&mut json).unwrap();
        assert_eq!(
            ComponentScene::read_json(json.as_slice()).unwrap(),
            migrated
        );

        assert!(!std::str::from_utf8(&json)
            .unwrap()
            .contains("playback_speed"));
        assert!(!std::str::from_utf8(&json)
            .unwrap()
            .contains("state_machine"));
        let mut changed = migrated.clone();
        let animator = changed
            .objects
            .iter_mut()
            .find(|object| object.id == "rig")
            .unwrap();
        let Component::Animator {
            playback_speed,
            state_machine,
            ..
        } = &mut animator.components[0].kind
        else {
            unreachable!();
        };
        *playback_speed = 0.5;
        *state_machine = Some(AnimatorStateMachine {
            groups: Vec::new(),
            layers: Vec::new(),
            entry_state: "Idle".into(),
            parameters: BTreeMap::from([("go".into(), AnimatorParam::Bool { default: false })]),
            states: vec![
                AnimatorState {
                    name: "Idle".into(),
                    clip: "clip_idle".into(),
                    blend: None,
                    events: Vec::new(),
                    looping: true,
                    speed: 1.0,
                    position: None,
                },
                AnimatorState {
                    name: "Run".into(),
                    clip: "clip_run".into(),
                    blend: None,
                    events: Vec::new(),
                    looping: true,
                    speed: 1.2,
                    position: None,
                },
            ],
            transitions: vec![AnimatorTransition {
                from: Some("Idle".into()),
                to: "Run".into(),
                duration: 0.25,
                has_exit_time: false,
                exit_time: 1.0,
                conditions: vec![AnimatorCondition::IsTrue {
                    parameter: "go".into(),
                }],
            }],
        });
        let hierarchy = changed.validate().unwrap();
        assert_eq!(
            changed.active_animation_clip_ids(&hierarchy),
            BTreeSet::from(["clip_idle", "clip_run", "walk"])
        );
        assert_eq!(
            changed.all_animation_clip_ids(),
            BTreeSet::from(["clip_idle", "clip_run", "walk"])
        );
        let mut bytes = Vec::new();
        changed.write_json(&mut bytes).unwrap();
        assert_eq!(
            ComponentScene::read_json(bytes.as_slice()).unwrap(),
            changed
        );
        for speed in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let animator = changed
                .objects
                .iter_mut()
                .find(|object| object.id == "rig")
                .unwrap();
            let Component::Animator { playback_speed, .. } = &mut animator.components[0].kind
            else {
                unreachable!();
            };
            *playback_speed = speed;
            assert!(changed.validate().is_err());
        }

        let mut invalid = migrated;
        invalid.objects.retain(|object| object.id != "left");
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn animator_layer_dependencies_include_zero_weight_and_runtime_prefabs() {
        fn machine(scene: &mut ComponentScene) -> &mut AnimatorStateMachine {
            let rig = scene.objects.iter_mut().find(|o| o.id == "rig").unwrap();
            let Component::Animator { state_machine, .. } = &mut rig.components[0].kind else {
                unreachable!();
            };
            state_machine.as_mut().unwrap()
        }

        let mut legacy = crate::Scene::demo();
        legacy.hierarchy.groups.insert(
            "rig".into(),
            crate::Group {
                name: None,
                transform: Transform::default(),
            },
        );
        legacy.hierarchy.parents.insert("left".into(), "rig".into());
        legacy.animations.insert(
            "rig".into(),
            AnimationBinding {
                clip: "run".into(),
                looping: true,
                targets: BTreeMap::from([("Rig/Arm".into(), "left".into())]),
            },
        );
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        let rig = scene.objects.iter_mut().find(|o| o.id == "rig").unwrap();
        let Component::Animator { state_machine, .. } = &mut rig.components[0].kind else {
            unreachable!();
        };
        let legacy_machine = serde_json::json!({
            "entry_state":"Run","states":[{"name":"Run","clip":"run","looping":true}]
        });
        *state_machine = Some(serde_json::from_value(legacy_machine.clone()).unwrap());
        assert_eq!(
            serde_json::to_value(machine(&mut scene)).unwrap(),
            legacy_machine
        );
        let sm = machine(&mut scene);
        sm.parameters
            .insert("wave".into(), crate::AnimatorParam::Float { default: 0.5 });
        sm.layers.push(crate::AnimatorLayer {
            name: "Wave".into(),
            clip: "wave".into(),
            mask_root: "Rig/Arm".into(),
            weight: 0.0,
            weight_parameter: Some("wave".into()),
            blending: Default::default(),
            reference_time: None,
        });
        let hierarchy = scene.validate().unwrap();
        assert_eq!(
            scene.active_animation_clip_ids(&hierarchy),
            BTreeSet::from(["run", "wave"])
        );
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), scene);

        let source = PrefabSource::from_selection(&scene, "rig").unwrap();
        let mut other =
            ComponentScene::from_legacy(&Session::new(crate::Scene::empty("other")).unwrap())
                .unwrap();
        other.runtime_prefabs.insert(
            "wave-rig".into(),
            super::prefab::RuntimePrefab::new("wave-rig", source.scene().clone()).unwrap(),
        );
        assert_eq!(
            other.all_animation_clip_ids(),
            BTreeSet::from(["run", "wave"])
        );

        let mut invalid = scene.clone();
        machine(&mut invalid).layers[0].mask_root = "Rig/Ar".into();
        assert!(invalid
            .validate()
            .unwrap_err()
            .to_string()
            .contains("mask root"));
        let mut invalid = scene.clone();
        machine(&mut invalid).layers[0].weight = f32::NAN;
        assert!(invalid
            .validate()
            .unwrap_err()
            .to_string()
            .contains("weight"));
        machine(&mut scene)
            .parameters
            .insert("wave".into(), crate::AnimatorParam::Bool { default: false });
        assert!(scene
            .validate()
            .unwrap_err()
            .to_string()
            .contains("Float parameter"));
    }

    #[test]
    fn actions_and_hud_survive_migration() {
        use crate::input::{ActionDefinition, ActionKind, InputKey};

        let mut session = Session::new(crate::Scene::empty("controls")).unwrap();
        let action = ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: Some("Jump".into()),
            kind: ActionKind::Button {
                keys: vec![InputKey::Space],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
        };
        let revision = session.set_action(0, "jump", Some(action.clone())).unwrap();
        let hud = Hud {
            enabled: true,
            panels: Vec::new(),
        };
        session.set_hud(revision, hud.clone()).unwrap();
        let migrated = ComponentScene::from_legacy(&session).unwrap();
        assert_eq!(migrated.actions.get("jump"), Some(&action));
        assert_eq!(migrated.hud, hud);
        let mut json = Vec::new();
        migrated.write_json(&mut json).unwrap();
        assert_eq!(
            ComponentScene::read_json(json.as_slice()).unwrap(),
            migrated
        );
    }

    #[test]
    fn authored_lighting_migrates_and_round_trips() {
        let mut scene = crate::Scene::empty("lit");
        let mut sun = Light::directional(Some("Sun".into()));
        sun.enabled = false;
        sun.transform.rotation = [30.0, 20.0, 0.0];
        let point = Light::point(None);
        let ambient = Ambient {
            color: [0.2, 0.4, 0.8],
            intensity: 0.3,
        };
        scene.lighting = Lighting::Authored {
            ambient: ambient.clone(),
            lights: BTreeMap::from([("sun".into(), sun.clone()), ("point".into(), point.clone())]),
        };
        let legacy = Session::new(scene).unwrap();
        let migrated = ComponentScene::from_legacy(&legacy).unwrap();
        assert_eq!(migrated.ambient, Some(ambient));
        assert_eq!(migrated.objects.len(), 2);
        for (object, (id, light)) in migrated
            .objects
            .iter()
            .zip([("point", point), ("sun", sun)])
        {
            assert_eq!(object.id, id);
            assert_eq!(object.name, light.display_name(id));
            assert_eq!(object.transform, light.transform);
            let component = &object.components[0];
            assert_eq!(component.enabled, light.enabled);
            assert_eq!(
                component.kind,
                Component::Light {
                    color: light.color,
                    intensity: light.intensity,
                    kind: light.kind,
                    affects_layers: crate::AFFECTS_ALL_LAYERS,
                    cookie: None,
                    light_shafts: false,
                }
            );
        }
        let mut json = Vec::new();
        migrated.write_json(&mut json).unwrap();
        assert_eq!(
            ComponentScene::read_json(json.as_slice()).unwrap(),
            migrated
        );
    }

    #[test]
    fn version_23_round_trip_and_rejects_invalid_documents() {
        let mut cube = object("cube".into(), Some("root".into()), true);
        cube.components.push(ComponentInstance {
            id: "mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [0.25, 0.5, 1.0, 1.0],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        cube.components.push(ComponentInstance {
            id: "collision".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: ColliderShape::default(),
                friction: crate::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        });
        let scene = ComponentScene {
            folders: Default::default(),
            id: "demo".into(),
            objects: vec![cube, object("root".into(), None, true)],
            prefabs: BTreeMap::new(),
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials: BTreeMap::new(),
            display: DisplayProfile::default(),
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            ambient: None,
            sources: BTreeMap::new(),
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            actions: ActionMap::new(),
            hud: Hud::default(),
            gameplay_camera: None,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
        };
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let decoded = ComponentScene::read_json(bytes.as_slice()).unwrap();
        assert_eq!(decoded, scene);
        let mut second = Vec::new();
        decoded.write_json(&mut second).unwrap();
        assert_eq!(bytes, second);

        let json = String::from_utf8(bytes).unwrap();
        let newer = json.replace("\"format_version\": 23", "\"format_version\": 24");
        assert!(matches!(
            ComponentScene::read_json(newer.as_bytes()),
            Err(SceneError::UnsupportedVersion(24))
        ));
        let duplicate = json.replace(
            "\"format_version\": 23",
            "\"format_version\": 23, \"format_version\": 23",
        );
        assert!(ComponentScene::read_json(duplicate.as_bytes()).is_err());

        let mut invalid = scene;
        let duplicate = invalid.objects[0].components[0].clone();
        invalid.objects[1].components.push(duplicate);
        let mut output = Vec::new();
        assert!(invalid.write_json(&mut output).is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn deep_hierarchy_resolves_parent_first_and_inherits_disabled_state() {
        let count = 5_000;
        let objects: Vec<_> = (0..count)
            .rev()
            .map(|i| {
                let mut node = object(
                    format!("node_{i}"),
                    (i > 0).then(|| format!("node_{}", i - 1)),
                    i != 1,
                );
                node.transform.translation[0] = 1.0;
                node
            })
            .collect();
        let tree = ObjectHierarchy::build(&objects).unwrap();
        assert_eq!(tree.order, (0..count).rev().collect::<Vec<_>>());
        assert!(tree.effectively_enabled[count - 1]);
        assert!(tree.effectively_enabled[..count - 1]
            .iter()
            .all(|enabled| !enabled));
        assert_eq!(tree.parents[0], Some(1));
        let scene = ComponentScene {
            folders: Default::default(),
            id: "deep".into(),
            objects,
            prefabs: BTreeMap::new(),
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials: BTreeMap::new(),
            display: DisplayProfile::default(),
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            ambient: None,
            sources: BTreeMap::new(),
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            actions: ActionMap::new(),
            hud: Hud::default(),
            gameplay_camera: None,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
        };
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        assert!(bytes.len() > crate::MAX_FILE_BYTES as usize);
        assert_eq!(scene.world_matrices().unwrap()[0].w_axis.x, count as f64);
        assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), scene);
    }

    #[test]
    fn invalid_hierarchy_is_rejected_before_use() {
        let root = object("root".into(), None, true);
        assert!(ObjectHierarchy::build(&[root.clone(), root]).is_err());
        assert!(
            ObjectHierarchy::build(&[object("root".into(), Some("missing".into()), true)]).is_err()
        );
        assert!(ObjectHierarchy::build(&[
            object("first".into(), Some("second".into()), true),
            object("second".into(), Some("first".into()), true),
        ])
        .is_err());
    }

    #[test]
    fn rigid_body_serde_defaults_validation_and_v23_compatibility() {
        let legacy_v23 = serde_json::json!({
            "format": "rot-scene",
            "format_version": 23,
            "scene": {
                "id": "legacy",
                "objects": [{
                    "id": "box",
                    "name": "Box",
                    "enabled": true,
                    "parent": null,
                    "transform": {
                        "translation": [0.0, 2.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "scale": [1.0, 1.0, 1.0]
                    },
                    "components": [{
                        "id": "rb",
                        "enabled": true,
                        "type": "rigid_body"
                    }]
                }]
            }
        });
        let parsed = ComponentScene::read_json(legacy_v23.to_string().as_bytes()).unwrap();
        assert!(parsed.gravity.is_none());
        assert_eq!(
            parsed.objects[0].components[0].kind,
            Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            }
        );
        // Default fields are omitted from minimal JSON.
        let mut out = Vec::new();
        parsed.write_json(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("\"mass\""));
        assert!(!text.contains("\"gravity\""));

        // Validation rejects duplicate RigidBody on the same object and invalid fields.
        let mut dup = parsed.clone();
        dup.objects[0].components.push(ComponentInstance {
            id: "rb2".into(),
            enabled: true,
            kind: parsed.objects[0].components[0].kind.clone(),
        });
        assert!(dup.validate().is_err());

        for bad_gravity in [[f32::NAN, 0.0, 0.0], [0.0, -1001.0, 0.0]] {
            let mut bad = parsed.clone();
            bad.gravity = Some(bad_gravity);
            assert!(bad.validate().is_err());
        }
        for (mass, lin_d, ang_d, g_scale) in [
            (0.0, 0.0, 0.05, 1.0),
            (f32::INFINITY, 0.0, 0.05, 1.0),
            (1.0, -0.1, 0.05, 1.0),
            (1.0, 0.0, -0.1, 1.0),
            (1.0, 0.0, 0.05, 101.0),
        ] {
            let mut bad = parsed.clone();
            bad.objects[0].components[0].kind = Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass,
                linear_damping: lin_d,
                angular_damping: ang_d,
                gravity_scale: g_scale,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            };
            assert!(bad.validate().is_err());
        }
    }

    /// A hinge-or-slider file with the given joint fields and no marker.
    fn joint_file(joint_fields: serde_json::Value, marker: bool) -> Vec<u8> {
        let mut joint = serde_json::json!({
            "id": "door-joint", "enabled": true, "type": "joint", "kind": "slider"
        });
        joint
            .as_object_mut()
            .unwrap()
            .extend(joint_fields.as_object().unwrap().clone());
        let mut file = serde_json::json!({
            "format": "rot-scene", "format_version": 23,
            "scene": {"id": "joints", "objects": [{
                "id": "door", "name": "Door", "enabled": true, "parent": null,
                "transform": {"translation": [0.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
                "components": [
                    {"id": "door-rb", "enabled": true, "type": "rigid_body"},
                    joint
                ]
            }]}
        });
        if marker {
            file["joints_follow_owner"] = true.into();
        }
        file.to_string().into_bytes()
    }

    fn joint_values(scene: &ComponentScene) -> (Option<[f32; 2]>, Option<f32>) {
        match &scene.objects[0].components[1].kind {
            Component::Joint { limits, motor, .. } => {
                (*limits, motor.map(|motor| motor.target_velocity))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn old_joint_files_convert_once_and_new_files_carry_the_marker() {
        let old = joint_file(
            serde_json::json!({"limits": [0.0, 4.0], "motor": {"target_velocity": 1.5, "max_force": 10.0}}),
            false,
        );
        let scene = ComponentScene::read_json(old.as_slice()).unwrap();
        assert_eq!(joint_values(&scene), (Some([-4.0, 0.0]), Some(-1.5)));
        let mut written = Vec::new();
        scene.write_json(&mut written).unwrap();
        assert!(String::from_utf8_lossy(&written).contains("\"joints_follow_owner\": true"));
        // Reading the converted file converts nothing more, and it is stable.
        let again = ComponentScene::read_json(written.as_slice()).unwrap();
        assert_eq!(joint_values(&again), (Some([-4.0, 0.0]), Some(-1.5)));
        let mut rewritten = Vec::new();
        again.write_json(&mut rewritten).unwrap();
        assert_eq!(written, rewritten);

        // A marked file is never converted, even when it carries other values.
        let marked = joint_file(serde_json::json!({"limits": [0.0, 4.0]}), true);
        let marked = ComponentScene::read_json(marked.as_slice()).unwrap();
        assert_eq!(joint_values(&marked), (Some([0.0, 4.0]), None));

        // Zero stays positive zero.
        let zero = joint_file(
            serde_json::json!({"limits": [-2.0, 0.0], "motor": {"target_velocity": 0.0, "max_force": 1.0}}),
            false,
        );
        let zero = ComponentScene::read_json(zero.as_slice()).unwrap();
        let (limits, velocity) = joint_values(&zero);
        assert_eq!(limits, Some([0.0, 2.0]));
        assert!(limits.unwrap()[0].is_sign_positive());
        assert!(velocity.unwrap().is_sign_positive());

        // A scene without limits or motors writes no marker.
        let plain = joint_file(serde_json::json!({"kind": "ball"}), false);
        let plain = ComponentScene::read_json(plain.as_slice()).unwrap();
        let mut bytes = Vec::new();
        plain.write_json(&mut bytes).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("joints_follow_owner"));
    }

    #[test]
    fn joint_serde_defaults_validation_and_v23_compatibility() {
        let minimal = serde_json::json!({
            "format": "rot-scene",
            "format_version": 23,
            "scene": {
                "id": "joints",
                "objects": [
                    {
                        "id": "anchor_box",
                        "name": "Anchor",
                        "enabled": true,
                        "parent": null,
                        "transform": {
                            "translation": [0.0, 4.0, 0.0],
                            "rotation": [0.0, 0.0, 0.0],
                            "scale": [1.0, 1.0, 1.0]
                        },
                        "components": [{
                            "id": "anchor-rb",
                            "enabled": true,
                            "type": "rigid_body",
                            "body_type": "static"
                        }]
                    },
                    {
                        "id": "door",
                        "name": "Door",
                        "enabled": true,
                        "parent": null,
                        "transform": {
                            "translation": [1.0, 4.0, 0.0],
                            "rotation": [0.0, 0.0, 0.0],
                            "scale": [1.0, 1.0, 1.0]
                        },
                        "components": [
                            {
                                "id": "door-rb",
                                "enabled": true,
                                "type": "rigid_body"
                            },
                            {
                                "id": "door-joint",
                                "enabled": true,
                                "type": "joint"
                            }
                        ]
                    }
                ]
            }
        });
        let parsed = ComponentScene::read_json(minimal.to_string().as_bytes()).unwrap();
        assert_eq!(
            parsed.objects[1].components[1].kind,
            Component::Joint {
                kind: JointKind::Fixed,
                connected_body: None,
                anchor: [0.0; 3],
                connected_anchor: [0.0; 3],
                axis: [0.0, 1.0, 0.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 10.0,
                damping: 1.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            }
        );
        let mut out = Vec::new();
        parsed.write_json(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("\"rest_length\""));
        assert!(!text.contains("\"collide_connected\""));
        assert!(!text.contains("\"break_"));

        for kind in [
            JointKind::Fixed,
            JointKind::Hinge,
            JointKind::Slider,
            JointKind::Ball,
            JointKind::Spring,
        ] {
            let mut s = parsed.clone();
            s.objects[1].components[1].kind = Component::Joint {
                kind,
                connected_body: Some("anchor_box".into()),
                anchor: [-0.5, 0.0, 0.0],
                connected_anchor: [0.5, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                limits: Some([-1.0, 1.0]),
                rest_length: 2.0,
                stiffness: 50.0,
                damping: 2.5,
                collide_connected: true,
                motor: None,
                break_force: None,
                break_torque: None,
            };
            s.validate().unwrap();
            let mut buf = Vec::new();
            s.write_json(&mut buf).unwrap();
            let back = ComponentScene::read_json(buf.as_slice()).unwrap();
            assert_eq!(back.objects[1].components[1], s.objects[1].components[1]);
        }

        // Break Force and Break Torque are checked on their own.
        for (force, torque, valid) in [
            (Some(200.0), None, true),
            (None, Some(35.5), true),
            (Some(0.0), None, false),
            (None, Some(f32::NAN), false),
            (Some(-1.0), None, false),
        ] {
            let mut s = parsed.clone();
            if let Component::Joint {
                break_force,
                break_torque,
                ..
            } = &mut s.objects[1].components[1].kind
            {
                (*break_force, *break_torque) = (force, torque);
            }
            assert_eq!(s.validate().is_ok(), valid, "{force:?} {torque:?}");
            if valid {
                let mut buf = Vec::new();
                s.write_json(&mut buf).unwrap();
                let back = ComponentScene::read_json(buf.as_slice()).unwrap();
                assert_eq!(back.objects[1].components[1], s.objects[1].components[1]);
            }
        }

        // Self-connection or unknown connected_body fails validation.
        let mut self_conn = parsed.clone();
        if let Component::Joint { connected_body, .. } =
            &mut self_conn.objects[1].components[1].kind
        {
            *connected_body = Some("door".into());
        }
        assert!(self_conn.validate().is_err());

        let mut missing_conn = parsed.clone();
        if let Component::Joint { connected_body, .. } =
            &mut missing_conn.objects[1].components[1].kind
        {
            *connected_body = Some("ghost".into());
        }
        assert!(missing_conn.validate().is_err());

        let mut zero_axis = parsed.clone();
        if let Component::Joint { axis, .. } = &mut zero_axis.objects[1].components[1].kind {
            *axis = [0.0, 0.0, 0.0];
        }
        assert!(zero_axis.validate().is_err());

        let mut bad_limits = parsed;
        if let Component::Joint { limits, .. } = &mut bad_limits.objects[1].components[1].kind {
            *limits = Some([2.0, 1.0]);
        }
        assert!(bad_limits.validate().is_err());
    }

    #[test]
    fn character_controller_serde_defaults_and_validation() {
        let minimal = serde_json::json!({
            "format": "rot-scene",
            "format_version": 23,
            "scene": {
                "id": "cc-scene",
                "objects": [{
                    "id": "player",
                    "name": "Player",
                    "enabled": true,
                    "parent": null,
                    "transform": {
                        "translation": [0.0, 0.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "scale": [1.0, 1.0, 1.0]
                    },
                    "components": [{
                        "id": "player-cc",
                        "enabled": true,
                        "type": "character_controller"
                    }]
                }]
            }
        });
        let parsed = ComponentScene::read_json(minimal.to_string().as_bytes()).unwrap();
        assert_eq!(
            parsed.objects[0].components[0].kind,
            Component::CharacterController {
                radius: 0.4,
                height: 1.8,
                offset: [0.0, 0.0, 0.0],
                slope_limit_degrees: 45.0,
                step_height: 0.35,
                skin_width: 0.02,
                snap_to_ground: 0.2,
            }
        );
        let mut out = Vec::new();
        parsed.write_json(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("\"slope_limit_degrees\""));
        assert!(!text.contains("\"snap_to_ground\""));

        // Duplicate CharacterController on the same object fails.
        let mut dup = parsed.clone();
        dup.objects[0].components.push(ComponentInstance {
            id: "player-cc-2".into(),
            enabled: true,
            kind: parsed.objects[0].components[0].kind.clone(),
        });
        assert!(dup.validate().is_err());

        // Combining RigidBody + CharacterController on the same object fails.
        let mut combined = parsed.clone();
        combined.objects[0].components.push(ComponentInstance {
            id: "player-rb".into(),
            enabled: true,
            kind: Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        });
        assert!(combined.validate().is_err());

        // Invalid dimensions / parameters fail validation.
        for (radius, height, slope, step, skin, snap) in [
            (0.01, 1.8, 45.0, 0.3, 0.02, 0.1),
            (0.6, 1.0, 45.0, 0.3, 0.02, 0.1),
            (0.4, 1.8, 90.0, 0.3, 0.02, 0.1),
            (0.4, 1.8, 45.0, -0.1, 0.02, 0.1),
            (0.4, 1.8, 45.0, 0.3, 0.0, 0.1),
            (0.4, 1.8, 45.0, 0.3, 0.02, -0.1),
        ] {
            let mut bad = parsed.clone();
            bad.objects[0].components[0].kind = Component::CharacterController {
                radius,
                height,
                offset: [0.0, 0.9, 0.0],
                slope_limit_degrees: slope,
                step_height: step,
                skin_width: skin,
                snap_to_ground: snap,
            };
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn skin_component_roundtrips_json_and_validates_joint_constraints() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(crate::Scene::empty("skinned")).unwrap())
                .unwrap();
        scene.objects = vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "armature-root".into(),
                name: "Root".into(),
                parent: None,
                transform: Transform::default(),
                enabled: true,
                components: vec![],
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "bone-1".into(),
                name: "Bone1".into(),
                parent: Some("armature-root".into()),
                transform: Transform {
                    translation: [0.0, 1.0, 0.0],
                    ..Transform::default()
                },
                enabled: true,
                components: vec![],
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "body".into(),
                name: "Body".into(),
                parent: None,
                transform: Transform::default(),
                enabled: true,
                components: vec![
                    ComponentInstance {
                        id: "body-mesh".into(),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry: Geometry::Cube,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    },
                    ComponentInstance {
                        id: "body-skin".into(),
                        enabled: true,
                        kind: Component::Skin {
                            joints: vec!["armature-root".into(), "bone-1".into()],
                            inverse_bind_matrices: vec![
                                glam::Mat4::IDENTITY.to_cols_array(),
                                glam::Mat4::from_translation(glam::Vec3::new(0.0, -1.0, 0.0))
                                    .to_cols_array(),
                            ],
                        },
                    },
                ],
            },
        ];

        let json = serde_json::to_string(&scene).unwrap();
        assert!(json.contains("\"type\":\"skin\""));
        let decoded: ComponentScene = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, scene);
        decoded.validate().unwrap();

        // Missing joint reference fails validation.
        let mut missing_joint = scene.clone();
        if let Component::Skin { joints, .. } = &mut missing_joint.objects[2].components[1].kind {
            joints[1] = "missing-bone".into();
        }
        assert!(missing_joint.validate().is_err());

        // Mismatched IBM length fails validation.
        let mut bad_ibm_len = scene.clone();
        if let Component::Skin {
            inverse_bind_matrices,
            ..
        } = &mut bad_ibm_len.objects[2].components[1].kind
        {
            inverse_bind_matrices.pop();
        }
        assert!(bad_ibm_len.validate().is_err());

        // Non-finite IBM fails validation.
        let mut nan_ibm = scene.clone();
        if let Component::Skin {
            inverse_bind_matrices,
            ..
        } = &mut nan_ibm.objects[2].components[1].kind
        {
            inverse_bind_matrices[0][0] = f32::NAN;
        }
        assert!(nan_ibm.validate().is_err());

        // Duplicate Skin on the same object fails validation.
        let dup_kind = scene.objects[2].components[1].kind.clone();
        scene.objects[2].components.push(ComponentInstance {
            id: "body-skin-2".into(),
            enabled: true,
            kind: dup_kind,
        });
        assert!(scene.validate().is_err());
    }
}
