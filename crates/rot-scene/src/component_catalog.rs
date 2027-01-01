//! Wire fields for the Script and Add Component references served by rot_tools.
//! Required means the scene reader needs the value, even if the editor normally supplies it.
use serde::Serialize;
use serde_json::{json, Value};

pub const COMPONENT_TYPES: &[&str] = &[
    "ai_controller",
    "animation_player",
    "animator",
    "audio_listener",
    "audio_reverb_zone",
    "audio_source",
    "behavior_tree",
    "breakable",
    "camera",
    "camera_area",
    "character_controller",
    "collider",
    "decal",
    "foliage",
    "force_volume",
    "joint",
    "keep_across_scenes",
    "lens_flare",
    "light",
    "light_2d",
    "light_probe",
    "light_probe_volume",
    "line_renderer",
    "look_at",
    "mesh_renderer",
    "nav_agent",
    "nav_area",
    "nav_link",
    "nav_obstacle",
    "net_sync",
    "particle_system",
    "path",
    "path_mesh",
    "post_process_volume",
    "reflection_probe",
    "rigid_body",
    "script",
    "skin",
    "sprite_renderer",
    "target_group",
    "tilemap",
    "timeline",
    "trail_renderer",
    "two_bone_ik",
    "ui_button",
    "ui_canvas",
    "ui_dropdown",
    "ui_image",
    "ui_input_field",
    "ui_layout",
    "ui_on_screen_control",
    "ui_rect",
    "ui_slider",
    "ui_text",
    "ui_toggle",
    "vehicle",
    "water",
    "wind_zone",
    "world_part",
];
const PARTICLE_SHAPES: &[&str] = &["cone", "sphere", "box"];
pub const COLLIDER_SHAPES: &[&str] = &["box", "sphere", "capsule", "mesh", "polygon"];

fn required(kind: &str, range: &str) -> Value {
    json!({"kind": kind, "required": true, "range": range})
}

fn optional(kind: &str, default: impl Serialize, range: &str) -> Value {
    json!({"kind": kind, "default": default, "range": range})
}

/// Shared schema for the ordered Animator layers described by the component tools.
pub fn animator_layers_schema() -> Value {
    let name = json!({"type":"string","minLength":1,"maxLength":crate::MAX_ANIMATOR_NAME_LEN});
    json!({
        "type":"array",
        "maxItems":crate::MAX_ANIMATOR_LAYERS,
        "description":"Looping overrides applied in list order after the base motion. Omit for no layers.",
        "items":{
            "type":"object",
            "additionalProperties":false,
            "required":["name","clip","mask_root","weight"],
            "properties":{
                "name":name,
                "clip":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                    "description":"Looping clip from the placed model."},
                "mask_root":{"type":"string","minLength":1,
                    "description":"Exact source node key in binding.targets. Includes its placed descendants."},
                "weight":{"type":"number","minimum":0,"maximum":1},
                "weight_parameter":{"anyOf":[name,{"type":"null"}],
                    "description":"Optional declared Float parameter. Multiplies weight, clamped to 0..1."},
                "blending":{"enum":["override","additive"],
                    "description":"override (default) replaces keyed channels; additive adds the clip's change from its reference pose, scaled by weight."},
                "reference_time":{"type":"number","minimum":0,
                    "description":"Additive only: clip seconds of the pose that adds nothing. Default 0, the first frame."}
            }
        }
    })
}

/// Shared schema for the groups over an Animator's states.
pub fn animator_groups_schema() -> Value {
    let name = json!({"type":"string","minLength":1,"maxLength":crate::MAX_ANIMATOR_NAME_LEN});
    json!({
        "type":"array",
        "maxItems":crate::MAX_ANIMATOR_GROUPS,
        "description":format!("Named folders over states, shown as one box each in the editor. States and groups share one set of names. A transition to a group enters its entry; one from a group leaves any state inside, tried after the state's own transitions and before Any State. Up to {} deep. Omit for no groups.", crate::MAX_ANIMATOR_GROUP_DEPTH),
        "items":{
            "type":"object",
            "additionalProperties":false,
            "required":["name","entry","members"],
            "properties":{
                "name":name,
                "entry":{"type":"string","minLength":1,"maxLength":crate::MAX_ANIMATOR_NAME_LEN,
                    "description":"One of members."},
                "members":{"type":"array","minItems":1,"items":name,
                    "description":"States and groups directly inside. Each is in one group at most."},
                "position":{"anyOf":[{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}},{"type":"null"}],
                    "description":"[x,y] of the group's box in the editor graph."}
            }
        }
    })
}

/// JSON shape of the authored chase rig. The target is a scene Object ID.
pub fn chase_camera_view_schema() -> Value {
    let numeric = |minimum: f64, maximum: f64, description: &str| json!({"type":"number","minimum":minimum,"maximum":maximum,"description":description});
    json!({
        "type":"object",
        "required":["type","target","pivot_height","arm_distance","elevation_degrees",
            "vertical_fov_degrees","probe_radius","recovery_speed"],
        "additionalProperties":false,
        "properties":{
            "type":{"const":"third_person_follow"},
            "target":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                "description":"An existing target Object ID. The Camera can be on that Object."},
            "pivot_height":numeric(-1000.0, 1000.0, "World-up offset from the target, in scene units."),
            "arm_distance":numeric(0.1, 1000.0, "Full camera arm in scene units when clear. rot_tools topic:camera_framing has examples to try."),
            "elevation_degrees":numeric(-89.0, 89.0, "Angle above horizontal in degrees."),
            "vertical_fov_degrees":numeric(10.0, 120.0, "Perspective vertical field of view in degrees."),
            "probe_radius":numeric(0.001, 1000.0, "Radius of the Play collision probe in scene units."),
            "recovery_speed":numeric(0.01, 1000.0, "Outward arm extension in scene units per second."),
            "look_yaw_action":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                "description":"Optional Player Look. ID of an Axis action that turns the view around the target; positive turns right. Omit for none. Play stops with an error when the action is missing or a Button."},
            "look_pitch_action":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                "description":"Optional Axis action that raises the camera (positive looks down, as mouse and stick Y report). Omit for none."},
            "look_speed_degrees":numeric(1.0, 720.0, "Optional, default 120. Degrees per second at axis value 1. Mouse motion is scaled by the action's sensitivity."),
            "pitch_min_degrees":numeric(-89.0, 89.0, "Optional, default -10. Lowest look angle above horizontal."),
            "pitch_max_degrees":numeric(-89.0, 89.0, "Optional, default 60. Highest look angle; at least pitch_min_degrees."),
            "recentre_delay":numeric(0.0, 60.0, "Optional, default 2. Seconds without look input before the view returns behind the target; 0 never returns."),
            "recentre_speed_degrees":numeric(1.0, 720.0, "Optional, default 90. Degrees per second while returning.")
        },
        "examples":[crate::component_scene::ThirdPersonFollowView::new("cart".into())]
    })
}

/// Framing examples for a Third Person Follow camera and the ordinary guarded
/// route that tries one. Reading this changes nothing.
pub fn camera_framing_topic() -> Value {
    use crate::component_scene::ThirdPersonFollowView;
    let range = ThirdPersonFollowView::ARM_DISTANCE;
    let examples: Vec<_> = ThirdPersonFollowView::FRAMING_EXAMPLES
        .iter()
        .map(|example| {
            json!({"id":example.id,"name":example.name,"arm_distance":example.arm_distance,
                "summary":example.summary,"trade_off":example.trade_off})
        })
        .collect();
    json!({
        "decision":"How much of the subject and its surroundings a follow camera frames.",
        "status":"Examples to try, not validated presets. Choose, mix or ignore them.",
        "applies_to":"A camera component whose view.type is third_person_follow.",
        "field":"view.arm_distance",
        "units":"world units from the pivot when the view is clear",
        "engine_range":[range.start(), range.end()],
        "scope":"One camera component in the open scene. No other field, object, asset or project setting changes.",
        "examples":examples,
        "custom_values":"Any arm_distance in engine_range is valid, such as 5.2. The Inspector's Arm Distance field takes the same values.",
        "not_covered":"Target, pivot height, elevation, field of view, probe radius, recovery speed and player look are separate decisions.",
        "route":[
            "scene_inspect: find the camera's object_id; keep session_token and revision from the reply.",
            "scene_components_inspect {object_id, component_id}: read the complete current component.",
            "Copy that component unchanged, including priority, output and look actions, and set only view.arm_distance.",
            "scene_components_edit {expected_session_token, expected_revision, edits:[{operation:replace, object_id, component}]}: one Undo step.",
            "On stale_revision, read the component again and set only view.arm_distance on the fresh copy, keeping the creator's edits.",
            "viewport_screenshot {view:game} to compare the framing; scene_undo restores the previous arm."
        ],
        "reference":{
            "sample":"examples/content/chase-camera/cart-course.scene.json",
            "object_id":"chase","component_id":"chase-view","authored_arm_distance":4.5,
            "check":"Stopped Game shows the clear arm. In Play the probe pulls the camera in at the wall and it recovers at recovery_speed."
        }
    })
}

/// The Audio Reverb Zone. Kept apart so the catalog's other entries stay
/// as they were.
fn audio_reverb_zone_entry() -> Value {
    let zone = crate::audio_zone::AudioReverbZone::default();
    json!({
        "shape": optional("enum", "box", "box or sphere, centred on the object and turning and scaling with it."),
        "size": optional("number[3]", zone.size, "Box width, height and depth, each above 0 and at most 10000."),
        "radius": optional("number", zone.radius, "Sphere radius, above 0 and at most 10000."),
        "bus": optional("ID", zone.bus, "Stable project audio bus ID whose reverb the zone sets. Not master; a bus the project does not have is refused."),
        "reverb": optional("number", zone.reverb, "0..1. The bus's reverb while the listener is inside."),
        "blend_distance": optional("number", zone.blend_distance, "0..1000 scene units outside the shape over which the amount blends back to the bus's own (Project Settings or set_bus_reverb)."),
        "priority": optional("integer", zone.priority, "-1000..1000. Where zones overlap the highest wins, then the nearest centre. Scripts read the bus's own amount with host.audio.bus_reverb.")
    })
}

/// The Camera Area. Kept apart so the catalog's other entries stay as they
/// were.
fn camera_area_entry() -> Value {
    let area = crate::camera_area::CameraArea::default();
    json!({
        "size": optional("number[3]", area.size, "Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it."),
        "camera": optional("ID or null", Value::Null, "Camera component shown while the target is inside: one with no output or a split region, not a render texture. Null does nothing."),
        "target": optional("ID or null", Value::Null, "Object whose position is tested each fixed tick; no collider is needed. Use target or tag, not both."),
        "tag": optional("string or null", Value::Null, "Instead of a target: any enabled object with this tag."),
        "priority": optional("integer", area.priority, "-1000..1000. Where areas holding their target overlap the highest wins, then the first in the Hierarchy. The area sits above Camera priorities and host.set_active_camera, which still apply beneath it."),
        "blend_in": optional("number", area.blend_in, "0..30 seconds to blend to the area's camera on entering."),
        "blend_out": optional("number", area.blend_out, "0..30 seconds to blend back to the camera beneath on leaving.")
    })
}

/// The Force Volume. Kept apart so the catalog's other entries stay as
/// they were.
fn force_volume_entry() -> Value {
    let volume = crate::force_volume::ForceVolume::default();
    json!({
        "size": optional("number[3]", volume.size, "Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it. No collider or rigid_body is needed. Before each fixed step it pushes every Dynamic rigid_body whose centre of mass is inside; Kinematic and Static bodies and bodies another networked game controls are left alone."),
        "force": optional("number[3]", volume.force, "Each axis -1000000..1000000, in the volume's own axes (its rotation; scale does not change it). Units per second squared with force_is_acceleration, else newtons. Overlapping volumes add. Lua ForceVolume:set_force(x, y, z) changes it in Play."),
        "force_is_acceleration": optional("boolean", volume.force_is_acceleration, "true: the same push for every mass, as wind or lift. false: force over mass, so heavy bodies move less."),
        "falloff": optional("number", volume.falloff, "0..1. The push and drag fade from full at the middle of the box to 1 - falloff at its faces; 0 is even throughout."),
        "drag": optional("number", volume.drag, "0..1000 per second. Slows a body in proportion to its speed, as Rigid Body linear damping does; it never reverses a body in a step. Lua ForceVolume:set_drag(d).")
    })
}

/// The Wind Zone. Kept apart so the catalog's other entries stay as they
/// were.
fn wind_zone_entry() -> Value {
    let zone = crate::wind_zone::WindZone::default();
    json!({
        "shape": optional("enum", zone.shape, "scene (everywhere), box or sphere, at the object's position, turning and scaling with it. Adds to the scene's wind for foliage with a wind_response, particle_system with wind and Dynamic rigid_body with wind. Overlapping zones add. Lua host.wind.at(position) reads the sum."),
        "size": optional("number[3]", zone.size, "Box width, height and depth, each above 0 and at most 10000."),
        "radius": optional("number", zone.radius, "Of the sphere, above 0 and at most 10000."),
        "outward": optional("boolean", zone.outward, "false: along the object's forward, -Z. true: away from its middle."),
        "strength": optional("number", zone.strength, "0..10, as the scene's wind strength: 1 leans a plant a metre for each metre of its height, the most zones lean one, and speeds a body or particle with wind 1 up by 10 units per second squared."),
        "gusts": optional("number", zone.gusts, "0..1: how much of the strength is gone between two gusts. 0 is steady."),
        "speed": optional("number", zone.speed, "0..10 gusts per second. Gusts travel with the wind, 8 units apart."),
        "falloff": optional("number", zone.falloff, "0..1. The wind fades from full at the middle to 1 - falloff at the edge; the whole scene has no edge.")
    })
}

/// The Lens Flare. Kept apart so the catalog's other entries stay as they
/// were.
fn lens_flare_entry() -> Value {
    let flare = crate::lens_flare::LensFlare::default();
    json!({
        "intensity": optional("number", flare.intensity, "0..100, how bright every element is; 0 draws none. The flare adds light before tone mapping, so exposure and bloom act on it. Lua LensFlare:set_intensity."),
        "color": optional("RGB", flare.color, "Channels 0..1; multiplies every element, and the colour of the light on the same object."),
        "size": optional("number", flare.size, "0..10, multiplies every element's size."),
        "source_radius": optional("number", flare.source_radius, "0..1000 scene units, how wide the source is. The flare fades by how much of this disc opaque objects leave in view, easing over about a quarter of a second, and near the view's edge. Glass, particles and world canvases do not hide it. With a directional light on the object the source is the light's direction, any distance away, with a width of its own; it shows in perspective cameras only. Otherwise it is the object's place. The flare goes out with that light. One per object. Shows in the Surface HDR display only."),
        "elements": optional("array", &flare.elements, "0..16 {shape?:disc|ring|streak|texture (default disc), texture?:ID (Base Color, for shape texture), position?:-2..4 (default 0: at the source; 1 is the middle of the view, 2 as far again on the other side), size?:0.001..4 (default 0.2, width as a share of the view's height), color?:RGB channels 0..1, brightness?:0..100 (default 0.5), softness?:0..1 (default 1; 0 is a hard edge), angle?:-360..360 degrees counter-clockwise}. The default list is the Sun preset. A view draws at most 32 flares, the first in the Hierarchy.")
    })
}

/// The Light 2D. Kept apart so the catalog's other entries stay as they
/// were.
fn light_2d_entry() -> Value {
    let light = crate::light_2d::Light2d::default();
    json!({
        "kind": optional("enum", light.kind, "global or point. Global lights every Lit sprite and tilemap its orders reach the same; point is a disc or a cone in the object's XY plane."),
        "color": optional("RGB", light.color, "Channels 0..1. Lights that overlap add up; a Lit picture is multiplied by the sum, so with no light on it a Lit sprite is black."),
        "intensity": optional("number", light.intensity, "0..100, multiplies color. A white light at 1 shows a picture's own colors."),
        "inner_radius": optional("number", light.inner_radius, "0..outer_radius scene units: full strength this far out. Point only."),
        "outer_radius": optional("number", light.outer_radius, "0.01..10000 scene units: the light fades to nothing here. The object's scale does not change it. Point only. Lua Light2D:set_outer_radius."),
        "angle": optional("number", light.angle, "1..360 degrees: the cone the light fills around the object's local +Y, soft at its sides. 360 is all round. Point only."),
        "sorting_layers": optional("integer[]", light.sorting_layers, "Sorting Layer IDs it reaches, as sprite_renderer sorting_layer. Empty reaches every layer."),
        "min_order": optional("integer", light.min_order, "-32768..32767: the lowest sorting_order it reaches on each of those layers"),
        "max_order": optional("integer", light.max_order, "min_order..32767: the highest it reaches. The light reaches a sprite in front of or behind it alike, whatever covers it. It never lights meshes, particles, decals or UI, and light components never light a Lit sprite. A view draws at most 64 point lights: those that cover most of it, then the first in the Hierarchy.")
    })
}

/// The Breakable. Kept apart so the catalog's other entries stay as they
/// were.
fn breakable_entry() -> Value {
    let breakable = crate::breakable::Breakable::default();
    json!({
        "strength": optional("number", breakable.strength, "0..1000000000 newton seconds: the impulse of one contact in one tick it withstands, a mass times a change of speed. A 2 kg ball stopped at 10 units a second hits with 20. Resting weight counts as mass times 0.16, so 100 kg on top presses with 16. The object needs a collider on itself or a child that is not a rigid_body of its own; sensors do not break it."),
        "pieces": optional("string or null", Value::Null, "Asset ID of the prefab that takes the object's place, turn and size in the next tick; its children go with it. Give each piece its own rigid_body and collider and lay them out as the object is. Pieces under one root start 2 percent further apart than laid out. null leaves nothing."),
        "carry_speed": optional("boolean", breakable.carry_speed, "true: the pieces keep the object's speed and spin. false: they start still. The pieces near the hit also share an impulse of strength."),
        "pieces_last": optional("number", breakable.pieces_last, "0..3600 seconds of game time until the pieces are destroyed; 0 keeps them.")
    })
}

/// The Path. Kept apart so the catalog's other entries stay as they were.
fn path_entry() -> Value {
    let path = crate::path::Path::default();
    json!({
        "smooth": optional("boolean", path.smooth, "true: a curve through every point. false: straight lines between them. The points are not a field: they are the object's enabled direct children in Hierarchy order, at their world positions, at most 1000; move, add, duplicate, delete or reorder them as objects. Fewer than two points draws nothing and a camera on it holds still."),
        "closed": optional("boolean", path.closed, "true: the last point joins the first.")
    })
}

/// The Path Mesh. Kept apart so the catalog's other entries stay as they
/// were.
fn path_mesh_entry() -> Value {
    let mesh = crate::path_mesh::PathMesh::default();
    json!({
        "width": optional("number", mesh.width, "0.05..100 metres across. The mesh runs along the path on the same object. The object's first mesh_renderer draws it in place of its geometry, with that renderer's material, tint and cast_shadows; lod_levels and is_static do not apply. A collider with shape mesh on the object uses the same mesh."),
        "thickness": optional("number", mesh.thickness, "0..50 metres down from the top; 0 makes a sheet seen from above only."),
        "uv_length": optional("number", mesh.uv_length, "0.05..1000 metres of path one copy of the texture covers. A closed path rounds it so whole copies fit."),
        "follow_ground": optional("boolean", mesh.follow_ground, "true: each point of the mesh takes the height of the terrain under or over it, the highest where terrains overlap. Only terrains count as ground. Over a hole or beside every terrain it keeps the path's shape, joined to the ground either side."),
        "height_offset": optional("number", mesh.height_offset, "-100..100 metres the top is lifted above the path or the ground.")
    })
}

/// The Target Group. Kept apart so the catalog's other entries stay as
/// they were.
fn target_group_entry() -> Value {
    json!({
        "members": optional("array", json!([]), "At most 16 of {object: object ID, weight?: 0..100 default 1, radius?: 0..10000 world units default 1}, no object twice and not the group's own object. Each fixed tick in Play the group's object moves to the weighted centre of the members that are in the scene, enabled and weigh more than 0; with none it stays where it was. Name the group's object as a camera's target. The object must have no parent and no rigid_body, collider or character_controller. Its moved position is not saved into the scene. Lua TargetGroup:add, :remove and :members change the list for the Play session.")
    })
}

/// The World Part. Kept apart so the catalog's other entries stay as they
/// were.
fn world_part_entry() -> Value {
    let part = crate::world_part::WorldPart::default();
    json!({
        "scene": optional("string or null", Value::Null, "File name of a saved scene in the project folder. During Play its objects stand under this object while the camera is near, as host.load_additive places them; null places nothing. Many World Parts may name one scene. The scene may hold no Application script and no net_sync."),
        "center": optional("number[3]", part.center, "Centre of the box around the part in the object's own space, each axis within 20000."),
        "size": optional("number[3]", part.size, "Box width, height and depth, each above 0 and at most 20000."),
        "load_distance": optional("number", part.load_distance, "0..20000 world units from the box. Within it the part is made ready beside the game and placed 60 fixed ticks later, all of it in one tick; at the start of Play, or with the camera inside the box, at once."),
        "unload_distance": optional("number", part.unload_distance, "Above load_distance, at most 20000. Beyond it the part's objects are taken away, wherever scripts moved them, but for those host.keep or a keep_across_scenes keeps. When it comes back it starts as its scene file has it, but for the objects of the last host.save.objects or host.save.restore."),
        "from": optional("object ID or null", Value::Null, "The object the distance is measured from, for example the player. null: the active camera. Each game of a network session measures from its own, so the host does not place a part that only a client is near; keep the ground of synced objects in the scene itself. Split screen counts one camera.")
    })
}

/// The Post Process Volume. Kept apart so the catalog's other entries stay
/// as they were.
fn post_process_volume_entry() -> Value {
    let volume = crate::post_volume::PostProcessVolume::default();
    let names = crate::post_effects::POST_FIELDS
        .iter()
        .filter(|field| crate::post_volume::overridable(field))
        .map(crate::post_effects::PostField::path)
        .collect::<Vec<_>>()
        .join(", ");
    json!({
        "global": optional("boolean", volume.global, "true applies everywhere with no box; size and blend_distance are then unused."),
        "size": optional("number[3]", volume.size, "Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it."),
        "blend_distance": optional("number", volume.blend_distance, "0..1000 scene units outside the box over which the change fades to none."),
        "weight": optional("number", volume.weight, "0..1. How much of the change applies inside."),
        "priority": optional("integer", volume.priority, "-1000..1000. Volumes apply lowest first, Global before local at equal priority, so the highest has the last word."),
        "overrides": optional("object", json!({}), &format!("Only the overridden values, shaped like the scene's post_process, for example {{\"grading\": {{\"saturation\": 0.2}}}}. Each keeps its post_process range. They apply over the scene's own values and over host.post.set. Numbers blend by weight; an effect turned on fades in from intensity 0; grading.tonemapper, auto_exposure.enabled, motion_blur.quality and screen_reflections.quality switch at half weight. Names: {names}. Anti-aliasing and the lookup texture are set for the whole scene. screen_color: WGSL source (8 KiB) of a Screen Color Shader, checked as scene_display_set checks the scene's, that replaces the scene's while the camera is inside the box (everywhere when global, at any weight above 0); where several apply the highest priority wins, with no blending."))
    })
}

/// The Navigation Obstacle. Kept apart so the catalog's other entries stay
/// as they were.
fn nav_obstacle_entry() -> Value {
    let obstacle = crate::navigation::NavObstacle::default();
    json!({
        "shape": optional("enum", "box", "box or cylinder (upright along the object's Y), in the object's local space and moving, turning and scaling with it."),
        "center": optional("array", obstacle.center, "Local centre [x,y,z], finite, each axis within 10000."),
        "size": optional("array", obstacle.size, "Box width, height and depth [x,y,z], each above 0 and at most 10000."),
        "radius": optional("number", obstacle.radius, "Cylinder radius, above 0 and at most 10000."),
        "height": optional("number", obstacle.height, "Cylinder height, above 0 and at most 10000."),
        "move_threshold": optional("number", obstacle.move_threshold, "0..100 scene units. During Play the ground is updated when any part of the obstacle has moved further than this since the last update; turning it on or off always updates. Removes the walkable ground under it and within an agent's radius of it, where the ground is within 0.3 of its height; agents whose route it blocks find another. Not on an object with a Nav Agent; its object's own colliders are not ground. At most 32 enabled at once. Scripts turn it on and off through the NavObstacle handle.")
    })
}

/// The Animation Player. Kept apart so the catalog's other entries stay as
/// they were.
fn animation_player_entry() -> Value {
    let player = crate::animation_clip::AnimationPlayer::default();
    json!({
        "clip": optional("string", "", "Asset ID of an Animation Clip file (Assets/<name>.anim.json; project_animation_clip_create makes one). Empty plays nothing. The clip moves this object from its saved pose: position and rotation added, scale multiplied; a number no key changes is never written, so a script may set it. Property tracks bind the first component of their kind on this object."),
        "play_on_start": optional("boolean", player.play_on_start, "Start playing when Play starts."),
        "looping": optional("boolean", player.looping, "Wrap to the start at the end instead of holding the last pose."),
        "speed": optional("number", player.speed, "Seconds of clip per second of game time. 0..100. Scripts use the AnimationPlayer handle.")
    })
}

/// The Timeline's keyed component fields. Kept apart so the catalog's other
/// entries stay as they were.
fn property_tracks_entry() -> Value {
    let played = crate::timeline_property::keyable_fields()
        .map(|entry| format!("{}.{}", entry.component, entry.field))
        .collect::<Vec<_>>()
        .join(", ");
    optional(
        "array",
        json!([]),
        &format!("At most 64 of {{target: object ID, component: ID of a component on it, field: catalog field name (a.b for a nested one), keys: [{{time, value, ease, curve}}]}}, one per component and field; 1..256 keys in rising time within the duration. value is a number, a boolean, or [r,g,b] / [r,g,b,a] channels as the field stores them; ease is linear (default), smooth, ease_in, ease_out, step or curve, shaping the stretch to the next key; curve needs curve: [x1, y1, x2, y2], a cubic Bezier's handles from (0,0) to (1,1) as in CSS, x in 0..1, y in -1..2 to overshoot or anticipate, written only with ease curve. Booleans and integers step. Values are held to the field's range. While the timeline plays, each tick writes the value as a script's setter does, before scripts run, so a script writing the same field wins. Keyable fields: {played}. A track whose object, component or field is missing does nothing. Omitted when empty."),
    )
}

pub fn catalog() -> Value {
    let coordinates = "Each axis -10000..10000 local units";
    let flags = "X, Y, Z";
    let button = crate::game_ui::UiButton::default();
    let slider = crate::game_ui::UiSlider::default();
    let toggle = crate::game_ui::UiToggle::default();
    let dropdown = crate::game_ui::UiDropdown::default();
    let field = crate::game_ui::UiInputField::default();
    let on_screen = crate::game_ui::UiOnScreenControl::default();
    let mut catalog = json!({
        "audio_listener": {},
        "keep_across_scenes": {},
        "audio_source": {
            "clip": optional("ID or null", Value::Null, "Ready sound asset ID. Use expected_asset_revision to assign."),
            "bus": optional("ID", crate::audio_mixer::SFX_BUS, "Stable project audio bus ID. Missing buses route to Master."),
            "volume": optional("number", 1, "0..1"),
            "pitch": optional("number", 1, "0.1..3"),
            "looping": optional("boolean", false, "Repeat the clip."),
            "play_on_start": optional("boolean", true, "Play when the source becomes active."),
            "spatial_blend": optional("number", 0, "0 for 2D, 1 for fully spatial."),
            "min_distance": optional("number", 1, "0.001..1000000 scene units, full gain within this distance."),
            "max_distance": optional("number", 50, "At least min_distance. Fully spatial sound is silent beyond this distance."),
            "rolloff": optional("enum", "logarithmic", "logarithmic or linear"),
            "clips": optional("array", json!([]), "More ready sound asset IDs, at most 256, no repeats; needs clip. Each play picks one of them or clip, never the same twice in a row. Use expected_asset_revision to assign."),
            "pitch_variation": optional("number", 0, "0..1. Each play multiplies pitch by a random factor from 1 - this to 1 + this, kept within 0.1..3."),
            "volume_variation": optional("number", 0, "0..1. Each play multiplies volume by a random factor from 1 - this to 1."),
            "doppler": optional("number", 0, "0..5. Pitch rises as the source and listener close and falls as they part; 1 is true to life. Scales the spatial share only."),
            "occlusion": optional("number", 0, "0..1. A solid collider on occlusion_layers between the listener and this source lowers it by up to 12 dB and cuts its high tones, easing over 0.15 s. Spatial share only; sensors, the source's own object and the listener's do not block."),
            "occlusion_layers": optional("integer", 4294967295u32, "Collision layers that block it, bit n for layer n (0..31), as in project_physics. Every layer when omitted."),
            "sets_beat": optional("boolean", false, "The scene's beat clock starts and stops with this source, at the Tempo in its sound's import settings; pausing it holds the clock. Without a Tempo it does nothing. Scripts then use play{on=\"beat\"}, host.audio.beat() and on_beat.")
        },
        "ui_button": {
            "interactable": optional("boolean", true, "Requires a Rect Transform on the same object under a Canvas. Controls pointer and focus eligibility."),
            "normal": optional("RGBA", button.normal, "Multiplies Image and Text colors on this object and descendants. Channels 0..1."),
            "highlighted": optional("RGBA", button.highlighted, "Tint when hovered or focused. Channels 0..1."),
            "pressed": optional("RGBA", button.pressed, "Tint while pressed. Channels 0..1."),
            "disabled": optional("RGBA", button.disabled, "Tint when Interactable is off. Channels 0..1.")
        },
        "ai_controller": {
            "entry": optional("ID", "idle", "ID of the initial state."),
            "states": optional("array", crate::ai_controller::AiController::default().states, "1..256 states {id,name,action,transitions}. Actions {type:wait} or {type:move_to,tag}. Up to 1024 ordered transitions {target,condition}. Conditions {type:arrived}, {type:unreachable}, {type:after,seconds}, {type:target_within,tag,distance} or {type:target_outside,tag,distance}. Time and distance must be finite and nonnegative. Requires a Nav Agent on the same object.")
        },
        "reflection_probe": {
            "panorama": optional("texture asset ID", serde_json::Value::Null, "Imported HDR panorama, or null for a new empty probe. Bake from Scene captures the room into an HDR asset."),
            "radius": optional("number", 5.0, "Positive world-space influence radius."),
            "blend_distance": optional("number", 1.0, "Distance to fade inside the outer radius, from zero to radius."),
            "yaw_degrees": optional("number", 0.0, "Panorama rotation around world Y in degrees, 0..360."),
            "intensity": optional("number", 1.0, "Nonnegative linear specular multiplier.")
        },
        "light_probe": {
            "radius": optional("number", 5.0, "Positive world-space influence radius."),
            "blend_distance": optional("number", 1.0, "Distance to fade inside the outer radius, from zero to radius."),
            "intensity": optional("number", 1.0, "Nonnegative linear diffuse multiplier."),
            "sh": optional("array", serde_json::Value::Null, "Nine baked [r,g,b] irradiance coefficients, or null until baked. Bake from Scene or scene_light_probe_bake fills it; an unbaked probe lights nothing.")
        },
        "nav_agent": {
            "speed": optional("number", 3.5, "Units per second along the path. 0..1000."),
            "stopping_distance": optional("number", 0.1, "Distance from the destination at which the agent stops. 0..1000."),
            "radius": optional("number", 0.4, "Clearance kept from obstacles. 0.05..100."),
            "max_slope_degrees": optional("number", 45, "Steepest walkable ground. 0..89."),
            "avoidance": optional("boolean", true, "Keep clear of other Nav Agents that also have it on. Scripts call set_destination on the NavAgent handle; one per object, not with a Character Controller or a Dynamic Rigid Body.")
        },
        "nav_link": {
            "start": optional("array", [-1.0, 0.0, 0.0], "Local takeoff position [x,y,z]. Must bind to walkable ground for the agent's radius and slope."),
            "end": optional("array", [1.0, 0.0, 0.0], "Local landing position [x,y,z], horizontally separated from Start."),
            "bidirectional": optional("boolean", false, "Allow travel from End back to Start."),
            "arc_height": optional("number", 0.5, "Finite nonnegative height above the takeoff-to-landing line, in world units.")
        },
        "nav_area": {
            "center": optional("array", [0.0, 0.0, 0.0], "Local centre of the box [x,y,z]. Finite."),
            "size": optional("array", [1.0, 1.0, 1.0], "Local full width, height and depth [x,y,z], each above 0 and at most 10000. Scaled with the object."),
            "cost": optional("number", 1.0, "Each unit walked inside counts as this many when Nav Agents and host.nav queries choose a route: above 1 to avoid, below 1 to prefer. 0.1..100. Speed is unchanged. Where areas overlap, the highest cost applies."),
            "blocked": optional("boolean", false, "No walkable ground inside the box or within an agent's radius of it; wins over any cost where areas overlap. Scripts change cost, blocked and enabled through the NavArea handle during Play.")
        },
        "net_sync": {
            "send_rate": optional("integer", 20, "Pose updates per second while the object moves. 1..60."),
            "interpolate": optional("boolean", true, "Blend between received poses instead of jumping to each one. The game that owns the object sends its position and rotation; the host owns every synced scene object until a script calls host.net.set_owner, and the game that calls host.net.spawn owns what it spawns. One per object. Beside a Dynamic Rigid Body, the controlling game simulates it and the others move it to the received pose; things there still collide with it. Objects from host.spawn are not synced."),
            "sync_animator": optional("boolean", false, "Also send the object's first state machine Animator: state, time, transition, speed, changed parameters and triggers. Other games follow it and take no transitions of their own; their scripts' Animator writes are ignored. Root Motion and IK targets are not sent."),
            "host_decides": optional("boolean", false, "The host decides where the object is, whichever game controls it. That game sends its input instead of its position, runs the script's on_predict at once and corrects itself by the host's answers, so a changed game cannot move it further than its script allows. Without on_predict only the host moves it. Everything else a controlling game may do stays."),
            "send_to": optional("enum", "everyone", "everyone, near or owner_only. Which games the host sends the object to: near means games that control an object within near_distance; owner_only means only the game that controls it. The host and the controlling game always have it. Elsewhere it is hidden, not destroyed, and comes back as it is by then. host.net.set_visible overrides it for one game."),
            "near_distance": optional("number", 50.0, "World units from the nearest object the other game controls, for send_to near; it is hidden again past a tenth more. A game that controls nothing gets everything. 1..10000.")
        },
        "timeline": {
            "duration": optional("number", 5, "Length in seconds. 0.01..3600."),
            "play_on_start": optional("boolean", true, "Start playing when Play starts."),
            "looping": optional("boolean", false, "Wrap to the start at the end instead of holding the last pose."),
            "speed": optional("number", 1, "Seconds of timeline per second of game time. 0..100."),
            "tracks": optional("array", json!([]), "At most 64 of {target: object ID, keys: [...]}, one per target. 1..256 keys in rising time within the duration: {time, translation:[x,y,z] default 0, rotation:[x,y,z] Euler radians default 0, scale:[x,y,z] default 1, ease: linear (default), smooth, ease_in, ease_out, step or curve, shaping the stretch to the next key, curve: [x1, y1, x2, y2] only with ease curve: a cubic Bezier's handles from (0,0) to (1,1) as in CSS, x in 0..1, y in -1..2 to overshoot or anticipate}. Values between keys are interpolated per component. Plays without a script; scripts use the Timeline handle."),
            "events": optional("array", json!([]), "At most 64 of {time: seconds within the duration, name: 1..128 bytes, value?: a finite number or text of 0..128 bytes}. When playback reaches one, scripts on this object get on_animation_event with the name and the value (nil when absent)."),
            "activations": optional("array", json!([]), "At most 64 of {target: object ID, start, end: seconds, 0 <= start < end <= duration}. While the timeline plays, the target is switched on when any of its ranges holds the time (start <= t < end) and off otherwise. Not the Timeline's own object or a parent of it. Scripts on the target get on_enable and on_disable."),
            "audio": optional("array", json!([]), "At most 64 of {time: seconds within the duration, source: Audio Source component ID, volume: 0..1 default 1, length?, offset?, fade_in?, fade_out?: seconds}. Without length, plays the source as a one-shot when playback reaches the time, once per pass; a seek skips it. With length (0.01.., ending within the duration) it is a clip: it sounds from time for length seconds, offset seconds into the sound, rising over fade_in and falling over the last fade_out (fades fit within length); pause, stop and seek reach it, and a seek into it starts it at that point. A disabled source is skipped."),
            "camera_cuts": optional("array", json!([]), "At most 64 of {time: seconds within the duration, camera: Camera component ID, blend: seconds default 0}. Makes the camera the active gameplay camera when playback reaches the time, blending over blend seconds (0 cuts); a seek skips it. A disabled camera is skipped."),
            "animations": optional("array", json!([]), "At most 64 of {time: seconds within the duration, animator: ID of an Animator component with a state machine, state: one of its state names, crossfade: seconds 0..10 default 0}. Starts the state from its beginning when playback reaches the time, cross-fading from the current state; once per pass, a seek skips it. Two for one Animator in one tick: the later wins. A disabled Animator or a state it does not have is skipped; a script's Animator:play in the same tick wins."),
            "clips": optional("array", json!([]), "At most 64 of {time, length: seconds, length 0.01.. ending within the duration, animator: Animator component ID, clip: asset ID of one of its model's clips, offset: seconds into the clip default 0, speed: 0.01..10 default 1}. Poses the Animator's bones with the clip from time for length seconds, repeating past the clip's end; no state machine needed. Overlapping clips on one Animator: the later start shows. Paused or stopped inside, the pose holds; after it the Animator carries on. With Root Motion the clip's travel moves the object. A clip the model lacks shows nothing. Omitted when empty."),
            "fades": optional("array", json!([]), "At most 64 of {start, end: seconds, 0 <= start < end <= duration, direction: out (default) or in, color: [r,g,b] 0..1 default black, ease: linear (default), smooth, ease_in, ease_out or step}. Fades the whole game picture, Game UI included, to color (out) or back (in); after an out the color holds until the next in. Follows the playhead; a stop clears it. Of several Timelines the strongest fade shows. Omitted when empty."),
            "effects": optional("array", json!([]), "At most 64 of {system: Particle System component ID, start, end?: seconds, 0 <= start < end <= duration, end defaulting to the duration}. Playing into start plays the system from empty; passing end stops emitting and the particles live out. A loop or a seek before start empties it. Omitted when empty."),
            "timelines": optional("array", json!([]), "At most 64 of {timeline: another Timeline component ID, start, end?: seconds within the duration}. From start the other Timeline's time is (time - start) x its speed, until end, its own end or this one's; pause and seek carry through. It fires its own events, sounds and cuts; its play_on_start is ignored. Refused when it plays this one back, directly or through others. Omitted when empty.")
        },
        "ui_layout": {
            "direction": optional("enum", "vertical", "vertical stacks direct children from the top down; horizontal from the left; grid fills equal cells left to right, then down."),
            "spacing": optional("number", 0, "Gap between children in reference units. -10000..10000."),
            "padding": optional("number[4]", [0; 4], "[left, top, right, bottom] inside the group's rect. 0..10000 each."),
            "child_align": optional("enum", "stretch", "Across the direction: stretch fills the padded width or height; start, center and end keep each child's own size. Needs ui_rect on the same object. A child keeps its size along the direction from its own offsets; its anchors and position are ignored. Disabled children leave no gap. Not used by a grid."),
            "columns": optional("integer", 3, "Cells across in a grid. 1..64."),
            "cell_size": optional("number[2]", [100, 100], "[width, height] of each grid cell in reference units; every child takes it. Above 0, up to 10000."),
            "scroll": optional("boolean", false, "Clip the children to the group's padded rect and scroll them along the direction when they do not fit: by mouse wheel, or to keep the focused control in view.")
        },
        "ui_input_field": {
            "interactable": optional("boolean", true, "Requires a Rect Transform on the same object under a Canvas. The same-object Image is the background. A player types into it; Enter submits."),
            "text": optional("string", "", "Text at the start of Play. One line, at most max_length characters. Scripts read and set it; on_value_changed runs when a player changes it, on_submit on Enter."),
            "placeholder": optional("string", field.placeholder, "Shown while the field is empty. At most 256 characters."),
            "max_length": optional("integer", 32, "Most characters a player may enter. 1..256."),
            "font_size": optional("number", 20, "Canvas units. 1..1024."),
            "text_color": optional("RGBA", field.text_color, "Channels 0..1."),
            "placeholder_color": optional("RGBA", field.placeholder_color, "Channels 0..1."),
            "normal": optional("RGBA", field.normal, "Multiplies the field and its descendants. Channels 0..1."),
            "highlighted": optional("RGBA", field.highlighted, "Tint when hovered or focused. Channels 0..1."),
            "pressed": optional("RGBA", field.pressed, "Tint while held. Channels 0..1."),
            "disabled": optional("RGBA", field.disabled, "Tint when Interactable is off. Channels 0..1."),
            "font": optional("string", "", "As ui_text.font: a Game Font path to draw the text and placeholder with first, or empty.")
        },
        "ui_toggle": {
            "interactable": optional("boolean", true, "Requires a Rect Transform on the same object under a Canvas. The same-object Image is the box."),
            "is_on": optional("boolean", false, "Whether it starts on. Scripts read and set it; on_value_changed runs when a player changes it."),
            "group": optional("string", "", "Toggles in the scene with the same group name are one choice, like radio buttons: a player turning one on turns the others off, and the one that is on cannot be turned off. Empty for none; at most 64 bytes, no spaces at the ends. Start exactly one of a group on."),
            "check_color": optional("RGBA", toggle.check_color, "Color of the check mark shown while on. Channels 0..1."),
            "normal": optional("RGBA", toggle.normal, "Multiplies the toggle and its descendants. Channels 0..1."),
            "highlighted": optional("RGBA", toggle.highlighted, "Tint when hovered or focused. Channels 0..1."),
            "pressed": optional("RGBA", toggle.pressed, "Tint while held. Channels 0..1."),
            "disabled": optional("RGBA", toggle.disabled, "Tint when Interactable is off. Channels 0..1.")
        },
        "ui_dropdown": {
            "interactable": optional("boolean", true, "Requires a Rect Transform on the same object under a Canvas, and no Button, Slider, Input Field or Toggle there. The same-object Image is the box."),
            "options": optional("array", dropdown.options, "At most 64 of {text, key}. text is at most 256 characters; key, when set, is a Localization Key whose string shows instead."),
            "value": optional("integer", 0, "The chosen option, counted from 0, below the number of options. Scripts read it from 1; on_value_changed runs when a player chooses another."),
            "font_size": optional("number", 20, "Canvas units. 1..1024."),
            "text_color": optional("RGBA", dropdown.text_color, "Option text and arrow. Channels 0..1."),
            "list_color": optional("RGBA", dropdown.list_color, "The open list's background. Channels 0..1."),
            "highlight_color": optional("RGBA", dropdown.highlight_color, "The marked row of the open list. Channels 0..1."),
            "normal": optional("RGBA", dropdown.normal, "Multiplies the dropdown and its descendants. Channels 0..1."),
            "highlighted": optional("RGBA", dropdown.highlighted, "Tint when hovered or focused. Channels 0..1."),
            "pressed": optional("RGBA", dropdown.pressed, "Tint while held. Channels 0..1."),
            "disabled": optional("RGBA", dropdown.disabled, "Tint when Interactable is off. Channels 0..1.")
        },
        "ui_slider": {
            "interactable": optional("boolean", true, "Requires a Rect Transform on the same object under a Canvas. The same-object Image is the track."),
            "min_value": optional("number", 0, "Below max_value."),
            "max_value": optional("number", 1, "Above min_value."),
            "value": optional("number", 0, "Within min_value..max_value. Scripts read and set it; on_value_changed runs when a player changes it."),
            "whole_numbers": optional("boolean", false, "Round to integers and step by 1."),
            "direction": optional("enum", "right", "left, right, up or down: the way the value grows."),
            "fill_color": optional("RGBA", slider.fill_color, "Color of the filled part. Channels 0..1."),
            "handle_color": optional("RGBA", slider.handle_color, "Color of the handle. Channels 0..1."),
            "normal": optional("RGBA", slider.normal, "Multiplies the slider and its descendants. Channels 0..1."),
            "highlighted": optional("RGBA", slider.highlighted, "Tint when hovered or focused. Channels 0..1."),
            "pressed": optional("RGBA", slider.pressed, "Tint while dragged or held. Channels 0..1."),
            "disabled": optional("RGBA", slider.disabled, "Tint when Interactable is off. Channels 0..1.")
        },
        "ui_canvas": {
            "sort_order": optional("integer", 0, "Root Canvas order, low to high. Ties use Hierarchy order."),
            "reference_height": optional("number", 1080, "1..16384 reference pixels. Viewport height divided by reference height scales descendant offsets and fonts."),
            "safe_area": optional("boolean", false, "On screen, keeps the elements directly on the Canvas, and so their children, clear of a phone's notch and system bars. On a desktop the safe area is the whole window. Not used in Space World."),
            "mirror_right_to_left": optional("boolean", false, "While the shown language reads from right to left, left and right change places on this Canvas: anchors, Layout Groups, scrolling rows, text alignment, slider and fill directions. Pictures are not turned round. Scripts keep reading and writing the authored positions."),
            "world": optional("object or null", Value::Null, "Space World: {size, pixels_per_metre, face_camera, double_sided, reach, blocked_by}. The Canvas is a surface at its object instead of the screen. size [width, height] in metres, 0.01..100 each; reference_height units span its height. pixels_per_metre 1..8192 sets sharpness only. face_camera: off, upright or full. reach 0..1000 metres from the camera for the pointer. blocked_by: a bit per collision layer whose solid colliders keep the pointer off, all by default. Null: Space Screen.")
        },
        "ui_rect": {
            "anchor_min": optional("vec2", [0.5; 2], "Lower-left corner normalized to the parent rectangle. X goes right, Y goes up."),
            "anchor_max": optional("vec2", [0.5; 2], "Upper-right corner normalized to the parent rectangle. Each axis lies in 0..1 and min <= max."),
            "offset_min": optional("vec2", [-100, -30], "Lower-left offset in reference pixels, +X right and +Y up."),
            "offset_max": optional("vec2", [100, 30], "Upper-right offset in reference pixels, +X right and +Y up."),
            "opacity": optional("number", 1, "0..1. Multiplies the alpha of this element and its descendants. At 0 they take no pointer input and focus skips them."),
            "clip_children": optional("boolean", false, "Its descendants are drawn and take the pointer only inside this rectangle. Nested clips intersect, with each other and with scrolling Layout Groups. A control cut away entirely takes no focus."),
            "follow": optional("object or null", Value::Null, "Only on an element directly under a Canvas: {object, offset, hide_behind_camera}. Its anchor point is placed each frame where the object's world position plus offset (vec3, world units, default 0) appears on screen; anchors, offsets and size still apply from there. hide_behind_camera defaults to true. A missing or disabled object hides it.")
        },
        "ui_text": {
            "text": optional("string", "Text", "UTF-8 text, up to 16 KiB. Requires an enabled Rect Transform under a Canvas to draw. `{action:jump}` shows the key or button for that Input Action on the device in use; `\\{action:jump\\}` writes it."),
            "key": optional("string", "", "Localization key, up to 128 bytes. In Play, when a script has registered a string for this key in the current language with host.locale, that string is shown in place of text. Empty for none."),
            "font_size": optional("number", 24, "1..1024 reference pixels"),
            "color": optional("RGBA", [1; 4], "Each channel 0..1"),
            "align_x": optional("enum", "center", "left, center, right or start. start is the side the shown language starts on: left, or right for a language that reads from right to left."),
            "align_y": optional("enum", "center", "top, center, bottom"),
            "wrap": optional("boolean", true, "Wrap to the Rect Transform's width"),
            "font": optional("string", "", "Project path of one of the Game Fonts in Project Settings > Localization to draw with first, such as Assets/Fonts/Title.ttf. Empty uses the list in order. A character it lacks comes from the rest of the list, then the built-in font. A path not in the list draws with the default and warns once."),
            "rich_text": optional("boolean", false, "Read tags in the text: `<b>`, `<i>`, `<color=red>` or `<color=#rrggbb>`, `<size=150%>`, each closed as `</b>`. `&lt;` `&gt;` `&amp;` write `<` `>` `&`. A mistake shows the text as typed and warns once."),
            "bold_font": optional("string", "", "Game Font for `<b>` runs, as font. Empty draws them in the Text's own font: no bolder weight."),
            "italic_font": optional("string", "", "Game Font for `<i>` runs, as font. Empty slants the Text's own font."),
            "fit_width": optional("boolean", false, "The Rect Transform's width follows the measured text on one line plus fit_padding. In a Layout Group that stretches its children, the group's width wins."),
            "fit_height": optional("boolean", false, "The Rect Transform's height follows the measured text plus fit_padding; with wrap on and fit_width off, the text wraps to the rectangle's width."),
            "fit_padding": optional("vec2", [0; 2], "Reference units added on each side of a fitted axis: [left and right, top and bottom], 0..1000."),
            "fit_parent": optional("boolean", false, "The parent's Rect Transform takes the fitted size too, so a button fits its label. Ignored under a Layout Group, and for any but the parent's first such child.")
        },
        "ui_image": {
            "texture": optional("ID or null", Value::Null, "Base Color texture asset ID, or omit for a solid rectangle."),
            "color": optional("RGBA", [1; 4], "Each channel 0..1"),
            "fill": optional("number", 1, "Visible fraction in 0..1"),
            "fill_direction": optional("enum", "right", "left, right, up, down. Direction of growth."),
            "draw_as": optional("enum", "simple", "simple stretches the whole texture; sliced keeps the border corners at their size, stretches the edges along one axis and the middle along both. A fill shows part of a sliced image, cut like a simple one."),
            "border": optional("number[4]", [0; 4], "[left, right, top, bottom] of a sliced image in texture pixels, 0..16384; one texture pixel is one reference unit. Left plus right fits the texture's width, top plus bottom its height. A smaller rectangle shrinks the borders in proportion."),
            "fill_center": optional("boolean", true, "Whether a sliced image draws its middle.")
        },
        "foliage": {
            "geometry": optional("object", json!({"type":"cube"}), "Same geometry as Mesh Renderer. An imported mesh must be ready in Assets."),
            "material": optional("ID or null", Value::Null, "Existing scene material for the prototype."),
            "placements": optional("array", json!([]), "Local [x,y,z,yaw,scale] tuples, with yaw in radians and positive uniform scale. Up to 200000 placements across a scene. Use scene_components_edit stamp_foliage on an enabled group beneath terrain and scene_components_inspect with placements_offset to page the result. Replacing a Foliage component without this field preserves the placements."),
            "draw_distance": optional("number or null", Value::Null, "Metres from the camera, 1..100000. Plants beyond it are not drawn and cast no shadow; over its last quarter they thin out and shrink. Omit to draw every plant."),
            "wind_response": optional("number", 0, "0..1. How far the plants sway in the scene's wind, by height above each plant's base. 0 does not move.")
        },
        "mesh_renderer": {
            "geometry": required("object", "{type:cube}, {type:primitive, shape:sphere|capsule|triangular_prism|cylinder|plane}, or {type:imported, asset:mesh ID}"),
            "lod_levels": optional("array", json!([]), "Ordered {screen_height, geometry} levels after the base geometry. Fractions must be strictly descending in (0,1]. Each level applies strictly below its threshold. While an object stays in view its level changes only a tenth past the threshold."),
            "cross_fade": optional("boolean", false, "In Play an opaque or cutout object fades between its levels over 0.3 s of game time instead of changing at once. Both levels draw meanwhile. Blend materials change at once. Saved only when true."),
            "shapes": optional("object", json!({}), "Blend shape weights by shape name, each 0..1, for example {\"Smile\": 0.5}. The names are the ones the mesh's model gives its morph targets. A weight of 0 is not saved. The 8 largest draw at once."),
            "tint": required("RGBA", "Four numbers in 0..1"),
            "material": optional("ID or null", Value::Null, "Existing scene material"),
            "cast_shadows": optional("string", json!("on"), "on, off or shadows_only. off draws without a shadow; shadows_only casts a shadow without drawing, and the editor's Scene view draws it while selected."),
            "static": optional("boolean", false, "Marks scenery that does not move. Saved only when true. Bake Lighting bakes sky and bounce light into its lightmap or vertices.")
        },
        "script": {
            "binding": required("object", "For a Lua asset use {object_id:owner ID, source_id:Lua asset ID, enabled:same as component, properties:{}}. Up to 64 saved overrides. For Lua modules with a properties table, values follow the declared type and defaults are omitted. Values use {type,value}, with types number, bool, text, vec3, object_ref, asset_ref, prefab_ref, scene_ref, sound_ref and sensor_ref. Reference values use stable object or asset IDs; a scene_ref uses a saved scene's file name, such as room.scene.json. Legacy bindings can use a tagged target in place of object_id, plus optional state_defaults and commands."),
            "source_kind": optional("enum or null", Value::Null, "asset for a Lua asset; omit for embedded or baked source"),
            "movement": optional("enum", "ordinary", "ordinary or kinematic_sphere (file-backed only)")
        },
        "collider": {
            "role": required("enum", "blocker or sensor"),
            "offset": required("vec3", coordinates),
            "shape": required("object", "{type:box, half_extents:[x,y,z]}, {type:sphere, radius:r}, {type:capsule, radius:r, height:h}, {type:mesh, convex?:boolean}, or {type:polygon, points:[[x,y],...], depth?:d}. Half extents, radius and depth 0.001..1000; capsule full Y height from twice the radius to 2000. Mesh convex defaults to false and uses the first Mesh Renderer on the same object. Dynamic bodies always use the hull. Polygon: 3..32 points in -1000..1000 in the object's XY plane, either way round, concave allowed, edges must not cross; depth defaults to 1 along Z."),
            "friction": optional("number", crate::DEFAULT_COLLIDER_FRICTION, "0..1. Ignored while material is set."),
            "bounciness": optional("number", 0, "0..1. Ignored while material is set."),
            "material": optional("ID or null", Value::Null, "Asset ID of a Physics Material file (.physmat.json, see project_physics_material_create). Its friction, bounciness and combine rules replace this collider's own; editing the file changes every collider that names it. A missing file stops Play with an error naming it. null or omitted uses friction and bounciness here, combining friction by minimum and bounciness by maximum."),
            "one_way": optional("enum or null", Value::Null, "up, down, left or right: a one-way platform bodies and Character Controllers land on from that side (the collider's own axes) and pass through from the others. Blockers only. null or omitted is an ordinary collider. Scripts drop through with RigidBody:drop_through(seconds) or CharacterController:drop_through(seconds).")
        },
        "camera": {
            "view": required("object", "Transform: {type:transform_perspective, vertical_fov_degrees:10..120} or {type:transform_orthographic, vertical_size:0.01..10000, clip:{near,far}}. Optional aspect_ratio:0.01..100. Perspective clip is optional; near > 0, far > near if given. Orbit: {anchor, yaw, pitch, distance, vertical_fov_degrees}; anchor is {type:fixed,position:vec3} or {type:follow,target_id,offset:vec3}, coordinates within ±10000, yaw within ±10000 radians, pitch within ±89° in radians, distance 0.1..1000, FOV 10..120°. Third Person Follow uses type:third_person_follow and the fields described below. A Transform view's optional look_at, described below, turns it toward an object; an orthographic one's optional follow slides it to keep an object in view."),
            "priority": optional("integer", 0, "Signed 32-bit whole number. Highest enabled gameplay Camera priority supplies the primary Game view. Ties prefer gameplay_camera, then Hierarchy order."),
            "output": optional("object or null", Value::Null, "{type:viewport, rect:[x,y,width,height], primary:boolean, order:integer} with normalized bottom-left coordinates; or {type:texture, name:ID, size:[width,height], format:rgba8_srgb, excluded_objects?:[object IDs]} with 1..4096 pixel dimensions. Omit for the legacy full Game view. Only primary viewports and cameras without an output enter gameplay selection.")
        },
        "animator": {
            "binding": required("object", "{clip:clip asset ID, looping:boolean, targets:{source node path:descendant object ID}}; 1..1024 targets, driven by one animator"),
            "start_playback": optional("object", json!({"type":"on_play"}), "{type:on_play} or {type:on_button_press, action_id:button action ID}"),
            "playback_speed": optional("number", 1, "Positive and finite"),
            "state_machine": optional("object or null", Value::Null, "{entry_state:name, states:[{name,clip?,blend?,events?,looping?,speed?,position?}], parameters?:{name:{type:bool|float|int|trigger,default?}}, transitions?:[{from?,to,duration?,has_exit_time?,exit_time?,conditions?}], layers?:[{name,clip,mask_root,weight,weight_parameter?,blending?,reference_time?}], groups?:[{name,entry,members:[name],position?}]}. Each state uses clip or blend. Blend is {parameter,children:[{clip,threshold}]} with a declared Float parameter and two or more children in strictly rising threshold order; with parameter_y (a second Float) each child also has threshold_y and positions need only differ. Events are [{name,time,clip?}], with normalized time in 0..1 and optional clip from the motion. Position is [x,y], where the editor graph draws the state. Up to 256 states, 256 parameters and 2048 transitions. Layers apply in list order"),
            "root_motion": optional("object or null", Value::Null, "{node:binding node key of the root bone, target?:object ID, include_height?:boolean default false}. The root bone's ground travel (X, Z and turn about Y) moves target instead of the bone: the Animator's object by default, or one of its parents. Through its Character Controller when target has one, so walls stop it. include_height moves target up and down too; otherwise height stays on the bone. Base clips and layers whose mask holds the root bone count, weighted as the pose. Lua animator.root_motion switches it in Play")
        },
        "light": {
            "color": required("RGB", "Three numbers in 0..1"),
            "intensity": required("number", "0..16"),
            "kind": required("object", "{type:directional}, {type:point, range}, {type:spot, range, inner_degrees, outer_degrees}, or {type:area, shape, range, two_sided}: a flat shape, {type:rectangle, width, height} or {type:disc, radius} in the object's local XY plane, that lights from its whole face along local -Z and is not changed by the object's scale; range 0.1..10000, measured from the nearest point of an area shape, 0 <= inner < outer <= 90. Optional shadow object defaults to disabled; enabled:boolean, depth_bias_texels and normal_bias_texels in 0..4, optional softness in 0..1 (0 sharp, 1 widens the edge over 4 shadow texels), quality:standard|high for directional.")
        },
        "rigid_body": {
            "body_type": optional("enum", "dynamic", "dynamic, kinematic or static; one body per object, mutually exclusive with character_controller"),
            "mass": optional("number", 1, "0.001..1000000"),
            "linear_damping": optional("number", 0, "0..1000"),
            "angular_damping": optional("number", 0.05, "0..1000"),
            "gravity_scale": optional("number", 1, "-100..100"),
            "lock_translation": optional("boolean[3]", [false; 3], flags),
            "lock_rotation": optional("boolean[3]", [false; 3], flags),
            "ccd": optional("boolean", false, "true enables continuous collision detection"),
            "wind": optional("number", 0, "0..100: how much the scene's wind and wind_zone push a Dynamic body. At 1, wind of strength 1 speeds it up by 10 units per second squared, whatever its mass")
        },
        "joint": {
            "kind": optional("enum", "fixed", "fixed, hinge, slider, ball or spring"),
            "connected_body": optional("ID or null", Value::Null, "Other body object ID, or null to anchor to the world"),
            "anchor": optional("vec3", [0; 3], coordinates),
            "connected_anchor": optional("vec3", [0; 3], coordinates),
            "axis": optional("vec3", [0, 1, 0], "Finite; squared length greater than 1e-8"),
            "limits": optional("number[2] or null", Value::Null, "Finite ordered [min,max] for a hinge (radians) or slider (units), measured on the owning object: positive is the positive way about or along the axis"),
            "rest_length": optional("number", 1, "0..10000"),
            "stiffness": optional("number", 10, "0..1000000"),
            "damping": optional("number", 1, "0..1000000"),
            "collide_connected": optional("boolean", false, "true allows the connected bodies to collide"),
            "motor": optional("object or null", Value::Null, "{target_velocity, max_force} drives a hinge (radians per second, torque) or slider (units per second, force). A positive velocity turns or moves the owning object the positive way about or along the axis. Velocity -10000..10000; max force 0..1000000000. Scripts change it with the Joint handle's set_motor_velocity.")
        },
        "character_controller": {
            "radius": optional("number", 0.4, "0.05..100; one controller per object, mutually exclusive with rigid_body"),
            "height": optional("number", 1.8, "0.1..200 and at least twice the radius"),
            "offset": optional("vec3", [0; 3], coordinates),
            "slope_limit_degrees": optional("number", 45, "0..89"),
            "step_height": optional("number", 0.35, "0..10"),
            "skin_width": optional("number", 0.02, "0.001..1"),
            "snap_to_ground": optional("number", 0.2, "0..10")
        },
        "skin": {
            "joints": required("ID array", "1..256 existing joint object IDs in palette order; one skin per object"),
            "inverse_bind_matrices": required("matrix array", "One 16-number finite column-major inverse bind matrix per joint")
        }
    });
    catalog["ui_on_screen_control"] = json!({
        "control": optional("enum", "stick", "stick or button. Requires a Rect Transform on the same object under a Canvas on screen, and no Button, Slider, Input Field, Toggle or Dropdown there. It is the largest circle in the middle of the rect, held by one finger or the mouse."),
        "action": optional("string", "", "ID of the project's Input Action it feeds, beside its keys, mouse and gamepad: a 1D or 2D Axis for a stick, a Button for a button. Empty for none."),
        "color": optional("RGBA", on_screen.color, "The disc, over a same-object Image. Channels 0..1; alpha 0 for none."),
        "active_color": optional("RGBA", on_screen.active_color, "A stick's knob, or a button's disc while held. Channels 0..1."),
        "touch_only": optional("boolean", false, "Shown and working only while touch is the device in use.")
    });
    catalog["joint"]["break_force"] = optional("number or null", Value::Null, "0.001..1000000000 newtons: past this pull the joint lets go for the rest of Play and scripts on both objects hear on_joint_break. A resting mass pulls with mass times gravity. null never breaks");
    catalog["joint"]["break_torque"] = optional(
        "number or null",
        Value::Null,
        "0.001..1000000000 newton metres: the same for the twist about the anchor",
    );
    catalog["animator"]["state_machine"]["layers"] = animator_layers_schema();
    catalog["animator"]["state_machine"]["groups"] = animator_groups_schema();
    catalog["light_probe_volume"] = json!({
        "size": optional("number[3]", [8.0, 3.0, 8.0], "Full width, height and depth of the box, each positive. The object's transform places, turns and scales it."),
        "probes": optional("integer[3]", [4, 2, 4], "Probes along X, Y and Z, corners included: 2..8 each, at most 256 in all."),
        "intensity": optional("number", 1.0, "Nonnegative linear diffuse multiplier."),
        "blend_distance": optional("number", 1.0, "Nonnegative distance outside the box over which its light fades to single Light Probes or the sky."),
        "baked": optional("object", serde_json::Value::Null, "{texture,inputs}: the baked Assets/BakedLighting .hdr and what the bake read, or null. scene_light_probe_bake fills it; an unbaked volume lights nothing.")
    });
    catalog["behavior_tree"] = json!({
        "blackboard": optional("array", json!([]), "Up to 256 keys {name,type,value?}. Types number, boolean, text, vector ([x,y,z]) or object (an object ID). Unique ID-style names."),
        "root": optional("node", crate::behavior_tree::BehaviorTree::default().root, "Up to 256 nodes, depth 32, named by path like root.children[0]. {type:selector|sequence,children:[..]} (not empty); conditions {type:target_within,tag,distance}, {type:can_see,tag,distance,angle?,eye_height?,target_height?,blocking_layers?,store?} (store is an object key; angle is degrees across about the object's +Z, 360 when omitted; heights are added to the positions the ray joins; blocking_layers is a mask, bit n for layer n, every layer when omitted), {type:heard_noise,tag?,memory?,store?} (a noise a script made with host.ai.noise(position, radius[, tag]) reached the agent within the last memory seconds, 5 when omitted; store is a vector key), {type:find_spot,store,radius?,count?,interval?,rules} (stores in a vector key the best of count points on reachable ground within radius of the agent, at most once every interval seconds, and fails when none passes; 1 to 8 rules of {type:agent_distance,prefer?,weight?}, {type:tag_distance,tag,prefer?,weight?}, {type:hidden_from|visible_to,tag,weight?,required?} with prefer near|far and required true when omitted), {type:blackboard_is_set,key}, {type:script_check,function}; tasks {type:move_to_tag,tag}, {type:move_to,key} (object or vector key), {type:wait,seconds}, {type:set_blackboard,key,value?} (no value clears), {type:script_task,function}. A script node calls a function in a Script's functions table on this object: a check returns true or false, a task \"running\", \"success\" or \"failure\". Requires a Nav Agent; not with an AI Controller.")
    });
    let particle = crate::particles::ParticleSystem::default();
    let sprite = crate::sprite::SpriteRenderer::default();
    catalog["sprite_renderer"] = json!({
        "texture": optional("ID or null", sprite.texture, "Base Color texture asset ID. Where it is transparent the sprite is too. null draws a plain rectangle."),
        "color": optional("RGBA", sprite.color, "Multiplies the texture, alpha included. Channels 0..1."),
        "size": optional("number[2]", sprite.size, "Width and height in scene units, each above 0 and at most 10000, before the object's scale. The sprite lies in the object's XY plane; nearer sprites draw over farther ones. Unused once frames are cut: each frame draws at its pixels over pixels_per_unit."),
        "flip_x": optional("boolean", sprite.flip_x, "Mirror left to right."),
        "flip_y": optional("boolean", sprite.flip_y, "Mirror top to bottom."),
        "columns": optional("integer", sprite.columns, "1..256: the texture is a grid sheet this many cells across"),
        "rows": optional("integer", sprite.rows, "1..256 cells down the sheet"),
        "frame": optional("integer", sprite.frame, "The frame shown from 0: an index into frames, or without frames a cell below columns*rows, counted left to right then top to bottom"),
        "sorting_order": optional("integer", sprite.sorting_order, "-32768..32767, like Unity's Order in Layer: a higher order draws over a lower one whatever their distance; equal orders draw nearer over farther"),
        "sorting_layer": optional("integer", sprite.sorting_layer, "Sorting Layer ID from scene_inspect project_physics.sorting_layers; layers draw in list order before sorting_order. 0 is Default; a removed layer's draws draw on Default"),
        "animation": optional("object or null", sprite.animation, "{fps:0.1..240 default 12, first:frame default 0, last:frame or omitted for the last, looping default true, play_on_start default true}: plays frames first..last in Play without a script. Scripts use the SpriteRenderer handle. null or omitted is off."),
        "sheet_size": optional("integer[2]", sprite.sheet_size, "The sheet's [width, height] in pixels, 1..16384, that frames are cut from; required with frames, [0,0] without"),
        "frames": optional("array", json!([]), "Up to 4096 {rect:[left,top,width,height] pixels from the sheet's top-left, inside sheet_size, pivot?:[x,y] default [0.5,0.5]}. The pivot is a fraction of the frame from its bottom-left, -10..10, placed on the object's origin. Empty uses the columns by rows grid."),
        "pixels_per_unit": optional("number", sprite.pixels_per_unit, "0.01..100000 sheet pixels per scene unit for cut frames"),
        "clips": optional("array", json!([]), "Up to 256 {name:1..64 bytes, unique, frames:[frame,...] 1..4096 in play order, fps?:0.1..240 default 12, mode?:loop|ping_pong|once default loop}. Lua play(name) plays one; once holds its last frame."),
        "default_clip": optional("string or null", Value::Null, "A clip name that plays when Play starts, before any animation"),
        "lit": optional("boolean", sprite.lit, "true: light_2d components light it, and it is black where none reaches. false shows the picture's own colors. light components never change it."),
        "rig": optional("ID or null", Value::Null, "Mesh asset ID of a .rig2d file: its mesh is drawn in place of the rectangle, bent by the skin component on the same object, whose joints are the rig's bones in order. flip_x and flip_y mirror the bent picture about the object's origin and leave the bones in place. Omit for none.")
    });
    let tilemap = crate::tilemap::Tilemap::default();
    catalog["tilemap"] = json!({
        "texture": optional("ID or null", tilemap.texture, "Tile sheet texture asset ID; null draws plain squares."),
        "columns": optional("integer", tilemap.columns, "1..256 tiles across the sheet"),
        "rows": optional("integer", tilemap.rows, "1..256 tiles down the sheet"),
        "cell_size": optional("number", tilemap.cell_size, "0.01..32 scene units per cell"),
        "width": optional("integer", tilemap.width, "1..256 cells across"),
        "height": optional("integer", tilemap.height, "1..256 cells up"),
        "cells": optional("string", "", "Base64 of width*height little-endian u16, row 0 at the bottom; 0 empty, n is sheet tile n-1 (left to right, top to bottom). Empty is all empty. Paint with one scene_components_edit paint_tiles edit {object_id, component_id, cells:[[x,y,tile],...] (up to 4096), fill:[x0,y0,x1,y1,tile]}, or flood:[x,y,tile] alone to set the cells joined side by side to (x,y) holding its tile (any tile of one rule tile counts as one), as the Tile Palette's Fill; tile 0 erases. With rule_tile:<name>, any non-zero tile paints that rule tile and neighbours re-pick. scene_components_inspect returns rows, bottom first; page with placements_offset."),
        "collision": optional("boolean", false, "Painted cells block like Box Colliders 1 unit deep."),
        "layers": optional("array", json!([]), "1..8 {name:1..64 bytes, unique, cells?:as cells, order?:integer added to sorting_order, visible?:boolean (default true), collision?:boolean}, drawn first to last; a hidden layer neither draws nor takes paint. Omit for one layer named Layer 1 kept in the top-level cells and collision, which must then be absent. paint_tiles takes layer:<name>; without it, the first layer."),
        "one_way_tiles": optional("array", tilemap.one_way_tiles, "Up to 64 distinct tile numbers, as in cells (1..columns*rows), whose cells are one-way platforms: bodies land on them from above and pass through from below and the sides. Needs collision on the cell's layer."),
        "rule_tiles": optional("array", tilemap.rule_tiles, "Up to 16 {name:1..64 bytes, unique, tile:the top-left tile number of a 4x4 block of the sheet}; blocks fit the sheet and do not overlap. A cell whose tile lies in a block belongs to that rule tile and shows the block piece its up/right/down/left neighbours of the same rule tile pick. Block rows top to bottom: a 3x3 patch of corners, edges and centre, a vertical strip in column 4, a horizontal strip in row 4, the single tile at the bottom right. Paint with paint_tiles rule_tile."),
        "animated_tiles": optional("array", tilemap.animated_tiles, "Up to 32 {tile:tile number painted in cells (1..columns*rows), each listed once, frames:1..64 tile numbers shown in turn, fps:0.1..240}. Cells keep tile and all show frames[floor(game time*fps) mod len] in step; editing shows frames[0]. Collision, one_way_tiles, rule_tiles, Lua get_cell and saves see tile, never a frame. A rule tile piece listed here animates."),
        "sorting_order": optional("integer", tilemap.sorting_order, "-32768..32767, as sprite_renderer"),
        "sorting_layer": optional("integer", tilemap.sorting_layer, "Sorting Layer ID, as sprite_renderer"),
        "color": optional("RGBA", tilemap.color, "Multiplies the texture. Channels 0..1."),
        "lit": optional("boolean", tilemap.lit, "As sprite_renderer: light_2d components light every layer of it.")
    });
    let decal = crate::decal::Decal::default();
    catalog["decal"] = json!({
        "texture": optional("ID or null", decal.texture, "Base Color texture asset ID projected onto the opaque surfaces inside the box; null paints the color alone. The top of the texture faces the object's -Z."),
        "color": optional("RGBA", decal.color, "Multiplies the texture, alpha included. Channels 0..1. A decal paints its own color over the surface; it cannot read the surface's color."),
        "normal_texture": optional("ID or null", decal.normal_texture, "Normal map texture asset ID, imported as data_linear, projected as texture is: it bends the surface the decal lights, so a crack looks dented. null leaves the surface's own direction."),
        "normal_strength": optional("number", decal.normal_strength, "0..2, how far normal_texture bends the surface; 0 is flat. Fades with the decal's alpha."),
        "roughness": optional("number", decal.roughness, "0.08..1, how rough the decal is lit: low is glossy, such as a wet patch; high is matte."),
        "metallic": optional("number", decal.metallic, "0..1, how metallic the decal is lit."),
        "size": optional("number[3]", decal.size, "The box [x, y, z] in scene units, each above 0 and at most 10000, before the object's scale, centred on the object. It projects along the object's local -Y onto its XZ plane, follows uneven ground and covers anything opaque inside it. One per object, not beside a mesh_renderer, sprite_renderer or water. Shows in the Surface HDR display only; not on blended surfaces."),
        "fade": optional("number", decal.fade, "0..1, the share of the box depth over which it fades out at the far (-Y) side, and of the turn away over which it fades on surfaces not facing +Y; 0 is a hard edge."),
        "sorting_order": optional("integer", decal.sorting_order, "-32768..32767, as sprite_renderer: a higher order draws over a lower one where decals overlap"),
        "sorting_layer": optional("integer", decal.sorting_layer, "Sorting Layer ID, as sprite_renderer")
    });
    let line = crate::ribbon::LineRenderer::default();
    catalog["line_renderer"] = json!({
        "points": optional("number[3] array", &line.points, "2..256 points [x,y,z], each axis -1000000..1000000. A camera-facing ribbon runs through them in order, in the object's space unless use_world_space. Lua LineRenderer:set_points and set_point replace them in Play only."),
        "use_world_space": optional("boolean", line.use_world_space, "The points are world positions and stay put when the object moves."),
        "loop": optional("boolean", line.looped, "Join the last point to the first; the way back counts as part of the length. With texture_mode tile, a whole number of copies fits it. A line of fewer than three places stays open."),
        "start_width": optional("number", line.start_width, "0..1000 scene units at the first point; the width follows the distance along the line to end_width."),
        "end_width": optional("number", line.end_width, "0..1000 scene units at the last point."),
        "start_color": optional("RGBA", line.start_color, "Colour at the first point, alpha included; channels 0..1. It follows the distance along the line to end_color."),
        "end_color": optional("RGBA", line.end_color, "Colour at the last point; channels 0..1."),
        "width_curve": optional("object or null", line.width_curve, "{keys:[{time,value,ease}]}: 1..64 keys as particle_system size_curve, times 0..1 from the first point to the last, values 0..1000 that multiply start_width. Replaces end_width. null or omitted is off."),
        "gradient": optional("object or null", line.gradient, "{colors:[{time,color:[r,g,b]}],alphas:[{time,alpha}]}: 2..8 of each, strictly increasing times 0..1 from the first point to the last, channels 0..1; colors omitted is white, alphas omitted is opaque. Replaces start_color and end_color. null or omitted is off."),
        "end_cap": optional("enum", line.end_cap, "flat cuts the ribbon straight at its ends; round adds a half circle past each, as wide as the ribbon there. Unused with loop."),
        "texture": optional("ID or null", line.texture, "Base Color texture asset ID shown along the ribbon, its height across it. The colours or the gradient multiply it, and its alpha replaces the soft edges. null is plain colour."),
        "texture_mode": optional("enum", line.texture_mode, "stretch shows the texture once from the first point to the last; tile repeats it every tile_length."),
        "tile_length": optional("number", line.tile_length, "0.001..10000 scene units one copy covers, for tile."),
        "scroll": optional("number", line.scroll, "-1000..1000 lengths of the texture a second it moves from the first point towards the last, on game time in Play."),
        "blend": optional("enum", line.blend, "alpha or additive, as particle_system. Drawn with blended surfaces, at most 256 lines and trails a scene.")
    });
    let trail = crate::ribbon::TrailRenderer::default();
    catalog["trail_renderer"] = json!({
        "time": optional("number", trail.time, "0.05..30 seconds a point stays on the trail. In Play the object leaves a camera-facing ribbon through where it was over that time; when it stops, the trail shortens to nothing. Not drawn while editing."),
        "start_width": optional("number", trail.start_width, "0..1000 scene units at the object; the width follows the point's age to end_width."),
        "end_width": optional("number", trail.end_width, "0..1000 scene units at the tail."),
        "start_color": optional("RGBA", trail.start_color, "Colour at the object, alpha included; channels 0..1."),
        "end_color": optional("RGBA", trail.end_color, "Colour at the tail; channels 0..1. Alpha 0 fades the trail out."),
        "width_curve": optional("object or null", trail.width_curve, "{keys:[{time,value,ease}]}: 1..64 keys as particle_system size_curve, times 0..1 from the object to the tail, values 0..1000 that multiply start_width. Replaces end_width. null or omitted is off."),
        "gradient": optional("object or null", trail.gradient, "{colors:[{time,color:[r,g,b]}],alphas:[{time,alpha}]}: 2..8 of each, strictly increasing times 0..1 from the object to the tail, channels 0..1; colors omitted is white, alphas omitted is opaque. Replaces start_color and end_color. null or omitted is off."),
        "end_cap": optional("enum", trail.end_cap, "flat cuts the ribbon straight at its ends; round adds a half circle past each, as wide as the ribbon there."),
        "texture": optional("ID or null", trail.texture, "Base Color texture asset ID shown along the ribbon, its height across it. The colours or the gradient multiply it, and its alpha replaces the soft edges. null is plain colour."),
        "texture_mode": optional("enum", trail.texture_mode, "stretch shows the texture once from the object to the tail; tile repeats it every tile_length."),
        "tile_length": optional("number", trail.tile_length, "0.001..10000 scene units one copy covers, for tile."),
        "scroll": optional("number", trail.scroll, "-1000..1000 lengths of the texture a second it moves from the object towards the tail, on game time in Play."),
        "blend": optional("enum", trail.blend, "alpha or additive, as particle_system."),
        "emitting": optional("boolean", trail.emitting, "Add new points while the object moves. Lua TrailRenderer:set_emitting changes it in Play and clear() empties the trail.")
    });
    catalog["two_bone_ik"] = json!({
        "target": optional("ID or null", Value::Null, "Object the end bone reaches for: this object (a hand or foot) is the end, its parent the middle bone (forearm, shin) and its grandparent the upper bone. Solved in Play after animation, root motion, scripts and Nav Agents. Not one of the three bones; null does nothing. Scripts cannot move the three bones while it is on."),
        "pole": optional("ID or null", Value::Null, "Object the middle joint (elbow, knee) bends toward; null keeps the bend of the animated pose. Not one of the three bones."),
        "weight": optional("number", 1.0, "0..1: 0 keeps the animated pose, 1 reaches the target. Lua TwoBoneIk.weight reads and writes it."),
        "match_rotation": optional("boolean", false, "The end bone also takes the target's world rotation. With stick_to_ground it tilts to the ground's slope instead."),
        "stick_to_ground": optional("object or null", Value::Null, format!("Place the end bone (a foot) on the ground under its animated position instead of on target, which it then ignores. {{reach_up, reach_down, lifted_above, hips}}, each optional. Each tick a ray from reach_up metres above the character's own ground under the foot (the height of the character's origin: the highest object above the chain with an Animator, Character Controller or Rigid Body, else the topmost) goes down to reach_down below it, ignoring the character's own colliders and sensors; the foot moves up or down by the height of what it meets. reach_up, reach_down: 0..100 m, default {DEFAULT_REACH}. lifted_above: 0..100 m, default {DEFAULT_LIFTED_ABOVE}; a foot the animation holds higher than this above the origin swings free. hips: ID or null, a bone above the chain lowered by the larger drop of the feet naming it before the legs bend. No ground in reach, or no physics in the scene, leaves the animated foot. null or omitted is off.", DEFAULT_REACH = crate::two_bone_ik::DEFAULT_REACH, DEFAULT_LIFTED_ABOVE = crate::two_bone_ik::DEFAULT_LIFTED_ABOVE).as_str())
    });
    let look = crate::look_at::LookAt::default();
    catalog["look_at"] = json!({
        "target": optional("ID or null", Value::Null, "Object this bone (a head) turns toward, in Play after animation and before Two Bone IK. Not this object; null leaves the animated pose. Lua LookAt.target reads and sets it. Scripts cannot move the bone while it is on."),
        "forward_axis": optional("enum", look.forward_axis.name(), "z, -z, x, -x, y or -y: the bone's own axis that points the way it faces. Left-right turns are about the bone's +Y, or its +Z when forward is y or -y."),
        "weight": optional("number", look.weight, "0..1: 0 keeps the animated pose, 1 turns all the way. Lua LookAt.weight reads and writes it."),
        "left_right_limit": optional("number", look.left_right_limit, "0..180 degrees left or right of the animated pose, in the bone's parent's space. A target past it holds the bone at the limit; one behind keeps the side the bone was turned to."),
        "up_down_limit": optional("number", look.up_down_limit, "0..90 degrees up or down from the animated pose."),
        "speed": optional("number", look.speed, "Degrees a second the turn may change by, above 0 up to 100000. Play starts from the animated pose."),
        "parent_share": optional("number", look.parent_share, "0..1 of the turn the bone's parent (a neck) makes; the bone makes the rest. Above 0 needs a parent, which scripts then cannot move.")
    });
    let vehicle = crate::vehicle::Vehicle::default();
    let wheel = crate::vehicle::Wheel::default();
    let default_engine = crate::vehicle::Engine::default();
    catalog["vehicle"] = json!({
        "max_engine_force": optional("number", vehicle.max_engine_force, "0..1e9 newtons at full throttle, shared between the wheels that drive. Needs a Dynamic rigid_body on the same object; its forward is the object's -Z. Lua Vehicle.throttle (-1..1, negative reverses), brake (0..1) and steer (-1..1, positive right) drive it. Without an engine, top speed comes from the rigid_body's linear_damping. Unused while engine is set."),
        "max_brake_force": optional("number", vehicle.max_brake_force, "0..1e9 newtons at full brake, shared between all wheels. Braking wins over throttle on a wheel."),
        "max_steer_degrees": optional("number", vehicle.max_steer_degrees, "0..89 degrees the steering wheels turn at full lock."),
        "wheels": optional("array", &vehicle.wheels, format!("1..8 wheels {{object, position, radius, rest_length, stiffness, damping, grip, steers, drives}}. object: ID or null, a child of this object shown as the wheel; in Play it rides the suspension, steers and spins, and scripts cannot move it; it and its children hold no rigid_body or blocker collider. position: [x,y,z] top of the suspension in this object's space, default [0,0,0]. radius: 0.001..1000 m, default {}. rest_length: 0..1000 m from position down to the wheel centre at rest, default {}. stiffness: spring N/m, default {}. damping: N*s/m, default {}. grip: 0..1000 share of the load the tyre can push with before sliding, default {}. steers, drives: booleans, default false. The default is four wheels: front pair steers, rear pair drives.", wheel.radius, wheel.rest_length, wheel.stiffness, wheel.damping, wheel.grip).as_str()),
        "engine": optional("object or null", Value::Null, format!("A torque curve and gearbox in place of max_engine_force; {{}} is the default engine, which the Inspector's Add Component starts with. Fields, each optional: idle_rpm (default {}) and max_rpm (default {}), 0..100000 with idle below max; the revs follow the driving wheels through the gear, held between them, and the engine stops pushing at max_rpm. torque_curve: {{keys:[{{time,value,ease}}]}}, N*m (value) at rpm (time), 1..64 keys, rpm 0..100000, torque 0..1e9; default {}. gears: 1..8 forward ratios, each 0.01..100, default {:?}. reverse_ratio: 0.01..100, default {}. final_drive: 0.01..100, default {}. Wheel force is torque times gear ratio times final_drive over the radius, shared between driving wheels. Automatic shifting moves up at shift_up_rpm (idle..max, default {}) and down at shift_down_rpm (idle..below up, default {}), pausing shift_time seconds (0..10, default {}) with no drive after each change; negative throttle near rest selects reverse, and throttle against the gear brakes. Lua reads Vehicle.rpm and gear, sets handbrake and automatic, and calls Vehicle:shift(gear). null or omitted is off.", default_engine.idle_rpm, default_engine.max_rpm, serde_json::to_string(&default_engine.torque_curve).unwrap(), default_engine.gears, default_engine.reverse_ratio, default_engine.final_drive, default_engine.shift_up_rpm, default_engine.shift_down_rpm, default_engine.shift_time).as_str())
    });
    let water = crate::water::Water::default();
    catalog["water"] = json!({
        "size": optional("number[2]", water.size, "Width along X and depth along Z in scene units, each above 0 and at most 100000, before the object's scale. A lit, see-through surface over the object's XZ plane that its waves move; one per object, not beside a mesh_renderer or sprite_renderer. Waves show in the Surface HDR display only."),
        "color": optional("RGB", water.color, "Colour of shallow water, linear 0..1."),
        "deep_color": optional("RGB", water.deep_color, "Colour where the ground is far below; troughs lean toward it. Linear 0..1."),
        "clarity": optional("number", water.clarity, "0.05..100 metres of depth at which the colour reaches deep_color."),
        "shore_fade": optional("number", water.shore_fade, "0..10 metres of depth over which the edge fades in where it meets the ground; 0 is a hard edge."),
        "opacity": optional("number", water.opacity, "0..1; 1 hides what is below."),
        "smoothness": optional("number", water.smoothness, "0..1; higher gives a sharper sun glint and a clearer sky reflection."),
        "wave_height": optional("number", water.wave_height, "0..100 scene units the waves rise and fall; 0 is calm. Scripts read the same waves with Water:height_at(x, z)."),
        "wave_length": optional("number", water.wave_length, "0.1..10000 scene units, crest to crest of the longest of three waves."),
        "wave_speed": optional("number", water.wave_speed, "0..1000 scene units per second. Waves move with the Play clock."),
        "direction": optional("number", water.direction, "-360..360 degrees the waves travel: 0 is +X, 90 is +Z."),
        "buoyancy": optional("number", water.buoyancy, "0..10. Lifts Dynamic rigid bodies whose centre is over the surface, on nine points, so they tilt with the waves and right themselves: 1 floats any body half submerged, below 0.5 sinks slowly, 0 is off. The Inspector's Add Component starts at 1."),
        "drag": optional("number", water.drag, "0..20 per second. Slows the speed and spin of bodies in the water so they settle."),
        "foam": optional("number", water.foam, "0..10 metres of depth the foam line covers where the water meets the ground and around anything standing in it; 0 is none. The Inspector's Add Component starts at 0.15."),
        "foam_color": optional("RGB", water.foam_color, "Colour of the shore foam and whitecaps, linear 0..1."),
        "whitecaps": optional("number", water.whitecaps, "0..1, the top fraction of each wave's rise that foams; 0 is none, 0.3 caps the tallest crests."),
        "depth": optional("number", water.depth, "0.01..100000 metres of water below the surface, before the object's scale. A point lower than this is not under water: Water:contains(x, y, z) and underwater stop there. Buoyancy does not read it."),
        "underwater": optional("boolean", water.underwater, "A camera under the waves, inside size and above depth sees the view fade to underwater_color with distance, a line where the surface cuts the view, and the surface from beneath. Surface HDR and perspective cameras only. The Inspector's Add Component starts with it on."),
        "underwater_color": optional("RGB", water.underwater_color, "What the view fades to under water, linear 0..1. Like fog it is not lit, so pick a darker one for the night."),
        "underwater_visibility": optional("number", water.underwater_visibility, "0.1..10000 metres of water through which 5% of the view is left."),
        "underwater_distortion": optional("number", water.underwater_distortion, "0..1, how much the view bends at the waterline and wavers under water; 0 is still.")
    });
    catalog["particle_system"] = json!({
        "duration": optional("number", particle.duration, "0.001..1000000 seconds"),
        "looping": optional("boolean", particle.looping, "Restart emission at the end of Duration."),
        "play_on_start": optional("boolean", particle.play_on_start, "Play when the system becomes active."),
        "max_particles": optional("integer", particle.max_particles, "1..1000000 live particles"),
        "start_lifetime": optional("number[2]", particle.start_lifetime, "Ordered [min,max] in 0.001..1000000 seconds"),
        "start_speed": optional("number[2]", particle.start_speed, "Ordered [min,max] in 0..1000000 scene units per second"),
        "start_size": optional("number[2]", particle.start_size, "Ordered [min,max] in 0..1000000 scene units"),
        "start_color": optional("RGBA", particle.start_color, "Each channel 0..1"),
        "gravity_modifier": optional("number", particle.gravity_modifier, "-100..100, multiplied by scene gravity"),
        "force": optional("number[3]", particle.force, "A steady acceleration [x,y,z] on every particle, each -1000..1000 units per second squared, in the simulation space: it turns with the object for local, world axes for world. Wind and lift; with drag particles settle to a drift of force divided by drag"),
        "wind": optional("number", particle.wind, "0..100: how much the scene's wind and wind_zone push the particles. At 1, wind of strength 1 speeds them up by 10 units per second squared; with drag they settle to a drift"),
        "drag": optional("number", particle.drag, "0..100 per second: how fast particles lose speed. 0 keeps their speed for life; with gravity they approach a fall speed of gravity divided by drag"),
        "simulation_space": optional("enum", particle.simulation_space, "local or world"),
        "emission_rate": optional("number", particle.emission_rate, "0..1000000 particles per second"),
        "bursts": optional("object array", particle.bursts, "[{time,count}]; time in seconds from 0 to Duration; count is an integer in 1..1000000"),
        "shape": optional("object", particle.shape, "{type:cone, angle_degrees:0..90, radius}, {type:sphere, radius}, or {type:box, size:[x,y,z]}; radius and each axis size in 0..1000000 scene units"),
        "color_over_lifetime": optional("object array", particle.color_over_lifetime, "[{time,color:[r,g,b,a]}]; two to four keys with strictly increasing times; time and channels in 0..1"),
        "size_over_lifetime": optional("number[2]", particle.size_over_lifetime, "Start and end size multipliers, each in 0..1000000. Ignored while size_curve is set"),
        "size_curve": optional("object or null", particle.size_curve, "{keys:[{time,value,ease}]}: 1..64 keys with strictly increasing times in 0..1 (birth to end of life) and values in 0..1000000 that multiply the start size; ease is linear (default), ease_in, ease_out, smooth or step and shapes the stretch to the next key. Replaces size_over_lifetime for drawing and collision. null or omitted is off."),
        "texture": optional("ID or null", particle.texture, "Optional Base Color texture asset ID"),
        "blend": optional("enum", particle.blend, "alpha or additive"),
        "collision": optional("object or null", particle.collision, "{bounce:0..1 default 0.5, lifetime_loss:0..1 default 0, radius_scale:0..1 default 1}: particles hit solid colliders, in Play and the Scene preview, keep that share of their speed reflected, and lose that share of their lifetime per hit. radius_scale is the share of the drawn size that collides: 1 rests a particle's edge on the surface, 0 its centre. A Script on the object may define on_particle_hit to hear each hit. null or omitted is off."),
        "sheet_columns": optional("integer", particle.sheet_columns, "1..256 frames across the texture; columns times rows is at most 256. 1 by 1 draws the whole texture"),
        "sheet_rows": optional("integer", particle.sheet_rows, "1..256 frames down the texture, numbered left to right, then top to bottom"),
        "sheet_mode": optional("enum", particle.sheet_mode, "lifetime plays the frames once over each particle's life, loop repeats them at sheet_frame_rate, random holds one frame chosen at emission"),
        "sheet_frame_rate": optional("number", particle.sheet_frame_rate, "0.01..1000 frames per second, for loop"),
        "start_rotation": optional("number[2]", particle.start_rotation, "Ordered [min,max] in -36000..36000 degrees, counter-clockwise as the camera sees it"),
        "spin": optional("number[2]", particle.spin, "Ordered [min,max] in -36000..36000 degrees per second, positive counter-clockwise"),
        "random_spin_direction": optional("boolean", particle.random_spin_direction, "Half of the particles, chosen at random, spin the other way"),
        "trail": optional("object or null", particle.trail, "{time:0.01..10 seconds default 0.25, width:0.01..10 default 0.5, fade:boolean default true}: each particle draws a camera-facing ribbon through where it was over the last time seconds, width times its size wide, in its colour and the system's blend, fading to the tail when fade is on. Up to 4096 particles of a system carry one at once. null or omitted is off."),
        "noise": optional("object or null", particle.noise, "{strength:0..1000 units per second default 1, frequency:0.001..100 swirls per unit default 0.5, scroll_speed:0..100 swirls per second default 0}: particles drift through a smooth swirling field in the simulation space, at about strength units per second, on top of their velocity, which is unchanged. Higher frequency is finer motion; scroll_speed moves the field itself. Strength 0 is the same as none. Runs in Play and the Scene preview. null or omitted is off."),
        "sub_emitters": optional("object array", particle.sub_emitters, "Up to 4 [{trigger:death|collision default death, target: object ID, count:1..1000000 default 1}]. Where a particle dies (lifetime ends or a hit ends it) or hits a solid collider, the target object's first enabled Particle System emits count particles from its own shape and settings, placed there; nothing is inherited. The target must exist and following targets must not lead back to this system. Up to 4096 deaths and hits fire per tick in a scene."),
        "mesh": optional("object or null", particle.mesh, "{geometry: as mesh_renderer, default cube, material: ID or null, cast_shadows: boolean default true, tumble: boolean default true}: Render As Mesh. Each particle draws as a lit mesh at the mesh's own size times the particle's, tinted by its colour, and its alpha multiplies the opacity of a Blend or Mask material. tumble starts each turned at random and turns it about an axis of its own by start_rotation and spin; off turns it about its up axis. texture, sheet_* and blend then apply to trails and billboards only. At most 20000 mesh particles live at once in a scene. null or omitted draws billboards."),
        "simulate_on_gpu": optional("boolean", particle.simulate_on_gpu, "Simulate on GPU: the graphics card moves the particles, for hundreds of thousands at little cost to the game. Leaves out collision (and on_particle_hit), trail, sub_emitters and mesh, and another system's sub_emitters cannot fire this one; the Console names what a playing scene leaves out. Particles take other random values from the same ranges, and each counts towards max_particles until the longest start_lifetime has passed. is_playing, play, stop and emit work as before.")
    });
    catalog["camera"]["view"]["third_person_follow"] = chase_camera_view_schema();
    catalog["camera"]["view"]["vertical_fov_degrees"] = optional(
        "number",
        60,
        "10..120 degrees. Field of view of a transform_perspective view.",
    );
    catalog["camera"]["view"]["vertical_size"] = optional(
        "number",
        5,
        "0.01..10000 scene units. Height of a transform_orthographic view.",
    );
    catalog["camera"]["view"]["clip"] = json!({
        "near": optional("number", crate::draw_frame::DEFAULT_CLIP.0, "0.01..1000 scene units when set in Play. Near clip plane of a Transform view; a perspective view without clip uses 0.1."),
        "far": optional("number", crate::draw_frame::DEFAULT_CLIP.1, "0.1..1000000 scene units when set in Play, beyond near. A perspective view without clip draws to 1000; with clip but no far, without limit.")
    });
    catalog["light"]["kind"]["range"] = optional(
        "number",
        5,
        "0.1..10000 scene units. Reach of a point, spot or area light.",
    );
    catalog["light"]["kind"]["outer_degrees"] = optional(
        "number",
        45,
        "1..90 degrees when set in Play. A spot light's outer half-angle; inner_degrees stays below it.",
    );
    catalog["light"]["kind"]["shape"] = json!({
        "width": optional("number", 1, "0.01..1000 metres along local X. A rectangle area light's side. Intensity is the light straight ahead at a distance, as a point light's, whatever the size."),
        "height": optional("number", 1, "0.01..1000 metres along local Y. A rectangle area light's side."),
        "radius": optional("number", 0.5, "0.01..500 metres. A disc area light's radius."),
    });
    catalog["light"]["kind"]["two_sided"] = optional(
        "boolean",
        false,
        "An area light also lights along local +Z.",
    );
    catalog["light"]["cookie"] = optional(
        "object or null",
        Value::Null,
        "Spot and directional lights only: {texture: Base Color texture asset ID, size?: 0.01..10000 metres default 10}. The picture colours and masks the light: white passes it, black or transparent blocks it; its top is the object's local +Y. A spot fits it to its outer angle; a directional light repeats it every size metres from the object's position. Up to 16 different pictures draw at once, at 512 x 512; a light beyond that, or whose texture is missing, shines without one. Surface HDR only. Omit when replacing to keep it; null takes it off.",
    );
    catalog["light"]["light_shafts"] = optional(
        "boolean",
        false,
        "Light Shafts: a point or spot light shows in the scene's fog, where its fog.light_shafts are enabled (scene_display). Its Shadows cut the glow; without them it glows through walls. A view shows its 16 strongest. Directional and area lights ignore it: the sun follows the fog's switch alone. Surface HDR only.",
    );
    catalog["light"]["affects_layers"] = optional(
        "integer",
        crate::AFFECTS_ALL_LAYERS,
        "Affects Layers: bit n (0..31) lights objects on collision layer n; an object on a layer left out gets no light and casts no shadow from this light. 4294967295 lights every layer and 0 none. Layers come from project_physics. Ambient light, sky, fog and other lights are unchanged; baked lighting, Light Probes and Reflection Probes ignore it. Omit when replacing to keep it.",
    );
    catalog["camera"]["view"]["look_at"] = optional(
        "object or null",
        Value::Null,
        "Transform views only. {target: object ID, offset?: vec3 in the target's own axes within ±10000 default [0,0,0], damping?: 0..10 seconds default 0}. The camera keeps its position and turns toward target + offset every tick, upright; damping turns 95% of the way in that many seconds. A destroyed target leaves the last direction. On transform_perspective, fit?: {min, max: 10..120 degrees, min at or below max, margin?: 0..10000 world units default 0, damping?: 0..10 seconds default 0} changes the field of view each tick, when target holds a target_group, to keep every member and its radius plus margin in view; a Lua set_fov or Timeline value wins. Omit or null for none.",
    );
    catalog["camera"]["view"]["follow"] = optional(
        "object or null",
        Value::Null,
        "transform_orthographic only; not with look_at. 2D follow: {target: object ID, offset?: [right, up] within ±10000, dead_zone?: [width, height] 0..10000, damping?: [right, up] 0..10 seconds, look_ahead?: 0..10 seconds, bounds?: {min:[x,y], max:[x,y]} within ±10000, min below max}, all defaulting to 0 or none. Each fixed tick in Play the camera slides along its own right and up axes, keeping its depth and turn, so that target + offset + look_ahead times the target's velocity stays inside the dead zone around the view's centre; damping covers 95% of the remaining move in that many seconds. bounds keep the whole view inside using vertical_size and aspect_ratio; without aspect_ratio (Viewport Adaptive) they keep only the centre inside. Stopped, the view is centred on the target at once. A destroyed target leaves the view where it was. fit?: {min, max: 0.01..10000, min at or below max, margin?: 0..10000 default 0, damping?: 0..10 seconds default 0} changes vertical_size each tick, when target holds a target_group, to keep every member and its radius plus margin in view, at most what bounds hold; a Lua set_orthographic_size or Timeline value wins. Omit or null for none.",
    );
    catalog["camera"]["view"]["confine"] = optional(
        "object or null",
        Value::Null,
        "Any view. {object: object ID in the scene, size: [width, height, depth] 0..100000}. In Play the camera's position is held inside that box, centred on the object and turned and scaled with it, after follow, path, look_at, the Third Person Follow arm and shake; a camera that looks at a target, orbit anchor or pivot keeps looking at it. Stopped views are not held. Omit or null for none.",
    );
    catalog["camera"]["view"]["path"] = json!({
        "object": required("ID", "Transform views only; not with follow. The object holding the path component. Omit path, or set it null, for none."),
        "position": optional("number", 0, "-1000000..1000000 world units along the path from its first point, where the camera sits without a target; a closed path wraps it, an open one holds it to its ends. Lua Camera:set_path_position(d) and Timeline property tracks (view.path.position) set it in Play."),
        "target": optional("ID or null", Value::Null, "An object to keep level with: each fixed tick the camera moves along the path to the place nearest the target, searching within a quarter of the path's length of where it last was so a path that passes near itself does not jump. It never leaves the path."),
        "offset": optional("number", 0, "-10000..10000 world units along the path ahead of the nearest place, with a target."),
        "damping": optional("number", 0, "0..10 seconds to cover 95% of the way to a moving target's place, the short way round a closed path; 0 keeps up at once.")
    });
    catalog["camera"]["view"]["snap_to_pixels"] = optional(
        "boolean",
        false,
        "transform_orthographic only. Draws from the nearest whole pixel of the project's pixel_size (else the view's pixels) so pixel art moves in whole steps. The camera's position, follow and screen conversions are unchanged.",
    );
    catalog["camera"]["post_processing"] = optional(
        "string or object",
        "scene",
        "scene: the scene's post_process, host.post.set values and volumes. off: default values with the scene's anti_aliasing. {own: values shaped like a post_process_volume's overrides}: set at full weight after volumes; values not named still follow volumes. Same names, ranges and refusals as the volume's overrides; own.screen_color is this camera's Screen Color Shader in place of the scene's and volumes', and off draws none. A texture output does not draw color_lookup, film_grain, chromatic_aberration, motion_blur or screen_color. Omit when replacing to keep it.",
    );
    catalog["camera"]["hidden_layers"] = optional(
        "integer",
        0,
        "Culling Layers: bit n (0..31) leaves objects on collision layer n, and their shadows and particles, out of this camera's view, its render texture and its Camera Preview. 0 draws every layer. Layers come from project_physics; a deleted layer's bit hides nothing. Lights, UI, debug shapes and the Scene view are not culled. Omit when replacing to keep it.",
    );
    catalog["timeline"]["property_tracks"] = property_tracks_entry();
    catalog["timeline"]["sequence"] = optional(
        "string",
        "",
        "Asset ID of a Timeline file (.timeline.json) to play in place of this Timeline's own lists, which must then be empty; its duration comes from the file. Omit or empty for none.",
    );
    catalog["timeline"]["bindings"] = optional(
        "object",
        json!({}),
        "For a Timeline file: {slot name: object ID in this scene}. A slot's tracks move its object; its sound, camera and Animator entries use the first such component there; its property tracks the first component of their kind. An unbound slot is skipped with one Console warning. A slot with activations cannot bind this Timeline's object or a parent of it. Omit when empty.",
    );
    catalog["particle_system"]["shape"]["types"] = json!(PARTICLE_SHAPES);
    catalog["collider"]["shape"]["types"] = json!(COLLIDER_SHAPES);
    catalog["audio_reverb_zone"] = audio_reverb_zone_entry();
    catalog["post_process_volume"] = post_process_volume_entry();
    catalog["camera_area"] = camera_area_entry();
    catalog["force_volume"] = force_volume_entry();
    catalog["wind_zone"] = wind_zone_entry();
    catalog["lens_flare"] = lens_flare_entry();
    catalog["light_2d"] = light_2d_entry();
    catalog["breakable"] = breakable_entry();
    catalog["path"] = path_entry();
    catalog["path_mesh"] = path_mesh_entry();
    catalog["target_group"] = target_group_entry();
    catalog["world_part"] = world_part_entry();
    catalog["nav_obstacle"] = nav_obstacle_entry();
    catalog["animation_player"] = animation_player_entry();
    for (name, fields) in catalog.as_object_mut().unwrap() {
        fields["id"] = required(
            "ID",
            "Unique across scene components; 1..128 ASCII letters, digits, '-', '_' or '.'",
        );
        fields["enabled"] = required("boolean", "true or false");
        fields["type"] = required("enum", name);
    }
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{
        AnimatorStart, CameraView, Component, ComponentInstance, Geometry, JointKind, MeshLodLevel,
        RigidBodyType, ScriptMovement, ScriptSourceKind,
    };
    use crate::{
        AnimationBinding, AnimatorBlendChild, AnimatorBlendTree, AnimatorEvent, AnimatorLayer,
        AnimatorParam, AnimatorState, AnimatorStateMachine, BehaviorBinding, BindingTarget,
        ColliderRole, ColliderShape, LightKind, LocalShadow,
    };
    use std::collections::BTreeSet;

    #[test]
    fn chase_camera_catalog_describes_the_complete_serialized_view() {
        let catalog = catalog();
        let schema = &catalog["camera"]["view"]["third_person_follow"];
        let example = &schema["examples"][0];
        let view = serde_json::from_value::<CameraView>(example.clone()).unwrap();
        assert_eq!(serde_json::to_value(view).unwrap(), *example);
        assert_eq!(example["type"], "third_person_follow");
        assert_eq!(example["target"], "cart");
        assert_eq!(
            schema["required"].as_array().unwrap().len(),
            example.as_object().unwrap().len()
        );
        // Every Player Look field is described and optional.
        let mut view = crate::component_scene::ThirdPersonFollowView::new("cart".into());
        view.look_yaw_action = Some("look_x".into());
        view.look_pitch_action = Some("look_y".into());
        view.look_speed_degrees = 200.0;
        view.pitch_min_degrees = -20.0;
        view.pitch_max_degrees = 70.0;
        view.recentre_delay = 0.0;
        view.recentre_speed_degrees = 45.0;
        let written = serde_json::to_value(view).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(written.as_object().unwrap().len(), properties.len());
        assert!(written
            .as_object()
            .unwrap()
            .keys()
            .all(|key| properties.contains_key(key)));
    }

    // Construct every field explicitly. A new variant requires a match arm; a new
    // field requires a fixture value even when serde would omit its default.
    fn instance(kind: Component) -> ComponentInstance {
        let id = match &kind {
            Component::ParticleSystem(_) => "particle_system",
            Component::Foliage(_) => "foliage",
            Component::SpriteRenderer(_) => "sprite_renderer",
            Component::Tilemap(_) => "tilemap",
            Component::Water(_) => "water",
            Component::Decal(_) => "decal",
            Component::LensFlare(_) => "lens_flare",
            Component::Light2d(_) => "light_2d",
            Component::LineRenderer(_) => "line_renderer",
            Component::TrailRenderer(_) => "trail_renderer",
            Component::ReflectionProbe(_) => "reflection_probe",
            Component::LightProbe(_) => "light_probe",
            Component::LightProbeVolume(_) => "light_probe_volume",
            Component::AudioListener => "audio_listener",
            Component::KeepAcrossScenes => "keep_across_scenes",
            Component::AudioSource(_) => "audio_source",
            Component::Animator { .. } => "animator",
            Component::Camera { .. } => "camera",
            Component::CharacterController { .. } => "character_controller",
            Component::Collider { .. } => "collider",
            Component::Joint { .. } => "joint",
            Component::Light { .. } => "light",
            Component::MeshRenderer { .. } => "mesh_renderer",
            Component::RigidBody { .. } => "rigid_body",
            Component::Script { .. } => "script",
            Component::Skin { .. } => "skin",
            Component::UiCanvas(_) => "ui_canvas",
            Component::UiRect(_) => "ui_rect",
            Component::UiText(_) => "ui_text",
            Component::UiImage(_) => "ui_image",
            Component::UiButton(_) => "ui_button",
            Component::UiSlider(_) => "ui_slider",
            Component::UiInputField(_) => "ui_input_field",
            Component::UiToggle(_) => "ui_toggle",
            Component::UiDropdown(_) => "ui_dropdown",
            Component::UiOnScreenControl(_) => "ui_on_screen_control",
            Component::AiController(_) => "ai_controller",
            Component::BehaviorTree(_) => "behavior_tree",
            Component::NavAgent(_) => "nav_agent",
            Component::NavLink(_) => "nav_link",
            Component::NavArea(_) => "nav_area",
            Component::NavObstacle(_) => "nav_obstacle",
            Component::NetSync(_) => "net_sync",
            Component::Timeline(_) => "timeline",
            Component::TwoBoneIk(_) => "two_bone_ik",
            Component::LookAt(_) => "look_at",
            Component::Vehicle(_) => "vehicle",
            Component::UiLayout(_) => "ui_layout",
            Component::AudioReverbZone(_) => "audio_reverb_zone",
            Component::PostProcessVolume(_) => "post_process_volume",
            Component::CameraArea(_) => "camera_area",
            Component::ForceVolume(_) => "force_volume",
            Component::WindZone(_) => "wind_zone",
            Component::Breakable(_) => "breakable",
            Component::AnimationPlayer(_) => "animation_player",
            Component::Path(_) => "path",
            Component::PathMesh(_) => "path_mesh",
            Component::TargetGroup(_) => "target_group",
            Component::WorldPart(_) => "world_part",
        };
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        }
    }

    #[test]
    fn component_catalog_matches_serialized_fields_and_defaults() {
        let foliage = Component::Foliage(crate::foliage::Foliage {
            geometry: Geometry::Imported {
                asset: "shrub".into(),
            },
            material: Some("leaves".into()),
            placements: crate::foliage::Placements::new(vec![crate::foliage::Placement::new(
                [1.0, 2.0, 3.0],
                0.5,
                0.8,
            )
            .unwrap()])
            .unwrap(),
            draw_distance: Some(60.0),
            wind_response: 0.4,
        });
        let ai = Component::AiController(crate::ai_controller::AiController {
            entry: "patrol".into(),
            states: vec![crate::ai_controller::AiState {
                id: "patrol".into(),
                name: "Patrol".into(),
                action: crate::ai_controller::AiAction::MoveTo { tag: "post".into() },
                transitions: Vec::new(),
            }],
        });
        let tree = Component::BehaviorTree(crate::behavior_tree::BehaviorTree {
            blackboard: vec![crate::behavior_tree::BlackboardEntry {
                name: "target".into(),
                kind: crate::behavior_tree::BlackboardType::Object,
                value: None,
            }],
            root: crate::behavior_tree::BtNode::MoveTo {
                key: "target".into(),
            },
        });
        let kinds = [
            ai,
            tree,
            Component::AudioListener,
            Component::KeepAcrossScenes,
            Component::AudioSource(crate::component_audio::AudioSource {
                clip: Some("sound".into()),
                bus: crate::audio_mixer::MUSIC_BUS.into(),
                volume: 0.5,
                pitch: 2.0,
                looping: true,
                play_on_start: false,
                spatial_blend: 1.0,
                min_distance: 2.0,
                max_distance: 25.0,
                rolloff: crate::component_audio::Rolloff::Linear,
                clips: vec!["step".into()],
                pitch_variation: 0.1,
                volume_variation: 0.2,
                doppler: 1.5,
                occlusion: 0.6,
                occlusion_layers: 1 << 2,
                sets_beat: true,
            }),
            Component::ParticleSystem(crate::particles::ParticleSystem {
                sub_emitters: vec![crate::particles::SubEmitter {
                    trigger: crate::particles::SubEmitterTrigger::Collision,
                    target: "burst".into(),
                    count: 12,
                }],
                ..crate::particles::tests::non_default_system()
            }),
            foliage,
            Component::SpriteRenderer(crate::sprite::SpriteRenderer {
                texture: Some("image".into()),
                columns: 4,
                rows: 2,
                frame: 3,
                sorting_order: -1,
                sorting_layer: 2,
                animation: Some(Default::default()),
                sheet_size: [64, 32],
                frames: vec![
                    crate::sprite::SheetFrame {
                        rect: [0, 0, 16, 32],
                        pivot: [0.5, 0.0],
                    };
                    4
                ],
                pixels_per_unit: 16.0,
                clips: vec![crate::sprite_clip::SpriteClip {
                    name: "run".into(),
                    frames: vec![0, 1, 2],
                    fps: 10.0,
                    mode: crate::sprite_clip::ClipMode::PingPong,
                }],
                default_clip: Some("run".into()),
                lit: true,
                rig: Some("rig".into()),
                ..Default::default()
            }),
            Component::ReflectionProbe(crate::ReflectionProbe::default()),
            Component::LightProbe(crate::LightProbe {
                radius: 4.0,
                blend_distance: 0.5,
                intensity: 1.5,
                sh: Some([[0.25, 0.5, 0.75]; 9]),
            }),
            Component::LightProbeVolume(crate::LightProbeVolume {
                size: [6.0, 2.0, 4.0],
                probes: [8, 4, 8],
                intensity: 1.5,
                blend_distance: 0.5,
                baked: Some(crate::BakedProbeVolume {
                    texture: "kiln-volume".into(),
                    inputs: "ab".repeat(32),
                }),
            }),
            Component::Tilemap(crate::tilemap::Tilemap {
                texture: Some("tiles".into()),
                layers: vec![crate::tilemap::TileLayer {
                    cells: crate::tilemap::TileCells::new(vec![1; 128]),
                    collision: true,
                    ..crate::tilemap::TileLayer::new(crate::tilemap::TileLayer::FIRST_NAME)
                }],
                one_way_tiles: vec![1],
                columns: 4,
                rows: 4,
                rule_tiles: vec![crate::tilemap::RuleTile {
                    name: "ground".into(),
                    tile: 1,
                }],
                animated_tiles: vec![crate::tilemap::AnimatedTile {
                    tile: 2,
                    frames: vec![2, 3],
                    fps: 6.0,
                }],
                sorting_order: 2,
                lit: true,
                sorting_layer: 3,
                ..Default::default()
            }),
            Component::Water(crate::water::Water {
                size: [8.0, 30.0],
                color: [0.1, 0.4, 0.5],
                deep_color: [0.0, 0.1, 0.2],
                clarity: 3.0,
                shore_fade: 0.5,
                opacity: 0.6,
                smoothness: 0.7,
                wave_height: 0.3,
                wave_length: 6.0,
                wave_speed: 2.0,
                direction: 45.0,
                buoyancy: 1.0,
                drag: 2.0,
                foam: 0.2,
                foam_color: [0.9, 0.95, 1.0],
                whitecaps: 0.3,
                depth: 4.0,
                underwater: true,
                underwater_color: [0.0, 0.2, 0.3],
                underwater_visibility: 8.0,
                underwater_distortion: 0.5,
            }),
            Component::Decal(crate::decal::Decal {
                texture: Some("arrow".into()),
                color: [0.5, 0.6, 0.7, 0.8],
                size: [2.0, 0.5, 3.0],
                fade: 0.1,
                sorting_order: 2,
                sorting_layer: 1,
                normal_texture: Some("dents".into()),
                normal_strength: 1.5,
                roughness: 0.2,
                metallic: 0.5,
            }),
            Component::LensFlare(crate::lens_flare::LensFlare {
                intensity: 2.0,
                color: [0.5, 0.6, 0.7],
                size: 1.5,
                source_radius: 0.25,
                elements: vec![crate::lens_flare::FlareElement {
                    shape: crate::lens_flare::FlareShape::Texture,
                    texture: Some("star".into()),
                    position: 1.5,
                    size: 0.3,
                    color: [0.1, 0.2, 0.3],
                    brightness: 0.4,
                    softness: 0.2,
                    angle: 45.0,
                }],
            }),
            Component::Light2d(crate::light_2d::Light2d {
                kind: crate::light_2d::Light2dKind::Point,
                color: [0.5, 0.6, 0.7],
                intensity: 2.0,
                inner_radius: 0.5,
                outer_radius: 3.0,
                angle: 90.0,
                sorting_layers: vec![1],
                min_order: -2,
                max_order: 5,
            }),
            Component::LineRenderer(crate::ribbon::LineRenderer {
                points: vec![[0.0; 3], [1.0, 2.0, 3.0], [4.0, 0.0, 0.0]],
                use_world_space: true,
                looped: true,
                start_width: 0.25,
                end_width: 1.5,
                start_color: [1.0, 0.0, 0.0, 1.0],
                end_color: [0.0, 0.0, 1.0, 0.5],
                width_curve: Some(crate::CurvePreset::EaseOut.curve()),
                gradient: Some(crate::Gradient::between([0.5; 4], [0.25; 4])),
                end_cap: crate::ribbon::EndCap::Round,
                texture: Some("arrow".into()),
                texture_mode: crate::ribbon::TextureMode::Tile,
                tile_length: 2.0,
                scroll: 0.5,
                blend: crate::particles::ParticleBlend::Additive,
            }),
            Component::TrailRenderer(crate::ribbon::TrailRenderer {
                time: 2.0,
                start_width: 1.0,
                end_width: 0.1,
                start_color: [1.0, 0.5, 0.0, 1.0],
                end_color: [1.0, 0.0, 0.0, 0.25],
                width_curve: Some(crate::CurvePreset::EaseOut.curve()),
                gradient: Some(crate::Gradient::between([0.5; 4], [0.25; 4])),
                end_cap: crate::ribbon::EndCap::Round,
                texture: Some("arrow".into()),
                texture_mode: crate::ribbon::TextureMode::Tile,
                tile_length: 2.0,
                scroll: 0.5,
                blend: crate::particles::ParticleBlend::Additive,
                emitting: false,
            }),
            Component::UiButton(Default::default()),
            Component::UiSlider(Default::default()),
            Component::UiInputField(crate::game_ui::UiInputField {
                font: "Assets/Fonts/Title.ttf".into(),
                ..Default::default()
            }),
            Component::UiToggle(Default::default()),
            Component::UiDropdown(Default::default()),
            Component::UiOnScreenControl(crate::game_ui::UiOnScreenControl {
                action: "move".into(),
                touch_only: true,
                ..Default::default()
            }),
            Component::NavAgent(Default::default()),
            Component::NavLink(Default::default()),
            Component::NavArea(Default::default()),
            Component::NavObstacle(crate::navigation::NavObstacle {
                shape: crate::navigation::ObstacleShape::Cylinder,
                center: [0.0, 1.0, 0.0],
                size: [2.0, 1.0, 0.5],
                radius: 0.75,
                height: 1.5,
                move_threshold: 0.2,
            }),
            // These are written only when set.
            Component::NetSync(crate::net_sync::NetSync {
                sync_animator: true,
                host_decides: true,
                send_to: crate::net_sync::SendTo::Near,
                near_distance: 30.0,
                ..Default::default()
            }),
            Component::Timeline(crate::timeline::Timeline {
                property_tracks: vec![crate::timeline_property::TimelinePropertyTrack {
                    target: "lamp".into(),
                    component: "lamp-light".into(),
                    field: "intensity".into(),
                    keys: vec![crate::timeline_property::TimelinePropertyKey {
                        time: 0.0,
                        value: crate::timeline_property::TimelineValue::Number(1.0),
                        ease: Default::default(),
                        curve: None,
                    }],
                }],
                clips: vec![crate::timeline::TimelineClip {
                    time: 0.0,
                    length: 1.0,
                    animator: "walker-animator".into(),
                    clip: "walk".into(),
                    offset: 0.0,
                    speed: 1.0,
                }],
                fades: vec![crate::timeline_cues::TimelineFade::black(
                    0.0,
                    1.0,
                    crate::timeline_cues::FadeDirection::In,
                )],
                effects: vec![crate::timeline_cues::TimelineEffect {
                    system: "sparks".into(),
                    start: 0.0,
                    end: None,
                }],
                timelines: vec![crate::timeline_cues::TimelineNested {
                    timeline: "inner-timeline".into(),
                    start: 0.0,
                    end: None,
                }],
                // Written only when set.
                sequence: "timeline-lift".into(),
                bindings: [("Lift".to_owned(), "lift".to_owned())].into(),
                ..Default::default()
            }),
            Component::TwoBoneIk(crate::two_bone_ik::TwoBoneIk {
                target: Some("lever".into()),
                pole: Some("elbow".into()),
                weight: 0.5,
                match_rotation: true,
                stick_to_ground: Some(crate::two_bone_ik::StickToGround {
                    reach_up: 0.3,
                    reach_down: 0.4,
                    lifted_above: 0.2,
                    hips: Some("hips".into()),
                }),
            }),
            Component::LookAt(crate::look_at::LookAt {
                target: Some("ball".into()),
                forward_axis: crate::look_at::BoneAxis::NegZ,
                weight: 0.5,
                left_right_limit: 60.0,
                up_down_limit: 30.0,
                speed: 90.0,
                parent_share: 0.25,
            }),
            Component::Vehicle(crate::vehicle::Vehicle {
                max_engine_force: 1.0,
                max_brake_force: 2.0,
                max_steer_degrees: 3.0,
                wheels: vec![crate::vehicle::Wheel {
                    object: Some("tyre".into()),
                    position: [1.0, 2.0, 3.0],
                    radius: 0.5,
                    rest_length: 0.2,
                    stiffness: 10.0,
                    damping: 1.0,
                    grip: 2.0,
                    steers: true,
                    drives: true,
                }],
                engine: Some(crate::vehicle::Engine {
                    idle_rpm: 800.0,
                    max_rpm: 7000.0,
                    torque_curve: crate::Curve {
                        keys: vec![crate::CurveKey::new(900.0, 150.0, crate::CurveEase::Smooth)],
                    },
                    gears: vec![3.0, 1.0],
                    reverse_ratio: 2.5,
                    final_drive: 4.0,
                    shift_up_rpm: 6000.0,
                    shift_down_rpm: 2000.0,
                    shift_time: 0.5,
                }),
            }),
            Component::UiLayout(Default::default()),
            Component::AudioReverbZone(crate::audio_zone::AudioReverbZone {
                shape: crate::audio_zone::ZoneShape::Sphere,
                size: [1.0, 2.0, 3.0],
                radius: 4.0,
                bus: "music".into(),
                reverb: 0.25,
                blend_distance: 3.0,
                priority: 7,
            }),
            Component::CameraArea(crate::camera_area::CameraArea {
                size: [1.0, 2.0, 3.0],
                camera: Some("room-camera".into()),
                target: Some("player".into()),
                tag: Some("hero".into()),
                priority: 7,
                blend_in: 1.5,
                blend_out: 2.5,
            }),
            Component::Breakable(crate::breakable::Breakable {
                strength: 12.0,
                pieces: Some("asset-pieces".into()),
                carry_speed: false,
                pieces_last: 5.0,
            }),
            Component::ForceVolume(crate::force_volume::ForceVolume {
                size: [1.0, 2.0, 3.0],
                force: [4.0, 5.0, 6.0],
                force_is_acceleration: false,
                falloff: 0.5,
                drag: 2.0,
            }),
            Component::WindZone(crate::wind_zone::WindZone {
                shape: crate::wind_zone::WindShape::Sphere,
                size: [1.0, 2.0, 3.0],
                radius: 5.0,
                outward: true,
                strength: 2.0,
                gusts: 0.5,
                speed: 2.0,
                falloff: 0.25,
            }),
            Component::Path(crate::path::Path {
                smooth: false,
                closed: true,
            }),
            Component::PathMesh(crate::path_mesh::PathMesh {
                width: 6.0,
                thickness: 0.5,
                uv_length: 8.0,
                follow_ground: true,
                height_offset: 0.1,
            }),
            Component::TargetGroup(crate::target_group::TargetGroup {
                members: vec![crate::target_group::GroupMember {
                    object: "runner".into(),
                    weight: 2.0,
                    radius: 0.5,
                }],
            }),
            Component::WorldPart(crate::world_part::WorldPart {
                scene: Some("north.scene.json".into()),
                center: [0.0, 5.0, 0.0],
                size: [60.0, 20.0, 60.0],
                load_distance: 40.0,
                unload_distance: 60.0,
                from: Some("runner".into()),
            }),
            Component::PostProcessVolume(crate::post_volume::PostProcessVolume {
                global: true,
                size: [1.0, 2.0, 3.0],
                blend_distance: 3.0,
                weight: 0.5,
                priority: 7,
                overrides: serde_json::from_value(json!({"grading": {"saturation": 0.2}})).unwrap(),
            }),
            Component::AnimationPlayer(crate::animation_clip::AnimationPlayer {
                clip: "clip-spin".into(),
                play_on_start: false,
                looping: false,
                speed: 2.0,
            }),
            Component::UiCanvas(crate::game_ui::UiCanvas {
                world: Some(crate::game_ui::world::UiWorldCanvas {
                    face_camera: crate::game_ui::world::UiFaceCamera::Upright,
                    double_sided: true,
                    blocked_by: 1,
                    ..Default::default()
                }),
                safe_area: true,
                mirror_right_to_left: true,
                ..Default::default()
            }),
            Component::UiRect(crate::game_ui::UiRect {
                opacity: 0.5,
                clip_children: true,
                follow: Some(crate::game_ui::follow::UiFollow::new("cart")),
                ..Default::default()
            }),
            Component::UiText(crate::game_ui::UiText {
                font: "Assets/Fonts/Title.ttf".into(),
                rich_text: true,
                bold_font: "Assets/Fonts/Bold.ttf".into(),
                italic_font: "Assets/Fonts/Italic.ttf".into(),
                fit_width: true,
                fit_height: true,
                fit_padding: [8.0, 4.0],
                fit_parent: true,
                ..Default::default()
            }),
            Component::UiImage(crate::game_ui::UiImage {
                texture: Some("image".into()),
                draw_as: crate::game_ui::UiImageDrawAs::Sliced,
                border: [4.0, 4.0, 2.0, 2.0],
                fill_center: false,
                ..Default::default()
            }),
            Component::Animator {
                binding: AnimationBinding {
                    clip: "idle".into(),
                    looping: true,
                    targets: [("Root".into(), "joint".into())].into(),
                },
                start_playback: AnimatorStart::OnButtonPress {
                    action_id: "jump".into(),
                },
                playback_speed: 2.,
                state_machine: Some(AnimatorStateMachine {
                    groups: Vec::new(),
                    entry_state: "Idle".into(),
                    parameters: [("speed".into(), AnimatorParam::Float { default: 0.0 })].into(),
                    states: vec![AnimatorState {
                        name: "Idle".into(),
                        clip: String::new(),
                        blend: Some(AnimatorBlendTree {
                            parameter: "speed".into(),
                            parameter_y: None,
                            children: vec![
                                AnimatorBlendChild {
                                    clip: "idle".into(),
                                    threshold: 0.0,
                                    threshold_y: 0.0,
                                },
                                AnimatorBlendChild {
                                    clip: "run".into(),
                                    threshold: 1.0,
                                    threshold_y: 0.0,
                                },
                            ],
                        }),
                        events: vec![AnimatorEvent {
                            name: "footstep".into(),
                            time: 0.5,
                            clip: Some("run".into()),
                        }],
                        looping: true,
                        speed: 2.,
                        position: None,
                    }],
                    transitions: vec![],
                    layers: vec![AnimatorLayer {
                        name: "Wave".into(),
                        clip: "wave".into(),
                        mask_root: "Root".into(),
                        weight: 0.5,
                        weight_parameter: Some("speed".into()),
                        blending: Default::default(),
                        reference_time: None,
                    }],
                }),
                root_motion: Some(crate::RootMotion {
                    node: "Root".into(),
                    target: None,
                    include_height: false,
                }),
            },
            Component::Camera {
                priority: 5,
                output: Some(crate::camera_output::CameraOutput::Viewport {
                    rect: [0.0, 0.0, 0.5, 1.0],
                    primary: true,
                    order: -1,
                }),
                view: CameraView::transform_perspective(60.),
                post_processing: crate::camera_post::CameraPostProcessing::Off,
                hidden_layers: 1 << 3,
            },
            Component::CharacterController {
                radius: 0.5,
                height: 2.,
                offset: [1.; 3],
                slope_limit_degrees: 30.,
                step_height: 0.1,
                skin_width: 0.05,
                snap_to_ground: 0.4,
            },
            Component::Collider {
                role: ColliderRole::Sensor,
                offset: [1.; 3],
                shape: ColliderShape::Capsule {
                    radius: 1.,
                    height: 3.,
                },
                friction: 0.15,
                bounciness: 0.8,
                one_way: Some(crate::OneWay::Left),
                material: Some("physmat-sample".into()),
            },
            Component::Joint {
                kind: JointKind::Hinge,
                connected_body: Some("other".into()),
                anchor: [1.; 3],
                connected_anchor: [-1.; 3],
                axis: [1., 0., 0.],
                limits: Some([-1., 1.]),
                rest_length: 2.,
                stiffness: 3.,
                damping: 4.,
                collide_connected: true,
                motor: Some(crate::component_scene::JointMotor {
                    target_velocity: 2.0,
                    max_force: 50.0,
                }),
                break_force: Some(500.0),
                break_torque: Some(80.0),
            },
            Component::Light {
                color: [0.5; 3],
                intensity: 2.,
                kind: LightKind::Spot {
                    range: 8.,
                    inner_degrees: 20.,
                    outer_degrees: 40.,
                    shadow: LocalShadow::default(),
                },
                affects_layers: 1 << 2,
                cookie: Some(crate::LightCookie::new("blinds")),
                light_shafts: true,
            },
            Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "mesh".into(),
                },
                tint: [0.5; 4],
                material: Some("mat".into()),
                lod_levels: vec![MeshLodLevel {
                    screen_height: 0.5,
                    geometry: Geometry::Cube,
                }],
                cross_fade: true,
                shapes: [("Smile", 0.5)].into_iter().collect(),
                cast_shadows: crate::CastShadows::ShadowsOnly,
                is_static: true,
            },
            Component::RigidBody {
                body_type: RigidBodyType::Kinematic,
                mass: 2.,
                linear_damping: 0.1,
                angular_damping: 0.2,
                gravity_scale: -1.,
                lock_translation: [true; 3],
                lock_rotation: [true; 3],
                ccd: true,
                wind: 0.5,
            },
            Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("cube".into()),
                    source_id: "motion".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                source_kind: Some(ScriptSourceKind::Asset),
                movement: ScriptMovement::KinematicSphere,
            },
            Component::Skin {
                joints: vec!["joint".into()],
                inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
            },
        ];
        let catalog = catalog();
        let box_shape = ColliderShape::Box {
            half_extents: [1.; 3],
        };
        let sphere_shape = ColliderShape::Sphere { radius: 1. };
        let capsule = ColliderShape::Capsule {
            radius: 1.,
            height: 3.,
        };
        let mesh = ColliderShape::Mesh { convex: true };
        let polygon = ColliderShape::Polygon {
            points: crate::Outline::default(),
            depth: 1.0,
        };
        let shape_names = [box_shape, sphere_shape, capsule, mesh, polygon].map(|shape| {
            let name = match shape {
                ColliderShape::Box { .. } => "box",
                ColliderShape::Sphere { .. } => "sphere",
                ColliderShape::Capsule { .. } => "capsule",
                ColliderShape::Mesh { .. } => "mesh",
                ColliderShape::Polygon { .. } => "polygon",
            };
            assert_eq!(serde_json::to_value(shape).unwrap()["type"], name);
            name
        });
        assert_eq!(catalog["collider"]["shape"]["types"], json!(shape_names));

        let mut seen = BTreeSet::new();
        for component in kinds.map(instance) {
            let wire = serde_json::to_value(&component).unwrap();
            assert_eq!(wire["type"], component.id);
            if component.id == "animator" {
                let state = &wire["state_machine"]["states"][0];
                assert_eq!(
                    state["blend"]["children"][1],
                    json!({"clip":"run","threshold":1.0})
                );
                assert_eq!(
                    state["events"][0],
                    json!({"name":"footstep","time":0.5,"clip":"run"})
                );
                let description = catalog["animator"]["state_machine"]["range"]
                    .as_str()
                    .unwrap();
                assert!(description.contains("{parameter,children:[{clip,threshold}]}"));
                assert!(description.contains("[{name,time,clip?}]"));
                assert_eq!(
                    wire["state_machine"]["layers"][0],
                    json!({"name":"Wave","clip":"wave","mask_root":"Root",
                        "weight":0.5,"weight_parameter":"speed"})
                );
                assert_eq!(
                    catalog["animator"]["state_machine"]["layers"]["maxItems"],
                    crate::MAX_ANIMATOR_LAYERS
                );
            }
            let mut fields = catalog[&component.id].as_object().unwrap().clone();
            if component.id == "tilemap" {
                // One layer saves at the top; `layers` replaces cells and
                // collision when there are more (tilemap.rs tests both).
                fields.remove("layers");
            }
            let fields = &fields;
            let encoded = wire.as_object().unwrap();
            assert_eq!(
                fields.keys().collect::<Vec<_>>(),
                encoded.keys().collect::<Vec<_>>(),
                "{}",
                component.id
            );
            seen.insert(component.id);
            for (name, field) in fields {
                let mut absent = wire.clone();
                absent.as_object_mut().unwrap().remove(name);
                let omitted = serde_json::from_value::<ComponentInstance>(absent.clone());
                if let Some(default) = field.get("default") {
                    absent[name] = default.clone();
                    let explicit: ComponentInstance = serde_json::from_value(absent).unwrap();
                    assert_eq!(
                        omitted.unwrap(),
                        explicit,
                        "{}.{name} default",
                        wire["type"]
                    );
                } else {
                    assert_eq!(field["required"], true);
                    assert!(omitted.is_err(), "{}.{name} required", wire["type"]);
                }
            }
        }
        assert!(seen
            .iter()
            .map(String::as_str)
            .eq(COMPONENT_TYPES.iter().copied()));
        assert!(seen.iter().eq(catalog.as_object().unwrap().keys()));
    }
}
