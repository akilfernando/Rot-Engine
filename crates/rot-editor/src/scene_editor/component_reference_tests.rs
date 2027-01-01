//! `docs/guide/components.md` is generated here from the component catalog
//! that `rot_tools` serves as `topic:components`, with the labels the
//! Inspector draws. Regenerate it with
//! `ROT_BLESS=1 cargo test -p rot-editor component_reference`.
use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use rot_scene::component_catalog::{catalog, COMPONENT_TYPES};
use serde_json::Value;
use Shown::{Always, Elsewhere, When};
use Text as T;

pub(crate) const PAGE: &str = "docs/guide/components.md";
const BLESS: &str = "ROT_BLESS=1 cargo test -p rot-editor component_reference";

/// Where a field's label appears in the Inspector.
#[derive(Clone, Copy)]
pub(crate) enum Shown {
    /// On a component as Add Component creates it.
    Always,
    /// Only in this state.
    When(&'static str),
    /// Not a row in the Inspector; edited or shown this way instead.
    Elsewhere(&'static str),
}

#[derive(Clone, Copy)]
pub(crate) struct Field {
    pub key: &'static str,
    /// The row's label first, then labels of the rows and choices it adds.
    pub labels: &'static [Text],
    pub shown: Shown,
}

pub(crate) struct Entry {
    pub key: &'static str,
    /// Inspector headers when they differ from the heading (the three lights).
    pub headers: &'static [Text],
    pub purpose: &'static str,
    pub fields: &'static [Field],
}

const fn f(key: &'static str, labels: &'static [Text]) -> Field {
    Field {
        key,
        labels,
        shown: Always,
    }
}

const fn w(key: &'static str, labels: &'static [Text], when: &'static str) -> Field {
    Field {
        key,
        labels,
        shown: When(when),
    }
}

const fn e(key: &'static str, labels: &'static [Text], how: &'static str) -> Field {
    Field {
        key,
        labels,
        shown: Elsewhere(how),
    }
}

const MAIN: &str = "the Main section is open";
const EMISSION: &str = "the Emission section is open";
const COLOR_LIFE: &str = "the Color over Lifetime section is open";
const SIZE_LIFE: &str = "the Size over Lifetime section is open";
const RENDERER: &str = "the Renderer section is open";
const TINTS: [Field; 4] = [
    f("normal", &[T::UiNormalTint]),
    f("highlighted", &[T::UiHighlightedTint]),
    f("pressed", &[T::UiPressedTint]),
    f("disabled", &[T::UiDisabledTint]),
];

pub(crate) const ENTRIES: &[Entry] = &[
    Entry {
        key: "ai_controller",
        headers: &[],
        purpose: "Walks a Nav Agent between tagged places and switches what it does by rules, with no script.",
        fields: &[
            f("entry", &[T::AiEntryState]),
            f("states", &[T::AiAddState, T::ComponentName, T::AiAction, T::AiTargetTag, T::AiTransitions, T::AiAddTransition, T::AiTransitionTarget, T::AiCondition, T::AiSeconds, T::AiDistance]),
        ],
    },
    Entry {
        key: "animation_player",
        headers: &[],
        purpose: "Plays an Animation Clip file on this object, moving it from its own saved pose.",
        fields: &[
            f("clip", &[T::AnimationPlayerClip]),
            f("play_on_start", &[T::TimelinePlayOnStart]),
            f("looping", &[T::TimelineLoop]),
            f("speed", &[T::NavSpeed]),
        ],
    },
    Entry {
        key: "animator",
        headers: &[],
        purpose: "Plays the clips of a placed model, with an optional state machine, layers and root motion.",
        fields: &[
            w("binding", &[T::Clip, T::Loop], "the clip is in Assets; the bone targets are not shown"),
            f("start_playback", &[T::AnimatorStartPlayback, T::AnimatorButton]),
            f("playback_speed", &[T::AnimatorPlaybackSpeed]),
            w("state_machine", &[T::AnimatorStateMachine, T::AnimatorEntryState, T::AnimatorParameters, T::AnimatorLayers, T::AnimatorStates, T::AnimatorTransitions], "a state machine is added with Add State Machine"),
            f("root_motion", &[T::AnimatorRootMotion, T::AnimatorRootNode, T::AnimatorRootTarget, T::AnimatorRootHeight]),
        ],
    },
    Entry {
        key: "audio_listener",
        headers: &[],
        purpose: "Hears the scene's spatial sound from this object instead of from the active Game camera.",
        fields: &[],
    },
    Entry {
        key: "audio_source",
        headers: &[],
        purpose: "Plays a sound asset from this object, in 2D or positioned in the scene.",
        fields: &[
            f("clip", &[T::AudioClip]),
            f("bus", &[T::AudioBus]),
            f("volume", &[T::AudioVolume]),
            f("pitch", &[T::AudioPitch]),
            f("looping", &[T::AudioLoop]),
            f("play_on_start", &[T::AudioPlayOnStart]),
            f("spatial_blend", &[T::AudioSpatialBlend]),
            f("min_distance", &[T::AudioMinDistance]),
            f("max_distance", &[T::AudioMaxDistance]),
            f("rolloff", &[T::AudioRolloff, T::AudioLogarithmic, T::AudioLinear]),
            f("clips", &[T::AudioClips]),
            f("pitch_variation", &[T::AudioPitchVariation]),
            f("volume_variation", &[T::AudioVolumeVariation]),
            f("doppler", &[T::AudioDoppler]),
            f("occlusion", &[T::AudioOcclusion]),
            f("sets_beat", &[T::AudioSetsBeat]),
            f("occlusion_layers", &[T::AudioBlockingLayers]),
        ],
    },
    Entry {
        key: "audio_reverb_zone",
        headers: &[],
        purpose: "Sets a bus's reverb while the listener is inside a box or sphere on this object.",
        fields: &[
            f("shape", &[T::ComponentColliderShape, T::ComponentBox, T::ComponentSphere]),
            w("size", &[T::ComponentSize], "Shape is Box"),
            w("radius", &[T::ComponentRadius], "Shape is Sphere"),
            f("bus", &[T::AudioBus]),
            f("reverb", &[T::AudioReverb]),
            f("blend_distance", &[T::ReflectionProbeBlend]),
            f("priority", &[T::CameraPriority]),
        ],
    },
    Entry {
        key: "behavior_tree",
        headers: &[],
        purpose: "Runs a Nav Agent by a tree of Selector and Sequence nodes over a blackboard, with no script.",
        fields: &[
            f("blackboard", &[T::BtBlackboard, T::BtAddKey]),
            f("root", &[T::BtTree, T::BtNode, T::BtAddNode, T::BtRemoveNode, T::AiSeconds, T::BtAngle, T::BtEyeHeight, T::BtTargetHeight, T::AudioBlockingLayers,
                T::BtNoiseTag, T::BtMemory,
                T::BtSpotRadius, T::BtSpotCount, T::BtSpotInterval, T::BtRule, T::BtSpotPrefer,
                T::BtSpotRequired, T::BtSpotWeight]),
        ],
    },
    Entry {
        key: "camera",
        headers: &[],
        purpose: "Shows the scene from this object in Game, a part of it, or a render texture.",
        fields: &[
            f("priority", &[T::CameraPriority]),
            f("output", &[T::CameraOutput, T::CameraOutputPrimary, T::CameraOutputOrder, T::CameraOutputExcludeObject]),
            f("view", &[T::CameraMode, T::CameraProjection, T::CameraVerticalFov, T::CameraNearClip, T::CameraFarClip, T::CameraVerticalSize, T::CameraTarget, T::CameraPivotHeight, T::CameraArmDistance, T::CameraElevation, T::CameraProbeRadius, T::CameraRecoverySpeed, T::CameraPlayerLook, T::CameraLookAt, T::CameraLookAtOffset, T::CameraLookAtDamping, T::CameraFollowTarget, T::CameraFollowOffset, T::CameraDeadZone, T::CameraFollowDamping, T::CameraLookAhead, T::CameraFollowBounds, T::CameraBoundsMin, T::CameraBoundsMax, T::CameraFitGroup, T::CameraFitMin, T::CameraFitMax, T::CameraFitMargin, T::CameraFitDamping, T::CameraConfineTo, T::CameraConfineSize, T::CameraPath, T::CameraPathPosition, T::CameraPathTarget, T::CameraPathOffset, T::CameraPathDamping]),
            f("post_processing", &[T::ScenePost, T::CameraPostScene, T::CameraPostOff, T::CameraPostOwn, T::PostVolumeOverride]),
            f("hidden_layers", &[T::CameraCullingLayers]),
        ],
    },
    Entry {
        key: "camera_area",
        headers: &[],
        purpose: "Shows its camera in Play while a target object, or any object with a tag, is inside its box.",
        fields: &[
            f("size", &[T::ComponentSize]),
            f("camera", &[T::CameraAreaCamera]),
            f("target", &[T::CameraAreaTarget]),
            w("tag", &[T::AiTargetTag], "Target is Object with Tag"),
            f("priority", &[T::CameraPriority]),
            f("blend_in", &[T::CameraAreaBlendIn]),
            f("blend_out", &[T::CameraAreaBlendOut]),
        ],
    },
    Entry {
        key: "character_controller",
        headers: &[],
        purpose: "Moves a character by script along the ground and up steps and slopes, stopped by colliders.",
        fields: &[
            f("radius", &[T::ComponentRadius]),
            f("height", &[T::ComponentHeight]),
            f("offset", &[T::ComponentOffset]),
            f("slope_limit_degrees", &[T::ComponentSlopeLimit]),
            f("step_height", &[T::ComponentStepHeight]),
            f("skin_width", &[T::ComponentSkinWidth]),
            f("snap_to_ground", &[T::ComponentSnapToGround]),
        ],
    },
    Entry {
        key: "collider",
        headers: &[],
        purpose: "Gives the object a collision shape that blocks bodies or reports overlaps.",
        fields: &[
            f("role", &[T::ComponentColliderRole, T::ComponentBlocker, T::ComponentSensor]),
            f("offset", &[T::ComponentCenter]),
            f("shape", &[T::ComponentColliderShape, T::ComponentSize, T::ComponentRadius, T::ComponentHeight, T::ColliderConvex, T::ColliderPolygon, T::ColliderPoints, T::ColliderDepth]),
            f("friction", &[T::ColliderFriction]),
            f("bounciness", &[T::ColliderBounciness]),
            f("one_way", &[T::ColliderOneWay, T::ColliderOneWayOff, T::UiUp, T::UiDown, T::UiLeft, T::UiRight]),
            f("material", &[T::ColliderMaterial, T::ColliderMaterialNone]),
        ],
    },
    Entry {
        key: "decal",
        headers: &[],
        purpose: "Projects a texture down onto the opaque surfaces inside a box.",
        fields: &[
            f("texture", &[T::UiTexture]),
            f("color", &[T::UiColor]),
            f("size", &[T::WaterSizeX, T::DecalSizeY, T::WaterSizeZ]),
            f("fade", &[T::DecalFade]),
            f("sorting_layer", &[T::SortingLayer]),
            f("sorting_order", &[T::SpriteSortingOrder]),
            f("normal_texture", &[T::DecalNormalMap]),
            w("normal_strength", &[T::DecalNormalStrength], "Normal Map is set"),
            f("roughness", &[T::Roughness]),
            f("metallic", &[T::Metallic]),
        ],
    },
    Entry {
        key: "line_renderer",
        headers: &[],
        purpose: "Draws a camera-facing ribbon through a list of points: a beam, a rope or a path.",
        fields: &[
            f("points", &[T::LinePoints, T::LineAddPoint, T::LineRemovePoint]),
            f("use_world_space", &[T::LineUseWorldSpace]),
            f("loop", &[T::LineLoop]),
            f("start_width", &[T::RibbonStartWidth]),
            f("end_width", &[T::RibbonEndWidth]),
            f("start_color", &[T::RibbonStartColor]),
            f("end_color", &[T::RibbonEndColor]),
            f("width_curve", &[T::RibbonWidthCurve, T::RibbonWidthMultiplier, T::ScriptCurvePreset, T::ScriptCurveTime, T::ScriptCurveValue, T::ScriptCurveEase]),
            f("gradient", &[T::RibbonUseGradient, T::Gradient, T::GradientAddColor, T::GradientAddAlpha, T::GradientLocation, T::GradientColor, T::GradientAlpha]),
            w("end_cap", &[T::RibbonEndCap, T::RibbonFlat, T::RibbonRound], "Loop is off"),
            f("texture", &[T::UiTexture]),
            w("texture_mode", &[T::RibbonTextureMode, T::RibbonStretch, T::RibbonTile], "a texture is chosen"),
            w("tile_length", &[T::RibbonTileLength], "a texture is chosen and Texture Mode is Tile"),
            w("scroll", &[T::RibbonScroll], "a texture is chosen"),
            f("blend", &[T::ParticleBlend, T::ParticleAlpha, T::ParticleAdditive]),
        ],
    },
    Entry {
        key: "trail_renderer",
        headers: &[],
        purpose: "Leaves a ribbon behind a moving object that fades and narrows over its Time.",
        fields: &[
            f("time", &[T::TrailTime]),
            f("start_width", &[T::RibbonStartWidth]),
            f("end_width", &[T::RibbonEndWidth]),
            f("start_color", &[T::RibbonStartColor]),
            f("end_color", &[T::RibbonEndColor]),
            f("width_curve", &[T::RibbonWidthCurve, T::RibbonWidthMultiplier, T::ScriptCurvePreset, T::ScriptCurveTime, T::ScriptCurveValue, T::ScriptCurveEase]),
            f("gradient", &[T::RibbonUseGradient, T::Gradient, T::GradientAddColor, T::GradientAddAlpha, T::GradientLocation, T::GradientColor, T::GradientAlpha]),
            f("end_cap", &[T::RibbonEndCap, T::RibbonFlat, T::RibbonRound]),
            f("texture", &[T::UiTexture]),
            w("texture_mode", &[T::RibbonTextureMode, T::RibbonStretch, T::RibbonTile], "a texture is chosen"),
            w("tile_length", &[T::RibbonTileLength], "a texture is chosen and Texture Mode is Tile"),
            w("scroll", &[T::RibbonScroll], "a texture is chosen"),
            f("blend", &[T::ParticleBlend, T::ParticleAlpha, T::ParticleAdditive]),
            f("emitting", &[T::TrailEmitting]),
        ],
    },
    Entry {
        key: "foliage",
        headers: &[],
        purpose: "Draws many copies of one mesh painted onto a terrain.",
        fields: &[
            f("geometry", &[T::ComponentGeometry]),
            f("material", &[T::ComponentMaterial]),
            f("placements", &[T::FoliagePlacementCount]),
            f("draw_distance", &[T::FoliageDrawDistance]),
            f("wind_response", &[T::FoliageWindResponse]),
        ],
    },
    Entry {
        key: "breakable",
        headers: &[],
        purpose: "Breaks its object into the pieces of a prefab when something hits it hard enough.",
        fields: &[
            f("strength", &[T::BreakableStrength]),
            f("pieces", &[T::BreakablePieces]),
            f("carry_speed", &[T::BreakableCarrySpeed]),
            f("pieces_last", &[T::BreakablePiecesLast]),
        ],
    },
    Entry {
        key: "force_volume",
        headers: &[],
        purpose: "Pushes every Dynamic Rigid Body whose centre is inside its box: wind, a fan, an updraft or thick air.",
        fields: &[
            f("size", &[T::ComponentSize]),
            f("force", &[T::ForceVolumeForce]),
            f("force_is_acceleration", &[T::ForceVolumeAcceleration]),
            f("falloff", &[T::ForceVolumeFalloff]),
            f("drag", &[T::ForceVolumeDrag]),
        ],
    },
    Entry {
        key: "wind_zone",
        headers: &[],
        purpose: "Blows through the whole scene, a box or a sphere: a fan, a draught or a blast. Moves foliage, particles and Dynamic Rigid Bodies that take wind.",
        fields: &[
            f("shape", &[T::WindZoneShape, T::WindZoneScene, T::WindZoneBox, T::WindZoneSphere]),
            w("size", &[T::ComponentSize], "Shape is Box"),
            w("radius", &[T::WindZoneRadius], "Shape is Sphere"),
            f("outward", &[T::WindZoneOutward]),
            f("strength", &[T::WindZoneStrength]),
            f("gusts", &[T::WindZoneGusts]),
            f("speed", &[T::WindZoneSpeed]),
            w("falloff", &[T::WindZoneFalloff], "Shape is Box or Sphere"),
        ],
    },
    Entry {
        key: "lens_flare",
        headers: &[],
        purpose: "Draws the rings, discs and streaks a bright source throws across the view.",
        fields: &[
            f("intensity", &[T::Intensity]),
            f("color", &[T::UiColor]),
            f("size", &[T::ComponentSize]),
            f("source_radius", &[T::FlareSourceRadius]),
            f("elements", &[T::FlarePreset, T::FlareElements, T::FlareAddElement, T::FlareRemoveElement, T::FlareShape, T::UiTexture, T::UiColor, T::FlareBrightness, T::FlarePosition, T::ComponentSize, T::FlareAngle, T::FlareSoftness]),
        ],
    },
    Entry {
        key: "light_2d",
        headers: &[],
        purpose: "Lights the Lit sprites and tilemaps around it, or all of them.",
        fields: &[
            f("kind", &[T::Light2dKind]),
            f("color", &[T::UiColor]),
            f("intensity", &[T::Intensity]),
            f("inner_radius", &[T::Light2dInnerRadius]),
            f("outer_radius", &[T::Light2dOuterRadius]),
            f("angle", &[T::Light2dAngle]),
            f("sorting_layers", &[T::SortingLayers]),
            f("min_order", &[T::Light2dMinOrder]),
            f("max_order", &[T::Light2dMaxOrder]),
        ],
    },
    Entry {
        key: "joint",
        headers: &[],
        purpose: "Connects a Rigid Body to another body or to a point in the world.",
        fields: &[
            f("kind", &[T::ComponentJointType]),
            f("connected_body", &[T::ComponentConnectedBody, T::ComponentWorldAnchor]),
            f("anchor", &[T::ComponentAnchor]),
            f("connected_anchor", &[T::ComponentConnectedAnchor]),
            w("axis", &[T::ComponentAxis], "Joint Type is Hinge or Slider"),
            w("limits", &[T::ComponentUseLimits, T::ComponentMinLimit, T::ComponentMaxLimit], "Joint Type is Hinge, Slider or Ball"),
            w("rest_length", &[T::ComponentRestLength], "Joint Type is Spring"),
            w("stiffness", &[T::ComponentStiffness], "Joint Type is Spring"),
            w("damping", &[T::ComponentDamping], "Joint Type is Spring"),
            f("collide_connected", &[T::ComponentCollideConnected]),
            w("motor", &[T::JointMotor, T::JointMotorVelocity, T::JointMotorMaxForce], "Joint Type is Hinge or Slider"),
            f("break_force", &[T::JointBreakForce]),
            f("break_torque", &[T::JointBreakTorque]),
        ],
    },
    Entry {
        key: "keep_across_scenes",
        headers: &[],
        purpose: "Carries this object and its children into the next scene a script loads.",
        fields: &[],
    },
    Entry {
        key: "light",
        headers: &[T::LabelCreateLight, T::LabelCreateSpotLight, T::LabelCreateAreaLight, T::LabelCreateDirectionalLight],
        purpose: "Lights the scene from a point, a cone, a rectangle, a disc or one direction, with optional shadows.",
        fields: &[
            f("color", &[T::Color]),
            f("intensity", &[T::Intensity]),
            f("kind", &[T::Shadows, T::Range, T::SpotInnerAngle, T::SpotOuterAngle, T::ComponentColliderShape, T::UiWidth, T::UiHeight, T::ComponentRadius, T::AreaTwoSided, T::Quality]),
            f("affects_layers", &[T::LightAffectsLayers]),
            w("cookie", &[T::LightCookie, T::LightCookieSize], "Kind is Spot or Directional"),
            w("light_shafts", &[T::LightShafts], "Kind is Point or Spot"),
        ],
    },
    Entry {
        key: "light_probe",
        headers: &[],
        purpose: "Stores baked diffuse light for the objects inside its radius.",
        fields: &[
            f("radius", &[T::ReflectionProbeRadius]),
            f("blend_distance", &[T::ReflectionProbeBlend]),
            f("intensity", &[T::ReflectionProbeIntensity]),
            f("sh", &[T::LightProbeState, T::ReflectionProbeBake]),
        ],
    },
    Entry {
        key: "light_probe_volume",
        headers: &[],
        purpose: "Stores baked diffuse light at a grid of probes in a box and blends it across objects inside.",
        fields: &[
            f("size", &[T::ComponentSize]),
            f("probes", &[T::LightProbeVolumeProbes]),
            f("intensity", &[T::ReflectionProbeIntensity]),
            f("blend_distance", &[T::ReflectionProbeBlend]),
            f("baked", &[T::LightProbeState, T::ReflectionProbeBake, T::LightProbeVolumeInside, T::LightProbeVolumeMissing]),
        ],
    },
    Entry {
        key: "look_at",
        headers: &[],
        purpose: "Turns a bone, such as a head, toward a target object in Play, within limits.",
        fields: &[
            f("target", &[T::LookAtTarget]),
            f("forward_axis", &[T::LookAtForwardAxis]),
            f("weight", &[T::LookAtWeight]),
            f("left_right_limit", &[T::LookAtLeftRight]),
            f("up_down_limit", &[T::LookAtUpDown]),
            f("speed", &[T::LookAtSpeed]),
            f("parent_share", &[T::LookAtParentShare]),
        ],
    },
    Entry {
        key: "mesh_renderer",
        headers: &[],
        purpose: "Draws a mesh with a material.",
        fields: &[
            f("geometry", &[T::ComponentGeometry]),
            f("material", &[T::ComponentMaterial]),
            f("tint", &[T::ComponentTint]),
            f("lod_levels", &[T::MeshLods]),
            w("cross_fade", &[T::MeshCrossFade], "Level of Detail has a level"),
            w("shapes", &[T::BlendShapes], "the mesh has blend shapes"),
            f("cast_shadows", &[T::CastShadows]),
            f("static", &[T::MeshStatic]),
        ],
    },
    Entry {
        key: "nav_agent",
        headers: &[],
        purpose: "Walks the object along a path to a destination over the walkable ground.",
        fields: &[
            f("speed", &[T::NavSpeed]),
            f("stopping_distance", &[T::NavStoppingDistance]),
            f("radius", &[T::ComponentRadius]),
            f("max_slope_degrees", &[T::ComponentSlopeLimit]),
            f("avoidance", &[T::NavAvoidance]),
        ],
    },
    Entry {
        key: "nav_link",
        headers: &[],
        purpose: "Lets Nav Agents cross a gap between two points on an arc.",
        fields: &[
            f("start", &[T::NavLinkStart]),
            f("end", &[T::NavLinkEnd]),
            f("bidirectional", &[T::NavLinkBoth]),
            f("arc_height", &[T::NavLinkArc]),
        ],
    },
    Entry {
        key: "nav_area",
        headers: &[],
        purpose: "Makes the ground inside a box cost more or less for Nav Agents to cross, or blocks it.",
        fields: &[
            f("center", &[T::NavAreaCenter]),
            f("size", &[T::NavAreaSize]),
            f("cost", &[T::NavAreaCost]),
            f("blocked", &[T::NavAreaBlocked]),
        ],
    },
    Entry {
        key: "nav_obstacle",
        headers: &[],
        purpose: "Removes the walkable ground under a box or cylinder that moves, so Nav Agents go round it.",
        fields: &[
            f("shape", &[T::ComponentColliderShape, T::ComponentBox, T::NavObstacleCylinder]),
            f("center", &[T::NavAreaCenter]),
            w("size", &[T::ComponentSize], "Shape is Box"),
            w("radius", &[T::ComponentRadius], "Shape is Cylinder"),
            w("height", &[T::ComponentHeight], "Shape is Cylinder"),
            f("move_threshold", &[T::NavObstacleMoveThreshold]),
        ],
    },
    Entry {
        key: "net_sync",
        headers: &[],
        purpose: "Sends this object's position and rotation, and optionally its Animator, to the other games in a network session.",
        fields: &[
            f("send_rate", &[T::NetSendRate]),
            f("interpolate", &[T::NetInterpolate]),
            f("sync_animator", &[T::NetSyncAnimator]),
            f("host_decides", &[T::NetHostDecides]),
            f("send_to", &[T::NetSendTo]),
            w("near_distance", &[T::NetNearDistance], "Send To is Near"),
        ],
    },
    Entry {
        key: "particle_system",
        headers: &[],
        purpose: "Emits and draws many small particles for smoke, sparks, dust and similar effects.",
        fields: &[
            w("duration", &[T::ParticleDuration], MAIN),
            w("looping", &[T::ParticleLooping], MAIN),
            w("play_on_start", &[T::ParticlePlayOnStart], MAIN),
            w("max_particles", &[T::ParticleMaxParticles], MAIN),
            w("simulate_on_gpu", &[T::ParticleGpu], MAIN),
            w("start_lifetime", &[T::ParticleStartLifetime], MAIN),
            w("start_speed", &[T::ParticleStartSpeed], MAIN),
            w("start_size", &[T::ParticleStartSize], MAIN),
            w("start_color", &[T::ParticleStartColor], MAIN),
            w("gravity_modifier", &[T::ParticleGravity], MAIN),
            w("drag", &[T::ParticleDrag], MAIN),
            w("force", &[T::ParticleForce], MAIN),
            w("wind", &[T::WindAmount], MAIN),
            w("simulation_space", &[T::ParticleSimulationSpace, T::ParticleLocal, T::ParticleWorld], MAIN),
            w("emission_rate", &[T::ParticleRate], EMISSION),
            w("bursts", &[T::ParticleAddBurst, T::ParticleTime, T::ParticleCount], EMISSION),
            w("shape", &[T::ParticleShape, T::ParticleAngle, T::ComponentRadius, T::ComponentSize], "the Shape section is open"),
            w("color_over_lifetime", &[T::ParticleColorKey, T::ParticleTime], COLOR_LIFE),
            w("size_over_lifetime", &[T::ParticleStart, T::ParticleEnd], SIZE_LIFE),
            w("size_curve", &[T::ParticleSizeCurve, T::ParticleSizeMultiplier, T::ScriptCurvePreset, T::ScriptCurveTime, T::ScriptCurveValue, T::ScriptCurveEase], SIZE_LIFE),
            w("texture", &[T::UiTexture], RENDERER),
            w("blend", &[T::ParticleBlend, T::ParticleAlpha, T::ParticleAdditive], RENDERER),
            w("collision", &[T::ParticleCollisionEnabled, T::ParticleBounce, T::ParticleLifetimeLoss, T::ParticleRadiusScale], "the Collision section is open"),
            w("sheet_columns", &[T::ParticleSheetColumns], RENDERER),
            w("sheet_rows", &[T::ParticleSheetRows], RENDERER),
            w("sheet_mode", &[T::ParticleSheetMode, T::ParticleSheetLifetime, T::ParticleSheetLoop, T::ParticleSheetRandom], "the Renderer section is open and the sheet has more than one frame"),
            w("sheet_frame_rate", &[T::ParticleSheetFrameRate], "the Renderer section is open and Sheet Mode is Loop"),
            w("start_rotation", &[T::ParticleStartRotation, T::ParticleMin, T::ParticleMax], MAIN),
            w("spin", &[T::ParticleSpin, T::ParticleMin, T::ParticleMax], MAIN),
            w("random_spin_direction", &[T::ParticleSpinDirection], MAIN),
            w("trail", &[T::ParticleTrails, T::ParticleTrailTime, T::ParticleTrailWidth, T::ParticleTrailFade], RENDERER),
            w("mesh", &[T::ParticleRenderAs, T::ParticleBillboard, T::ParticleMesh, T::ComponentGeometry, T::ComponentMaterial, T::CastShadows, T::ParticleTumble], RENDERER),
            w("noise", &[T::ParticleNoiseEnabled, T::ParticleNoiseStrength, T::ParticleNoiseFrequency, T::ParticleNoiseScroll], "the Noise section is open"),
            w("sub_emitters", &[T::ParticleAddSubEmitter, T::ParticleSubTrigger, T::ParticleSubDeath, T::ParticleCollision, T::ParticleSubTarget, T::ParticleCount], "the Sub Emitters section is open"),
        ],
    },
    Entry {
        key: "path",
        headers: &[],
        purpose: "A line through its enabled child objects, in Hierarchy order, that a camera can ride.",
        fields: &[
            f("smooth", &[T::PathSmooth]),
            f("closed", &[T::PathClosed]),
        ],
    },
    Entry {
        key: "path_mesh",
        headers: &[],
        purpose: "Makes a road, track or wall along the Path on its object, drawn by the Mesh Renderer.",
        fields: &[
            f("width", &[T::PathMeshWidth]),
            f("thickness", &[T::PathMeshThickness]),
            f("uv_length", &[T::PathMeshUvLength]),
            f("follow_ground", &[T::PathMeshFollowGround]),
            f("height_offset", &[T::PathMeshHeightOffset]),
        ],
    },
    Entry {
        key: "post_process_volume",
        headers: &[],
        purpose: "Overrides chosen post-processing values while a camera is inside its box, or everywhere.",
        fields: &[
            f("global", &[T::PostVolumeGlobal]),
            w("size", &[T::ComponentSize], "Global is off"),
            w("blend_distance", &[T::ReflectionProbeBlend], "Global is off"),
            f("weight", &[T::PostVolumeWeight]),
            f("priority", &[T::CameraPriority]),
            f("overrides", &[T::ScenePostSsao, T::PostVolumeOverride, T::ScenePostBloom, T::ScenePostTonemapper, T::ScenePostSaturation, T::ScenePostDepthOfField, T::ScenePostAutoExposure, T::ScenePostGrain, T::ScenePostAberration, T::ScenePostMotionBlur, T::ScenePostReflections]),
        ],
    },
    Entry {
        key: "reflection_probe",
        headers: &[],
        purpose: "Gives shiny surfaces inside its radius a reflection of a baked room or an HDR panorama.",
        fields: &[
            f("panorama", &[T::ReflectionProbePanorama, T::ReflectionProbeBake]),
            f("radius", &[T::ReflectionProbeRadius]),
            f("blend_distance", &[T::ReflectionProbeBlend]),
            f("yaw_degrees", &[T::ReflectionProbeYaw]),
            f("intensity", &[T::ReflectionProbeIntensity]),
        ],
    },
    Entry {
        key: "rigid_body",
        headers: &[],
        purpose: "Moves the object under physics: falling, pushed by forces, or driven by script or animation.",
        fields: &[
            f("body_type", &[T::ComponentBodyType]),
            f("mass", &[T::ComponentMass]),
            f("linear_damping", &[T::ComponentLinearDamping]),
            f("angular_damping", &[T::ComponentAngularDamping]),
            f("gravity_scale", &[T::ComponentGravityScale]),
            f("wind", &[T::WindAmount]),
            f("lock_translation", &[T::ComponentFreezePosition, T::ComponentConstrainTo2d]),
            f("lock_rotation", &[T::ComponentFreezeRotation, T::ComponentConstrainTo2d]),
            f("ccd", &[T::ComponentContinuousCollision]),
        ],
    },
    Entry {
        key: "script",
        headers: &[],
        purpose: "Runs a Lua file's callbacks on this object, with its declared properties.",
        fields: &[
            f("binding", &[T::ComponentScriptSource]),
            e("source_kind", &[], "Set when the script is attached; decides whether the Inspector shows its rows."),
            f("movement", &[T::ScriptMovement]),
        ],
    },
    Entry {
        key: "skin",
        headers: &[],
        purpose: "Deforms an imported mesh with the bones of its skeleton.",
        fields: &[
            f("joints", &[T::ComponentJoints]),
            e("inverse_bind_matrices", &[], "Written by import."),
        ],
    },
    Entry {
        key: "sprite_renderer",
        headers: &[],
        purpose: "Draws a flat picture, or one frame of a sprite sheet, in the object's XY plane, and plays its named clips.",
        fields: &[
            f("texture", &[T::UiTexture]),
            f("color", &[T::UiColor]),
            w("size", &[T::UiWidth, T::UiHeight], "no frames are cut"),
            f("flip_x", &[T::SpriteFlipX]),
            f("flip_y", &[T::SpriteFlipY]),
            f("lit", &[T::SpriteLit]),
            f("rig", &[T::Rig2d, T::Rig2dEdit, T::Rig2dCreateBones]),
            w("columns", &[T::SpriteColumns], "no frames are cut"),
            w("rows", &[T::SpriteRows], "no frames are cut"),
            f("frame", &[T::SpriteFrame]),
            f("sorting_layer", &[T::SortingLayer]),
            f("sorting_order", &[T::SpriteSortingOrder]),
            f("animation", &[T::SpriteAnimation, T::SpriteFps, T::SpriteFirstFrame, T::SpriteLastFrame, T::SpriteLoop, T::SpritePlayOnStart]),
            e("sheet_size", &[], "Set by Apply Frames in the Sprite Editor from the sheet's pixel size."),
            e("frames", &[], "Cut in the Sprite Editor, opened with Edit Frames…: Slice Grid, Auto Slice, dragged rectangles and Pivot."),
            w("pixels_per_unit", &[T::SpritePixelsPerUnit], "frames are cut"),
            f("clips", &[T::SpriteClips, T::SpriteClipName, T::SpriteClipFrames, T::SpriteClipFps, T::SpriteClipMode, T::SpriteClipAdd, T::SpriteClipRemove]),
            w("default_clip", &[T::SpriteDefaultClip], "the sprite has a clip"),
        ],
    },
    Entry {
        key: "target_group",
        headers: &[],
        purpose: "Stands for several objects: in Play its object moves to their weighted centre, for a camera to name.",
        fields: &[
            f("members", &[T::TargetGroupAdd, T::TargetGroupObject, T::TargetGroupWeight, T::TargetGroupRadius, T::TargetGroupRemove]),
        ],
    },
    Entry {
        key: "tilemap",
        headers: &[],
        purpose: "Draws a grid of tiles from a tile sheet, painted in the Scene view, with optional collision.",
        fields: &[
            f("texture", &[T::UiTexture]),
            f("columns", &[T::SpriteColumns]),
            f("rows", &[T::SpriteRows]),
            f("cell_size", &[T::TilemapCellSize]),
            f("width", &[T::UiWidth]),
            f("height", &[T::UiHeight]),
            e("cells", &[], "Painted with Paint Tiles and Erase Tiles from the Tile Palette."),
            f("collision", &[T::TilemapCollision]),
            f(
                "layers",
                &[
                    T::TilemapLayers,
                    T::TilemapLayerName,
                    T::TilemapLayerOrder,
                    T::TilemapCollision,
                    T::TilemapLayerAdd,
                    T::TilemapLayerRemove,
                ],
            ),
            w("one_way_tiles", &[T::TilemapOneWayTiles], "Collision is on"),
            f(
                "rule_tiles",
                &[
                    T::TilemapRuleTiles,
                    T::TilemapRuleTileName,
                    T::TilemapRuleTileTop,
                ],
            ),
            f(
                "animated_tiles",
                &[
                    T::TilemapAnimatedTiles,
                    T::TilemapAnimatedFrames,
                    T::TilemapAnimatedFps,
                    T::TilemapAnimatedAdd,
                    T::TilemapAnimatedAddFrame,
                ],
            ),
            f("sorting_layer", &[T::SortingLayer]),
            f("sorting_order", &[T::SpriteSortingOrder]),
            f("lit", &[T::SpriteLit]),
            f("color", &[T::UiColor]),
        ],
    },
    Entry {
        key: "timeline",
        headers: &[],
        purpose: "Plays keyed motion, events, sounds, camera cuts, Animator states, model clips, screen fades, particle effects and other Timelines over time, with no script.",
        fields: &[
            f("duration", &[T::TimelineDuration]),
            f("speed", &[T::NavSpeed]),
            f("play_on_start", &[T::TimelinePlayOnStart]),
            f("looping", &[T::TimelineLoop]),
            f("tracks", &[T::TimelineAddTrack, T::TimelineTrackTarget, T::TimelineKeyTime, T::TimelineEase]),
            f("events", &[T::TimelineEvents, T::TimelineAddEvent, T::TimelineEventName, T::TimelineEventTime, T::TimelineEventValue]),
            f("activations", &[T::TimelineActivations, T::TimelineActivationTarget, T::TimelineActivationStart, T::TimelineActivationEnd]),
            f("audio", &[T::TimelineAudio, T::TimelineAudioSource, T::TimelineCueTime, T::TimelineAudioVolume, T::TimelineAudioTrim, T::TimelineClipLength, T::TimelineClipIn, T::TimelineFadeIn, T::TimelineFadeOut]),
            f("camera_cuts", &[T::TimelineCameraCuts, T::TimelineCutCamera, T::TimelineCueTime, T::TimelineCutBlend]),
            f("animations", &[T::TimelineAnimations, T::TimelineAnimationAnimator, T::TimelineAnimationState, T::TimelineCueTime, T::TimelineAnimationCrossfade]),
            f("clips", &[T::TimelineClips, T::TimelineAnimationAnimator, T::TimelineClipClip, T::TimelineCueTime, T::TimelineClipLength, T::TimelineClipIn, T::TimelineClipSpeed]),
            f("property_tracks", &[T::TimelinePropertyTracks, T::TimelinePropertyComponent, T::TimelinePropertyField, T::TimelineAddPropertyTrack]),
            f("fades", &[T::TimelineFades, T::TimelineAddFade, T::TimelineFadeDirection, T::TimelineActivationStart, T::TimelineActivationEnd, T::TimelineFadeColor, T::TimelineEase]),
            f("effects", &[T::TimelineEffects, T::TimelineAddEffect, T::TimelineEffectSystem, T::TimelineActivationStart, T::TimelineSetEnd, T::TimelineActivationEnd]),
            f("timelines", &[T::TimelineNested, T::TimelineAddNested, T::TimelineNestedTimeline, T::TimelineActivationStart, T::TimelineSetEnd, T::TimelineActivationEnd]),
            w("sequence", &[T::TimelineFile, T::TimelineSaveAsFile], "playing a Timeline file"),
            w("bindings", &[T::TimelineSlots], "playing a Timeline file"),
        ],
    },
    Entry {
        key: "two_bone_ik",
        headers: &[],
        purpose: "Bends a bone's parent and grandparent so the bone reaches a target in Play.",
        fields: &[
            f("target", &[T::TwoBoneIkTarget]),
            f("pole", &[T::TwoBoneIkPole]),
            f("weight", &[T::TwoBoneIkWeight]),
            f("match_rotation", &[T::TwoBoneIkMatchRotation]),
            f("stick_to_ground", &[T::TwoBoneIkStickToGround, T::TwoBoneIkReachUp, T::TwoBoneIkReachDown, T::TwoBoneIkLiftedAbove, T::TwoBoneIkHips]),
        ],
    },
    Entry {
        key: "ui_button",
        headers: &[],
        purpose: "Makes a Game UI element a button that a player clicks or activates with the keyboard or a gamepad.",
        fields: &[
            f("interactable", &[T::UiInteractable]),
            TINTS[0], TINTS[1], TINTS[2], TINTS[3],
        ],
    },
    Entry {
        key: "ui_canvas",
        headers: &[],
        purpose: "Is the root of a Game UI drawn over the game view or on a flat surface in the world, scaled from a reference height.",
        fields: &[
            f("sort_order", &[T::UiSortOrder]),
            f("reference_height", &[T::UiReferenceHeight]),
            w("safe_area", &[T::UiSafeArea], "Space is Screen"),
            f("mirror_right_to_left", &[T::UiMirror]),
            f("world", &[T::UiSpace, T::UiWidth, T::UiHeight, T::UiPixelsPerMetre, T::UiFaceCamera, T::DoubleSided, T::UiReach, T::UiBlockedBy]),
        ],
    },
    Entry {
        key: "ui_on_screen_control",
        headers: &[],
        purpose: "Is a stick or a button on a Game UI that feeds an Input Action, for a finger or the mouse.",
        fields: &[
            f("control", &[T::UiOnScreenKind]),
            f("action", &[T::UiOnScreenAction]),
            f("color", &[T::UiColor]),
            f("active_color", &[T::UiActiveColor]),
            f("touch_only", &[T::UiTouchOnly]),
        ],
    },
    Entry {
        key: "ui_dropdown",
        headers: &[],
        purpose: "Lets a player choose one of a list of options that opens over a Game UI.",
        fields: &[
            f("interactable", &[T::UiInteractable]),
            f("options", &[T::UiAddOption, T::UiOptionNumber, T::UiOptionKey, T::UiRemoveOption]),
            f("value", &[T::UiDropdownValue]),
            f("font_size", &[T::UiFontSize]),
            f("text_color", &[T::UiTextColor]),
            f("list_color", &[T::UiListColor]),
            f("highlight_color", &[T::UiHighlightColor]),
            TINTS[0], TINTS[1], TINTS[2], TINTS[3],
        ],
    },
    Entry {
        key: "ui_image",
        headers: &[],
        purpose: "Draws a texture or a solid rectangle in a Game UI, optionally partly filled like a bar.",
        fields: &[
            f("texture", &[T::UiTexture, T::UiNoTexture]),
            f("color", &[T::UiColor]),
            f("fill", &[T::UiFill]),
            f("fill_direction", &[T::UiFillDirection, T::UiLeft, T::UiRight, T::UiUp, T::UiDown]),
            f("draw_as", &[T::UiDrawAs, T::UiDrawSimple, T::UiDrawSliced]),
            w("border", &[T::UiBorderLeft, T::UiBorderRight, T::UiBorderTop, T::UiBorderBottom], "Draw As is Sliced"),
            w("fill_center", &[T::UiFillCenter], "Draw As is Sliced"),
        ],
    },
    Entry {
        key: "ui_input_field",
        headers: &[],
        purpose: "Lets a player type one line of text into a Game UI.",
        fields: &[
            f("interactable", &[T::UiInteractable]),
            f("text", &[T::UiFieldValue]),
            f("placeholder", &[T::UiPlaceholder]),
            f("max_length", &[T::UiMaxLength]),
            f("font_size", &[T::UiFontSize]),
            f("text_color", &[T::UiTextColor]),
            f("placeholder_color", &[T::UiPlaceholderColor]),
            TINTS[0], TINTS[1], TINTS[2], TINTS[3],
            f("font", &[T::UiFont, T::UiFontDefault]),
        ],
    },
    Entry {
        key: "ui_layout",
        headers: &[],
        purpose: "Places its children in a column, a row or a grid, and can scroll them.",
        fields: &[
            f("direction", &[T::UiLayoutDirection, T::UiLayoutVertical, T::UiLayoutHorizontal, T::UiLayoutGrid]),
            w("columns", &[T::UiLayoutColumns], "Direction is Grid"),
            w("cell_size", &[T::UiLayoutCellWidth, T::UiLayoutCellHeight], "Direction is Grid"),
            f("spacing", &[T::UiLayoutSpacing]),
            f("padding", &[T::UiLayoutPaddingLeft, T::UiLayoutPaddingTop, T::UiLayoutPaddingRight, T::UiLayoutPaddingBottom]),
            f("scroll", &[T::UiLayoutScroll]),
            w("child_align", &[T::UiLayoutChildAlign, T::UiLayoutStretch, T::UiLayoutStart, T::UiLayoutCenter, T::UiLayoutEnd], "Direction is not Grid"),
        ],
    },
    Entry {
        key: "ui_rect",
        headers: &[],
        purpose: "Places a Game UI element inside its parent with anchors and offsets.",
        fields: &[
            f("anchor_min", &[T::UiAnchors]),
            f("anchor_max", &[T::UiAnchors]),
            f("offset_min", &[T::UiPosX, T::UiPosY, T::UiWidth, T::UiHeight, T::UiLeft, T::UiBottom]),
            f("offset_max", &[T::UiPosX, T::UiPosY, T::UiWidth, T::UiHeight, T::UiRight, T::UiTop]),
            f("opacity", &[T::UiOpacity]),
            f("clip_children", &[T::UiClipChildren]),
            f("follow", &[T::UiFollow]),
        ],
    },
    Entry {
        key: "ui_slider",
        headers: &[],
        purpose: "Lets a player drag or step a value between a minimum and a maximum.",
        fields: &[
            f("interactable", &[T::UiInteractable]),
            f("min_value", &[T::UiMinValue]),
            f("max_value", &[T::UiMaxValue]),
            f("value", &[T::UiValue]),
            f("whole_numbers", &[T::UiWholeNumbers]),
            f("direction", &[T::UiDirection, T::UiLeft, T::UiRight, T::UiUp, T::UiDown]),
            f("fill_color", &[T::UiFillColor]),
            f("handle_color", &[T::UiHandleColor]),
            TINTS[0], TINTS[1], TINTS[2], TINTS[3],
        ],
    },
    Entry {
        key: "ui_text",
        headers: &[],
        purpose: "Draws text in a Game UI, optionally replaced by a translation in Play.",
        fields: &[
            f("text", &[T::UiCaption]),
            f("key", &[T::UiLocalizationKey]),
            f("font_size", &[T::UiFontSize]),
            f("color", &[T::UiColor]),
            f("align_x", &[T::UiHorizontalAlignment, T::UiLeft, T::UiCenter, T::UiRight, T::UiLanguageStart]),
            f("align_y", &[T::UiVerticalAlignment, T::UiTop, T::UiCenter, T::UiBottom]),
            f("wrap", &[T::UiWrap]),
            f("font", &[T::UiFont, T::UiFontDefault]),
            f("rich_text", &[T::UiRich]),
            w("bold_font", &[T::UiBoldFont, T::UiFontDefault], "Rich Text is on"),
            w("italic_font", &[T::UiItalicFont, T::UiFontDefault], "Rich Text is on"),
            f("fit_width", &[T::UiFitWidth]),
            f("fit_height", &[T::UiFitHeight]),
            w("fit_padding", &[T::UiFitPaddingX, T::UiFitPaddingY], "Fit Width or Fit Height is on"),
            w("fit_parent", &[T::UiFitParent], "Fit Width or Fit Height is on"),
        ],
    },
    Entry {
        key: "ui_toggle",
        headers: &[],
        purpose: "Is a checkbox a player turns on and off, alone or as one choice of a group.",
        fields: &[
            f("interactable", &[T::UiInteractable]),
            f("is_on", &[T::UiIsOn]),
            f("group", &[T::UiToggleGroup]),
            f("check_color", &[T::UiCheckColor]),
            TINTS[0], TINTS[1], TINTS[2], TINTS[3],
        ],
    },
    Entry {
        key: "vehicle",
        headers: &[],
        purpose: "Turns a Dynamic Rigid Body into a car on ray-cast wheels with springs.",
        fields: &[
            f("max_engine_force", &[T::VehicleEngineForce]),
            f("max_brake_force", &[T::VehicleBrakeForce]),
            f("max_steer_degrees", &[T::VehicleSteer]),
            f("wheels", &[T::VehicleAddWheel, T::VehicleWheelObject, T::VehicleWheelPosition, T::VehicleWheelRadius, T::VehicleWheelRestLength, T::VehicleWheelStiffness, T::VehicleWheelDamping, T::VehicleWheelGrip, T::VehicleWheelSteers, T::VehicleWheelDrives]),
            f("engine", &[T::VehicleEngine, T::VehicleIdleRpm, T::VehicleMaxRpm, T::VehicleTorqueCurve, T::VehicleAddGear, T::VehicleRemoveGear, T::VehicleReverseRatio, T::VehicleFinalDrive, T::VehicleShiftUpRpm, T::VehicleShiftDownRpm, T::VehicleShiftTime]),
        ],
    },
    Entry {
        key: "water",
        headers: &[],
        purpose: "Draws a lit, see-through water surface with waves that can float bodies.",
        fields: &[
            f("size", &[T::WaterSizeX, T::WaterSizeZ]),
            f("color", &[T::Color]),
            f("deep_color", &[T::WaterDeepColor]),
            f("clarity", &[T::WaterClarity]),
            f("shore_fade", &[T::WaterShoreFade]),
            f("opacity", &[T::WaterOpacity]),
            f("smoothness", &[T::WaterSmoothness]),
            f("wave_height", &[T::WaterWaveHeight]),
            f("wave_length", &[T::WaterWaveLength]),
            f("wave_speed", &[T::WaterWaveSpeed]),
            f("direction", &[T::WaterDirection]),
            f("foam", &[T::WaterFoam]),
            f("foam_color", &[T::WaterFoamColor]),
            f("whitecaps", &[T::WaterWhitecaps]),
            f("buoyancy", &[T::WaterBuoyancy]),
            f("drag", &[T::WaterDrag]),
            f("depth", &[T::WaterDepth]),
            f("underwater", &[T::WaterUnderwater]),
            f("underwater_color", &[T::WaterUnderwaterColor]),
            f("underwater_visibility", &[T::WaterVisibility]),
            f("underwater_distortion", &[T::WaterDistortion]),
        ],
    },
    Entry {
        key: "world_part",
        headers: &[],
        purpose: "Brings a scene into Play while the camera, or a chosen object, is near its box, and takes it away when far.",
        fields: &[
            f("scene", &[T::WorldPartScene, T::OpenBeside]),
            f("center", &[T::ComponentCenter]),
            f("size", &[T::ComponentSize]),
            f("load_distance", &[T::WorldPartLoad]),
            f("unload_distance", &[T::WorldPartUnload]),
            f("from", &[T::WorldPartFrom]),
        ],
    },
];

/// One component of every catalog type, as the Inspector would show it.
pub(crate) fn samples() -> Vec<Component> {
    use AddComponent as A;
    let mut samples: Vec<Component> = [
        A::AudioSource,
        A::AudioListener,
        A::KeepAcrossScenes,
        A::ParticleSystem,
        A::SpriteRenderer,
        A::Tilemap,
        A::Water,
        A::ForceVolume,
        A::WindZone,
        A::Breakable,
        A::Decal,
        A::LensFlare,
        A::Light2d,
        A::LineRenderer,
        A::TrailRenderer,
        A::TwoBoneIk,
        A::LookAt,
        A::Vehicle,
        A::UiCanvas,
        A::UiRect,
        A::UiText,
        A::UiImage,
        A::UiButton,
        A::UiSlider,
        A::UiToggle,
        A::UiDropdown,
        A::UiOnScreenControl,
        A::UiInputField,
        A::UiLayout,
        A::NavAgent,
        A::NavLink,
        A::NavArea,
        A::NavObstacle,
        A::AiController,
        A::BehaviorTree,
        A::NetSync,
        A::Timeline,
        A::MeshRenderer,
        A::Foliage,
        A::Collider,
        A::RigidBody,
        A::Joint,
        A::CharacterController,
        A::Camera,
        A::Light,
        A::SpotLight,
        A::AreaLight,
        A::DirectionalLight,
        A::ReflectionProbe,
        A::LightProbe,
        A::LightProbeVolume,
        A::AudioReverbZone,
        A::PostProcessVolume,
        A::CameraArea,
        A::AnimationPlayer,
        A::Path,
        A::PathMesh,
        A::TargetGroup,
        A::WorldPart,
    ]
    .into_iter()
    .map(|add| add.instance("sample".into()).kind)
    .collect();
    samples.push(
        A::Script {
            source: "motion".into(),
            owner: "center".into(),
        }
        .instance("sample".into())
        .kind,
    );
    samples.push(Component::Animator {
        binding: rot_scene::AnimationBinding {
            clip: "idle".into(),
            looping: true,
            targets: Default::default(),
        },
        start_playback: Default::default(),
        playback_speed: 1.0,
        state_machine: None,
        root_motion: None,
    });
    samples.push(Component::Skin {
        joints: vec!["center".into()],
        inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
    });
    samples
}

fn entry(key: &str) -> &'static Entry {
    ENTRIES
        .iter()
        .find(|entry| entry.key == key)
        .unwrap_or_else(|| panic!("no reference entry for {key}"))
}

fn heading_of(key: &str) -> Text {
    let sample = samples()
        .into_iter()
        .find(|sample| type_key(sample) == key)
        .unwrap_or_else(|| panic!("no sample for {key}"));
    heading(&sample)
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn default_cell(field: &Value) -> String {
    match field.get("default") {
        None => "Required".into(),
        Some(Value::Null) => "None".into(),
        Some(value) => {
            let text = value.to_string();
            if text.len() > 60 {
                "Long; see `topic:components`".into()
            } else {
                format!("`{}`", cell(&text))
            }
        }
    }
}

fn labels(labels: &[Text]) -> String {
    let mut seen = Vec::new();
    for label in labels {
        if !seen.contains(&label.plain()) {
            seen.push(label.plain());
        }
    }
    seen.join(", ")
}

pub(crate) fn reference_markdown() -> String {
    let catalog = catalog();
    let mut page = String::from(
        "# Component reference\n\n\
         <!-- Generated from crates/rot-scene/src/component_catalog.rs and the Inspector's labels. \
         Do not edit by hand. Regenerate with: ",
    );
    page.push_str(BLESS);
    page.push_str(
        " -->\n\n\
         Every component you can add in the **Inspector**, in alphabetical order of its \
         heading. **Open Help** in a component header's menu opens its entry here.\n\n\
         The first column is the label the Inspector shows; a field with several rows or \
         choices lists them all. The second is the field's name in a `.scene.json` file and \
         in the `topic:components` reference an AI app reads through `rot_tools`. Every \
         component also has `id` and `type`, which the Inspector does not show, and \
         `enabled`, the check box in its header. Range is the catalog's own note.\n\n",
    );
    let mut order: Vec<_> = COMPONENT_TYPES
        .iter()
        .map(|key| (heading_of(key).plain(), *key))
        .collect();
    order.sort();
    for (heading, key) in order {
        let entry = entry(key);
        page.push_str(&format!("## {heading}\n\n"));
        let headers = if entry.headers.is_empty() {
            format!("**{heading}**")
        } else {
            entry
                .headers
                .iter()
                .map(|header| format!("**{}**", header.plain()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        page.push_str(&format!(
            "{} Inspector header: {headers}. Catalog type: `{key}`.\n\n",
            entry.purpose
        ));
        if entry.fields.is_empty() {
            page.push_str("It has no settings.\n\n");
            continue;
        }
        page.push_str(
            "| Inspector | Field | Type | Range | Default |\n| --- | --- | --- | --- | --- |\n",
        );
        for field in entry.fields {
            let value = &catalog[key][field.key];
            let label = match field.shown {
                Always => labels(field.labels),
                When(condition) => format!("{} (when {condition})", labels(field.labels)),
                Elsewhere(how) => format!("Not a row. {how}"),
            };
            page.push_str(&format!(
                "| {} | `{}` | {} | {} | {} |\n",
                cell(&label),
                field.key,
                cell(value["kind"].as_str().unwrap_or("")),
                cell(value["range"].as_str().unwrap_or("")),
                default_cell(value)
            ));
        }
        page.push('\n');
    }
    page.truncate(page.trim_end().len());
    page.push('\n');
    page
}

fn page_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(PAGE)
}

#[test]
fn component_reference_matches_the_catalog() {
    let catalog = catalog();
    let types: Vec<_> = ENTRIES.iter().map(|entry| entry.key).collect();
    let mut sorted = types.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted, COMPONENT_TYPES,
        "one reference entry per catalog type"
    );
    let mut sampled: Vec<_> = samples().iter().map(type_key).collect();
    sampled.sort_unstable();
    sampled.dedup();
    assert_eq!(sampled, COMPONENT_TYPES, "one sample per catalog type");
    for sample in samples() {
        let wire = serde_json::to_value(rot_scene::component_scene::ComponentInstance {
            id: "sample".into(),
            enabled: true,
            kind: sample.clone(),
        })
        .unwrap();
        assert_eq!(
            wire["type"],
            type_key(&sample),
            "type_key matches the scene file"
        );
    }
    for entry in ENTRIES {
        let mut keys: Vec<_> = entry.fields.iter().map(|field| field.key).collect();
        keys.sort_unstable();
        let mut expected: Vec<_> = catalog[entry.key]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|key| !matches!(*key, "id" | "enabled" | "type"))
            .collect();
        expected.sort_unstable();
        assert_eq!(keys, expected, "{} fields", entry.key);
    }
    let expected = reference_markdown();
    if std::env::var_os("ROT_BLESS").is_some() {
        std::fs::write(page_path(), &expected).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(page_path()).unwrap_or_default(),
        expected,
        "{PAGE} is generated and stale; run {BLESS}"
    );
}

#[test]
fn component_reference_open_help_reaches_every_heading() {
    let page = std::fs::read_to_string(page_path()).expect("generated reference");
    let anchors = rot_support::docs::heading_anchors(&page);
    let mut unique = anchors.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), anchors.len(), "no heading repeats");
    let corpus = rot_support::docs::corpus();
    let embedded = rot_support::docs::page_index(REFERENCE_PATH).expect("an embedded page");
    for sample in samples() {
        let fragment = anchor(&sample);
        assert!(
            anchors.contains(&fragment),
            "{} opens #{fragment}, which {PAGE} lacks",
            type_key(&sample)
        );
        assert!(corpus.find(embedded, &fragment).is_some(), "{fragment}");
    }
    assert!(Text::ComponentOpenHelp.plain().chars().count() <= 80);
}

/// The guide pages whose bold labels must be the editor's own words.
const GUIDE_PAGES: &[&str] = &[
    "ui",
    "audio",
    "particles",
    "terrain",
    "2d",
    "timeline",
    "input",
    "localization",
];

/// Bold words in those pages that are not editor strings, and why.
const NOT_EDITOR_LABELS: &[(&str, &str)] = &[
    ("Escape", "a keyboard key"),
    ("Shift", "a keyboard key"),
    ("Master", "a bus every project has"),
    ("Music", "a bus every project has"),
    ("SFX", "a bus every project has"),
    (
        "On Button Pressed",
        "a Visual Script event: \"On \" and the title in rot-assets visual_script.rs",
    ),
    (
        "On Button Released",
        "a Visual Script event: \"On \" and the title in rot-assets visual_script.rs",
    ),
    (
        "On Button Triggered",
        "a Visual Script event: \"On \" and the title in rot-assets visual_script.rs",
    ),
];

/// Bold object names, each checked against the sample scene the page opens.
const SAMPLE_OBJECTS: &[(&str, &str)] = &[
    ("Status Card", "canvas-design/arrange-hud.scene.json"),
    ("Action Group", "canvas-design/arrange-hud.scene.json"),
    ("Harbor Cue", "harbor-bell/harbor-bell.scene.json"),
    ("Fountain", "particle-collision/fountain.scene.json"),
    ("Floor", "particle-collision/fountain.scene.json"),
    ("Flame", "particle-collision/brazier.scene.json"),
    ("Sparks", "particle-collision/brazier.scene.json"),
    ("Launcher", "particle-collision/fireworks.scene.json"),
    ("Burst", "particle-collision/fireworks.scene.json"),
    ("Smoke", "particle-collision/fireworks.scene.json"),
    ("Blast", "particle-collision/quarry.scene.json"),
    ("Level", "platformer-2d/platformer.scene.json"),
    ("Runner", "platformer-2d/platformer.scene.json"),
    ("Ledge", "platformer-2d/platformer.scene.json"),
    ("Switch", "platformer-2d/platformer.scene.json"),
    ("Gate", "platformer-2d/platformer.scene.json"),
    ("Ramp", "platformer-2d/platformer.scene.json"),
    ("Backdrop", "platformer-2d/platformer.scene.json"),
    ("Back Room", "platformer-2d/platformer.scene.json"),
    ("Room Camera", "platformer-2d/platformer.scene.json"),
    ("Director", "timeline/lift-and-door.scene.json"),
    ("Walker", "harbor-bell/harbor-bell.scene.json"),
    ("Boathouse", "harbor-bell/harbor-bell.scene.json"),
    ("Motorboat", "harbor-bell/harbor-bell.scene.json"),
    ("Radio", "harbor-bell/harbor-bell.scene.json"),
    ("Sea Wall", "harbor-bell/harbor-bell.scene.json"),
];

/// The sample scene that holds an object with this name, if the label is one.
fn sample_object(label: &str) -> Option<&'static str> {
    let (_, scene) = SAMPLE_OBJECTS.iter().find(|(name, _)| *name == label)?;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content")
        .join(scene);
    let file: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    file["scene"]["objects"]
        .as_array()?
        .iter()
        .any(|object| object["name"] == label)
        .then_some(*scene)
}

#[test]
fn component_reference_bus_names_are_the_default_buses() {
    let buses = rot_scene::audio_mixer::AudioMixerSettings::default();
    let names: Vec<_> = buses.buses.iter().map(|bus| bus.name.as_str()).collect();
    for (label, reason) in NOT_EDITOR_LABELS {
        if reason.contains("bus") {
            assert!(
                names.contains(label),
                "{label} is not a default bus: {names:?}"
            );
        }
    }
}

/// Each bold span outside code, split at menu arrows.
fn bold_labels(page: &str) -> Vec<String> {
    let prose = page.split("```").step_by(2).collect::<Vec<_>>().join("\n");
    let mut labels = Vec::new();
    for paragraph in prose.split("\n\n") {
        let paragraph = paragraph
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ");
        let outside_code: String = paragraph
            .split('`')
            .step_by(2)
            .collect::<Vec<_>>()
            .join(" ");
        for (index, span) in outside_code.split("**").enumerate() {
            if index % 2 == 1 {
                labels.extend(span.split('→').map(|part| part.trim().to_owned()));
            }
        }
    }
    labels
}

fn editor_label(label: &str) -> bool {
    Text::ALL.iter().any(|text| {
        let plain = text.plain();
        plain == label || plain.strip_suffix('…') == Some(label)
    })
}

#[test]
fn component_reference_guide_labels_are_editor_strings() {
    let mut unmatched = Vec::new();
    let mut matched = 0;
    for name in GUIDE_PAGES {
        let path = page_path().with_file_name(format!("{name}.md"));
        let page = std::fs::read_to_string(&path).unwrap();
        for label in bold_labels(&page) {
            if editor_label(&label) {
                matched += 1;
            } else if let Some(scene) = sample_object(&label) {
                eprintln!("{name}.md: **{label}** is an object in {scene}");
            } else if let Some((_, reason)) =
                NOT_EDITOR_LABELS.iter().find(|(known, _)| *known == label)
            {
                eprintln!("{name}.md: **{label}** is not an editor string: {reason}");
            } else {
                unmatched.push(format!("{name}.md: **{label}**"));
            }
        }
    }
    eprintln!("{matched} bold labels match editor strings");
    assert!(
        unmatched.is_empty(),
        "bold labels that are not editor strings; fix the page or list the reason: {unmatched:#?}"
    );
}
