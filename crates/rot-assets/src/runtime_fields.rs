//! The component fields a game can read and set while it runs: one entry per
//! field, naming the component by its catalog `type` and the field by its
//! catalog name, with the Lua that reads and sets it and where a write lands.
//!
//! Visual Script's Component Property value and Set Component Property action
//! use this table. Tests in `rot-scene` check every entry's kind and range
//! against the component catalog, and tests in `rot-behavior` check every
//! entry's getter and setter against the Lua API and where its writes land.
//! The catalog lives in `rot-scene`, which this crate cannot read, so an entry
//! states the kind and range the catalog gives and those tests hold the two
//! together.

/// What a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// A number; the catalog kind `number`.
    Number,
    /// A whole number; the catalog kind `integer`.
    Whole,
    /// A toggle; the catalog kind `boolean`.
    Toggle,
    /// A colour of three or four channels; read and set as `[r, g, b]`.
    Color,
    /// Text; the catalog kind `string`.
    Text,
}

/// How Lua sets a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setter {
    /// A method taking the value: `light:set_intensity(2)`.
    Method(&'static str),
    /// Assigning to the getter's property: `animator.enabled = false`.
    Assign,
}

/// Where a write lands at runtime: the place the Lua setter stages it and the
/// tick commits it. A Timeline track for the field writes to the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WriteLands {
    /// `RuntimeVisualOverrides::lights`.
    LightOverride,
    /// `RuntimeVisualOverrides::flares`.
    FlareOverride,
    /// `RuntimeVisualOverrides::lights_2d`.
    Light2dOverride,
    /// `RuntimeVisualOverrides::meshes`.
    MeshOverride,
    /// `RuntimeVisualOverrides::camera_fovs`.
    CameraFov,
    /// `RuntimeVisualOverrides::camera_lenses`: clip planes and
    /// orthographic size.
    CameraLens,
    /// The runtime cameras' priorities and enabled flags.
    CameraState,
    /// `RuntimeVisualOverrides::ui`, a `game_ui::UiOverride` per component.
    UiOverride,
    /// An `AudioCommand` for the sound source.
    SoundCommand,
    /// A sprite animation command.
    SpriteCommand,
    /// A particle and trail command.
    TrailCommand,
    /// A Nav Agent command.
    NavAgentCommand,
    /// A Navigation Area or Navigation Obstacle command.
    NavAreaCommand,
    /// A Timeline or Animation Player command.
    TimelineCommand,
    /// The Animators switched on or off.
    AnimatorSwitch,
    /// The Two Bone IK and Look At weights.
    IkWeight,
}

/// One field a game can read and set while it runs.
#[derive(Debug, PartialEq)]
pub struct RuntimeField {
    /// The component's `type` in scene files and the component catalog.
    pub component: &'static str,
    /// The component as the Inspector names it.
    pub component_title: &'static str,
    /// The kind Lua's `Object:component(kind)` takes.
    pub lua_kind: &'static str,
    /// The field's name in the component catalog; a nested field is dotted.
    pub field: &'static str,
    /// The field in words, for the editor.
    pub label: &'static str,
    /// What it holds, as the catalog says.
    pub kind: ValueKind,
    /// The Lua property that reads it.
    pub read: &'static str,
    /// How Lua sets it.
    pub write: Setter,
    /// The inclusive range a number, or each channel of a colour, is held
    /// to, as the catalog says.
    pub range: Option<(f64, f64)>,
    /// Where a write lands.
    pub lands: WriteLands,
}

impl RuntimeField {
    /// The Lua method that sets the field, or `None` when Lua assigns it.
    pub fn method(&self) -> Option<&'static str> {
        match self.write {
            Setter::Method(name) => Some(name),
            Setter::Assign => None,
        }
    }
}

type Component = (&'static str, &'static str, &'static str);

const fn entry(
    component: Component,
    (field, label): (&'static str, &'static str),
    kind: ValueKind,
    (read, write): (&'static str, Setter),
    range: Option<(f64, f64)>,
    lands: WriteLands,
) -> RuntimeField {
    RuntimeField {
        component: component.0,
        component_title: component.1,
        lua_kind: component.2,
        field,
        label,
        kind,
        read,
        write,
        range,
        lands,
    }
}

const fn method(name: &'static str) -> Setter {
    Setter::Method(name)
}

const LIGHT: Component = ("light", "Light", "Light");
const LENS_FLARE: Component = ("lens_flare", "Lens Flare", "LensFlare");
const LIGHT_2D: Component = ("light_2d", "Light 2D", "Light2D");
const MESH_RENDERER: Component = ("mesh_renderer", "Mesh Renderer", "MeshRenderer");
const AUDIO_SOURCE: Component = ("audio_source", "Audio Source", "AudioSource");
const UI_IMAGE: Component = ("ui_image", "Image", "UiImage");
const UI_TEXT: Component = ("ui_text", "Text", "UiText");
const CAMERA: Component = ("camera", "Camera", "Camera");
const SPRITE: Component = ("sprite_renderer", "Sprite Renderer", "SpriteRenderer");
const TRAIL: Component = ("trail_renderer", "Trail Renderer", "TrailRenderer");
const UI_BUTTON: Component = ("ui_button", "Button", "UiButton");
const UI_SLIDER: Component = ("ui_slider", "Slider", "UiSlider");
const UI_TOGGLE: Component = ("ui_toggle", "Toggle", "UiToggle");
const UI_INPUT: Component = ("ui_input_field", "Input Field", "UiInputField");
const UI_DROPDOWN: Component = ("ui_dropdown", "Dropdown", "UiDropdown");
const UI_RECT: Component = ("ui_rect", "Rect Transform", "UiRect");
const NAV_AGENT: Component = ("nav_agent", "Nav Agent", "NavAgent");
const NAV_AREA: Component = ("nav_area", "Navigation Area", "NavArea");
const NAV_OBSTACLE: Component = ("nav_obstacle", "Navigation Obstacle", "NavObstacle");
const TIMELINE: Component = ("timeline", "Timeline", "Timeline");
const ANIMATION_PLAYER: Component = ("animation_player", "Animation Player", "AnimationPlayer");
const ANIMATOR: Component = ("animator", "Animator", "Animator");
const TWO_BONE_IK: Component = ("two_bone_ik", "Two Bone IK", "TwoBoneIk");
const LOOK_AT: Component = ("look_at", "Look At", "LookAt");

const UNIT: Option<(f64, f64)> = Some((0.0, 1.0));
/// A Rect Transform's position or size in reference units, as
/// `UiRect:set_position` and `set_size` take them.
const PIXELS: Option<(f64, f64)> = Some((-1_000_000.0, 1_000_000.0));

/// Fields a Rect Transform shows that its file stores as anchors and offsets:
/// its centre and size beyond the anchors, one number each. They have no
/// catalog entry of their own.
pub const RECT_PLACEMENT: &[&str] = &["position.x", "position.y", "size.x", "size.y"];

use ValueKind::{Color, Number, Text, Toggle, Whole};
use WriteLands::*;

/// Every field, grouped by component in menu order, each component's fields
/// in the catalog's order.
pub const RUNTIME_FIELDS: &[RuntimeField] = &[
    entry(
        LIGHT,
        ("color", "Color"),
        Color,
        ("color", method("set_color")),
        UNIT,
        LightOverride,
    ),
    entry(
        LIGHT,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        LightOverride,
    ),
    entry(
        LIGHT,
        ("intensity", "Intensity"),
        Number,
        ("intensity", method("set_intensity")),
        Some((0.0, 16.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("kind.range", "Range"),
        Number,
        ("range", method("set_range")),
        Some((0.1, 10000.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("kind.outer_degrees", "Spot Angle"),
        Number,
        ("spot_angle", method("set_spot_angle")),
        Some((1.0, 90.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("kind.shape.width", "Width"),
        Number,
        ("width", method("set_width")),
        Some((0.01, 1000.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("kind.shape.height", "Height"),
        Number,
        ("height", method("set_height")),
        Some((0.01, 1000.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("kind.shape.radius", "Radius"),
        Number,
        ("radius", method("set_radius")),
        Some((0.01, 500.0)),
        LightOverride,
    ),
    entry(
        LIGHT,
        ("light_shafts", "Light Shafts"),
        Toggle,
        ("light_shafts", method("set_light_shafts")),
        None,
        LightOverride,
    ),
    entry(
        LENS_FLARE,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        FlareOverride,
    ),
    entry(
        LENS_FLARE,
        ("intensity", "Intensity"),
        Number,
        ("intensity", method("set_intensity")),
        Some((0.0, 100.0)),
        FlareOverride,
    ),
    entry(
        LIGHT_2D,
        ("color", "Color"),
        Color,
        ("color", method("set_color")),
        UNIT,
        Light2dOverride,
    ),
    entry(
        LIGHT_2D,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        Light2dOverride,
    ),
    entry(
        LIGHT_2D,
        ("intensity", "Intensity"),
        Number,
        ("intensity", method("set_intensity")),
        Some((0.0, 100.0)),
        Light2dOverride,
    ),
    entry(
        LIGHT_2D,
        ("outer_radius", "Outer Radius"),
        Number,
        ("outer_radius", method("set_outer_radius")),
        Some((0.01, 10_000.0)),
        Light2dOverride,
    ),
    entry(
        MESH_RENDERER,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        MeshOverride,
    ),
    entry(
        MESH_RENDERER,
        ("tint", "Tint"),
        Color,
        ("tint", method("set_tint")),
        UNIT,
        MeshOverride,
    ),
    entry(
        AUDIO_SOURCE,
        ("doppler", "Doppler"),
        Number,
        ("doppler", method("set_doppler")),
        Some((0.0, 5.0)),
        SoundCommand,
    ),
    entry(
        AUDIO_SOURCE,
        ("looping", "Loop"),
        Toggle,
        ("looping", method("set_looping")),
        None,
        SoundCommand,
    ),
    entry(
        AUDIO_SOURCE,
        ("occlusion", "Occlusion"),
        Number,
        ("occlusion", method("set_occlusion")),
        Some((0.0, 1.0)),
        SoundCommand,
    ),
    entry(
        AUDIO_SOURCE,
        ("pitch", "Pitch"),
        Number,
        ("pitch", method("set_pitch")),
        Some((0.1, 3.0)),
        SoundCommand,
    ),
    entry(
        AUDIO_SOURCE,
        ("volume", "Volume"),
        Number,
        ("volume", method("set_volume")),
        UNIT,
        SoundCommand,
    ),
    entry(
        UI_IMAGE,
        ("color", "Color"),
        Color,
        ("color", method("set_color")),
        UNIT,
        UiOverride,
    ),
    entry(
        UI_IMAGE,
        ("fill", "Fill"),
        Number,
        ("fill", method("set_fill")),
        UNIT,
        UiOverride,
    ),
    entry(
        UI_TEXT,
        ("color", "Color"),
        Color,
        ("color", method("set_color")),
        UNIT,
        UiOverride,
    ),
    entry(
        UI_TEXT,
        ("rich_text", "Rich Text"),
        Toggle,
        ("rich_text", method("set_rich_text")),
        None,
        UiOverride,
    ),
    entry(
        UI_TEXT,
        ("text", "Text"),
        Text,
        ("text", method("set_text")),
        None,
        UiOverride,
    ),
    entry(
        CAMERA,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        CameraState,
    ),
    entry(
        CAMERA,
        ("priority", "Priority"),
        Whole,
        ("priority", method("set_priority")),
        None,
        CameraState,
    ),
    entry(
        CAMERA,
        ("view.vertical_fov_degrees", "Field of View"),
        Number,
        ("fov", method("set_fov")),
        Some((10.0, 120.0)),
        CameraFov,
    ),
    entry(
        CAMERA,
        ("view.clip.near", "Near Clip"),
        Number,
        ("near_clip", method("set_near_clip")),
        Some((0.01, 1000.0)),
        CameraLens,
    ),
    entry(
        CAMERA,
        ("view.clip.far", "Far Clip"),
        Number,
        ("far_clip", method("set_far_clip")),
        Some((0.1, 1000000.0)),
        CameraLens,
    ),
    entry(
        CAMERA,
        ("view.vertical_size", "Orthographic Size"),
        Number,
        ("orthographic_size", method("set_orthographic_size")),
        Some((0.01, 10000.0)),
        CameraLens,
    ),
    entry(
        CAMERA,
        ("view.path.position", "Path Position"),
        Number,
        ("path_position", method("set_path_position")),
        Some((-1000000.0, 1000000.0)),
        CameraLens,
    ),
    entry(
        SPRITE,
        ("frame", "Frame"),
        Whole,
        ("frame", method("set_frame")),
        None,
        SpriteCommand,
    ),
    entry(
        TRAIL,
        ("emitting", "Emitting"),
        Toggle,
        ("emitting", method("set_emitting")),
        None,
        TrailCommand,
    ),
    entry(
        UI_BUTTON,
        ("interactable", "Interactable"),
        Toggle,
        ("interactable", method("set_interactable")),
        None,
        UiOverride,
    ),
    entry(
        UI_SLIDER,
        ("interactable", "Interactable"),
        Toggle,
        ("interactable", method("set_interactable")),
        None,
        UiOverride,
    ),
    entry(
        UI_SLIDER,
        ("value", "Value"),
        Number,
        ("value", method("set_value")),
        None,
        UiOverride,
    ),
    entry(
        UI_TOGGLE,
        ("interactable", "Interactable"),
        Toggle,
        ("interactable", method("set_interactable")),
        None,
        UiOverride,
    ),
    entry(
        UI_TOGGLE,
        ("is_on", "Is On"),
        Toggle,
        ("is_on", method("set_on")),
        None,
        UiOverride,
    ),
    entry(
        UI_INPUT,
        ("interactable", "Interactable"),
        Toggle,
        ("interactable", method("set_interactable")),
        None,
        UiOverride,
    ),
    entry(
        UI_INPUT,
        ("text", "Text"),
        Text,
        ("text", method("set_text")),
        None,
        UiOverride,
    ),
    entry(
        UI_DROPDOWN,
        ("interactable", "Interactable"),
        Toggle,
        ("interactable", method("set_interactable")),
        None,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("clip_children", "Clip Children"),
        Toggle,
        ("clip_children", method("set_clip_children")),
        None,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("opacity", "Opacity"),
        Number,
        ("opacity", method("set_opacity")),
        UNIT,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("position.x", "Position X"),
        Number,
        ("x", method("set_x")),
        PIXELS,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("position.y", "Position Y"),
        Number,
        ("y", method("set_y")),
        PIXELS,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("size.x", "Width"),
        Number,
        ("width", method("set_width")),
        PIXELS,
        UiOverride,
    ),
    entry(
        UI_RECT,
        ("size.y", "Height"),
        Number,
        ("height", method("set_height")),
        PIXELS,
        UiOverride,
    ),
    entry(
        NAV_AGENT,
        ("speed", "Speed"),
        Number,
        ("speed", method("set_speed")),
        Some((0.0, 1000.0)),
        NavAgentCommand,
    ),
    entry(
        NAV_AREA,
        ("blocked", "Blocked"),
        Toggle,
        ("blocked", method("set_blocked")),
        None,
        NavAreaCommand,
    ),
    entry(
        NAV_AREA,
        ("cost", "Cost"),
        Number,
        ("cost", method("set_cost")),
        Some((0.1, 100.0)),
        NavAreaCommand,
    ),
    entry(
        NAV_AREA,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        NavAreaCommand,
    ),
    entry(
        NAV_OBSTACLE,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", method("set_enabled")),
        None,
        NavAreaCommand,
    ),
    entry(
        TIMELINE,
        ("speed", "Speed"),
        Number,
        ("speed", method("set_speed")),
        Some((0.0, 100.0)),
        TimelineCommand,
    ),
    entry(
        ANIMATION_PLAYER,
        ("speed", "Speed"),
        Number,
        ("speed", method("set_speed")),
        Some((0.0, 100.0)),
        TimelineCommand,
    ),
    entry(
        ANIMATOR,
        ("enabled", "Enabled"),
        Toggle,
        ("enabled", Setter::Assign),
        None,
        AnimatorSwitch,
    ),
    entry(
        TWO_BONE_IK,
        ("weight", "Weight"),
        Number,
        ("weight", Setter::Assign),
        UNIT,
        IkWeight,
    ),
    entry(
        LOOK_AT,
        ("weight", "Weight"),
        Number,
        ("weight", Setter::Assign),
        UNIT,
        IkWeight,
    ),
];

/// The Lua setters that change a component during Play but have no entry,
/// each with the reason: `(Lua kind, setter, reason)`. A setter is a method
/// or, for an assigned property, the property's name. A test in
/// `rot-behavior` walks the Lua API and fails on a setter that is in neither.
pub const NOT_FIELDS: &[(&str, &str, &str)] = &[
    ("Light", "set_affects_layers", "a layer mask"),
    (
        "MeshRenderer",
        "set_cast_shadows",
        "a choice of three names",
    ),
    ("MeshRenderer", "set_material", "a material asset"),
    ("MeshRenderer", "set_material_value", "material values"),
    ("MeshRenderer", "set_shape", "a weight for each named shape"),
    (
        "Camera",
        "look_yaw",
        "Third Person Follow aim, not a saved field",
    ),
    (
        "Camera",
        "look_pitch",
        "Third Person Follow aim, not a saved field",
    ),
    ("RigidBody", "set_velocity", "a vector"),
    ("RigidBody", "set_angular_velocity", "a vector"),
    ("RigidBody", "body_type", "a choice of names"),
    (
        "Joint",
        "set_motor_velocity",
        "inside the motor, not a field of its own",
    ),
    (
        "NavAgent",
        "set_destination",
        "a position, not a saved field",
    ),
    (
        "Timeline",
        "set_time",
        "the playback time, not a saved field",
    ),
    (
        "AnimationPlayer",
        "set_time",
        "the playback time, not a saved field",
    ),
    ("Animator", "set_bool", "an Animator parameter"),
    ("Animator", "set_float", "an Animator parameter"),
    ("Animator", "set_int", "an Animator parameter"),
    (
        "Animator",
        "set_loose",
        "how loose a bone is, not a saved field",
    ),
    ("Animator", "set_trigger", "an Animator parameter"),
    (
        "Animator",
        "speed",
        "0 raises an error, and the catalog gives no range",
    ),
    (
        "Animator",
        "root_motion",
        "the catalog's root_motion is settings, not a toggle",
    ),
    ("SpriteRenderer", "set_flip", "two toggles in one call"),
    ("LineRenderer", "set_points", "a list of points"),
    ("LineRenderer", "set_point", "a point"),
    (
        "LineRenderer",
        "set_width_scale",
        "a script's scale, not a saved field",
    ),
    (
        "LineRenderer",
        "set_color",
        "a script's color, not a saved field",
    ),
    (
        "LineRenderer",
        "set_texture_offset",
        "a script's offset, not a saved field",
    ),
    (
        "TrailRenderer",
        "set_width_scale",
        "a script's scale, not a saved field",
    ),
    (
        "TrailRenderer",
        "set_color",
        "a script's color, not a saved field",
    ),
    (
        "TrailRenderer",
        "set_texture_offset",
        "a script's offset, not a saved field",
    ),
    ("Tilemap", "set_cell", "tile cells"),
    ("Tilemap", "set_cells", "tile cells"),
    ("UiText", "set_values", "a list of values"),
    ("UiText", "set_screen_position", "a pixel position"),
    ("UiImage", "set_screen_position", "a pixel position"),
    (
        "UiDropdown",
        "set_value",
        "counts from 1 where the file counts from 0",
    ),
    ("UiDropdown", "set_options", "a list of options"),
    ("UiRect", "set_follow", "an object and an offset"),
    ("UiRect", "set_position", "two numbers"),
    ("UiRect", "set_size", "two numbers"),
    (
        "UiLayout",
        "scroll",
        "a position; the catalog's scroll is the on switch",
    ),
    ("Vehicle", "throttle", "a driving input, not a saved field"),
    ("Vehicle", "brake", "a driving input, not a saved field"),
    ("Vehicle", "steer", "a driving input, not a saved field"),
    ("Vehicle", "handbrake", "a driving input, not a saved field"),
    (
        "Vehicle",
        "automatic",
        "a choice a script makes while driving, not a saved field",
    ),
    ("BehaviorTree", "set", "a blackboard key"),
    ("ForceVolume", "set_force", "a vector"),
    (
        "ForceVolume",
        "set_drag",
        "kept by the physics step, not yet a Visual Script field",
    ),
    (
        "ForceVolume",
        "set_enabled",
        "kept by the physics step, not yet a Visual Script field",
    ),
    ("LookAt", "target", "an object"),
];

/// The entry for a component's field.
pub fn runtime_field(component: &str, field: &str) -> Option<&'static RuntimeField> {
    RUNTIME_FIELDS
        .iter()
        .find(|entry| entry.component == component && entry.field == field)
}

/// The components with fields, once each in table order: `type` and title.
pub fn field_components() -> Vec<(&'static str, &'static str)> {
    let mut components: Vec<(&'static str, &'static str)> = Vec::new();
    for entry in RUNTIME_FIELDS {
        if !components
            .iter()
            .any(|(known, _)| *known == entry.component)
        {
            components.push((entry.component, entry.component_title));
        }
    }
    components
}

/// The fields of one component, in table order.
pub fn fields_of(component: &str) -> impl Iterator<Item = &'static RuntimeField> + '_ {
    RUNTIME_FIELDS
        .iter()
        .filter(move |entry| entry.component == component)
}
