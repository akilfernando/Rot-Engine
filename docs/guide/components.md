# Component reference

<!-- Generated from crates/rot-scene/src/component_catalog.rs and the Inspector's labels. Do not edit by hand. Regenerate with: ROT_BLESS=1 cargo test -p rot-editor component_reference -->

Every component you can add in the **Inspector**, in alphabetical order of its heading. **Open Help** in a component header's menu opens its entry here.

The first column is the label the Inspector shows; a field with several rows or choices lists them all. The second is the field's name in a `.scene.json` file and in the `topic:components` reference an AI app reads through `rot_tools`. Every component also has `id` and `type`, which the Inspector does not show, and `enabled`, the check box in its header. Range is the catalog's own note.

## AI Controller

Walks a Nav Agent between tagged places and switches what it does by rules, with no script. Inspector header: **AI Controller**. Catalog type: `ai_controller`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Entry State | `entry` | ID | ID of the initial state. | `"idle"` |
| Add State, Name, Action, Target Tag, Transitions, Add Transition, Next State, Condition, Seconds, Distance | `states` | array | 1..256 states {id,name,action,transitions}. Actions {type:wait} or {type:move_to,tag}. Up to 1024 ordered transitions {target,condition}. Conditions {type:arrived}, {type:unreachable}, {type:after,seconds}, {type:target_within,tag,distance} or {type:target_outside,tag,distance}. Time and distance must be finite and nonnegative. Requires a Nav Agent on the same object. | `[{"action":{"type":"wait"},"id":"idle","name":"Idle"}]` |

## Animation Player

Plays an Animation Clip file on this object, moving it from its own saved pose. Inspector header: **Animation Player**. Catalog type: `animation_player`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Clip | `clip` | string | Asset ID of an Animation Clip file (Assets/<name>.anim.json; project_animation_clip_create makes one). Empty plays nothing. The clip moves this object from its saved pose: position and rotation added, scale multiplied; a number no key changes is never written, so a script may set it. Property tracks bind the first component of their kind on this object. | `""` |
| Play On Start | `play_on_start` | boolean | Start playing when Play starts. | `true` |
| Loop | `looping` | boolean | Wrap to the start at the end instead of holding the last pose. | `true` |
| Speed | `speed` | number | Seconds of clip per second of game time. 0..100. Scripts use the AnimationPlayer handle. | `1.0` |

## Animator

Plays the clips of a placed model, with an optional state machine, layers and root motion. Inspector header: **Animator**. Catalog type: `animator`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Clip, Loop (when the clip is in Assets; the bone targets are not shown) | `binding` | object | {clip:clip asset ID, looping:boolean, targets:{source node path:descendant object ID}}; 1..1024 targets, driven by one animator | Required |
| Start Playback, Button | `start_playback` | object | {type:on_play} or {type:on_button_press, action_id:button action ID} | `{"type":"on_play"}` |
| Playback Speed | `playback_speed` | number | Positive and finite | `1` |
| State Machine, Entry State, Parameters, Layers, States, Transitions (when a state machine is added with Add State Machine) | `state_machine` | object or null | {entry_state:name, states:[{name,clip?,blend?,events?,looping?,speed?,position?}], parameters?:{name:{type:bool\|float\|int\|trigger,default?}}, transitions?:[{from?,to,duration?,has_exit_time?,exit_time?,conditions?}], layers?:[{name,clip,mask_root,weight,weight_parameter?,blending?,reference_time?}], groups?:[{name,entry,members:[name],position?}]}. Each state uses clip or blend. Blend is {parameter,children:[{clip,threshold}]} with a declared Float parameter and two or more children in strictly rising threshold order; with parameter_y (a second Float) each child also has threshold_y and positions need only differ. Events are [{name,time,clip?}], with normalized time in 0..1 and optional clip from the motion. Position is [x,y], where the editor graph draws the state. Up to 256 states, 256 parameters and 2048 transitions. Layers apply in list order | None |
| Apply Root Motion, Root Bone, Moves, Include Height | `root_motion` | object or null | {node:binding node key of the root bone, target?:object ID, include_height?:boolean default false}. The root bone's ground travel (X, Z and turn about Y) moves target instead of the bone: the Animator's object by default, or one of its parents. Through its Character Controller when target has one, so walls stop it. include_height moves target up and down too; otherwise height stays on the bone. Base clips and layers whose mask holds the root bone count, weighted as the pose. Lua animator.root_motion switches it in Play | None |

## Audio Listener

Hears the scene's spatial sound from this object instead of from the active Game camera. Inspector header: **Audio Listener**. Catalog type: `audio_listener`.

It has no settings.

## Audio Reverb Zone

Sets a bus's reverb while the listener is inside a box or sphere on this object. Inspector header: **Audio Reverb Zone**. Catalog type: `audio_reverb_zone`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Shape, Box, Sphere | `shape` | enum | box or sphere, centred on the object and turning and scaling with it. | `"box"` |
| Size (when Shape is Box) | `size` | number[3] | Box width, height and depth, each above 0 and at most 10000. | `[10.0,5.0,10.0]` |
| Radius (when Shape is Sphere) | `radius` | number | Sphere radius, above 0 and at most 10000. | `5.0` |
| Bus | `bus` | ID | Stable project audio bus ID whose reverb the zone sets. Not master; a bus the project does not have is refused. | `"sfx"` |
| Reverb | `reverb` | number | 0..1. The bus's reverb while the listener is inside. | `0.5` |
| Blend Distance | `blend_distance` | number | 0..1000 scene units outside the shape over which the amount blends back to the bus's own (Project Settings or set_bus_reverb). | `2.0` |
| Priority | `priority` | integer | -1000..1000. Where zones overlap the highest wins, then the nearest centre. Scripts read the bus's own amount with host.audio.bus_reverb. | `0` |

## Audio Source

Plays a sound asset from this object, in 2D or positioned in the scene. Inspector header: **Audio Source**. Catalog type: `audio_source`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Audio Clip | `clip` | ID or null | Ready sound asset ID. Use expected_asset_revision to assign. | None |
| Bus | `bus` | ID | Stable project audio bus ID. Missing buses route to Master. | `"sfx"` |
| Volume | `volume` | number | 0..1 | `1` |
| Pitch | `pitch` | number | 0.1..3 | `1` |
| Loop | `looping` | boolean | Repeat the clip. | `false` |
| Play On Start | `play_on_start` | boolean | Play when the source becomes active. | `true` |
| Spatial Blend | `spatial_blend` | number | 0 for 2D, 1 for fully spatial. | `0` |
| Min Distance | `min_distance` | number | 0.001..1000000 scene units, full gain within this distance. | `1` |
| Max Distance | `max_distance` | number | At least min_distance. Fully spatial sound is silent beyond this distance. | `50` |
| Rolloff, Logarithmic, Linear | `rolloff` | enum | logarithmic or linear | `"logarithmic"` |
| Clips | `clips` | array | More ready sound asset IDs, at most 256, no repeats; needs clip. Each play picks one of them or clip, never the same twice in a row. Use expected_asset_revision to assign. | `[]` |
| Pitch Variation | `pitch_variation` | number | 0..1. Each play multiplies pitch by a random factor from 1 - this to 1 + this, kept within 0.1..3. | `0` |
| Volume Variation | `volume_variation` | number | 0..1. Each play multiplies volume by a random factor from 1 - this to 1. | `0` |
| Doppler | `doppler` | number | 0..5. Pitch rises as the source and listener close and falls as they part; 1 is true to life. Scales the spatial share only. | `0` |
| Occlusion | `occlusion` | number | 0..1. A solid collider on occlusion_layers between the listener and this source lowers it by up to 12 dB and cuts its high tones, easing over 0.15 s. Spatial share only; sensors, the source's own object and the listener's do not block. | `0` |
| Sets Beat | `sets_beat` | boolean | The scene's beat clock starts and stops with this source, at the Tempo in its sound's import settings; pausing it holds the clock. Without a Tempo it does nothing. Scripts then use play{on="beat"}, host.audio.beat() and on_beat. | `false` |
| Blocking Layers | `occlusion_layers` | integer | Collision layers that block it, bit n for layer n (0..31), as in project_physics. Every layer when omitted. | `4294967295` |

## Behavior Tree

Runs a Nav Agent by a tree of Selector and Sequence nodes over a blackboard, with no script. Inspector header: **Behavior Tree**. Catalog type: `behavior_tree`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Blackboard, Add Key | `blackboard` | array | Up to 256 keys {name,type,value?}. Types number, boolean, text, vector ([x,y,z]) or object (an object ID). Unique ID-style names. | `[]` |
| Tree, Node, Add Node, Remove Node, Seconds, Angle, Eye Height, Target Height, Blocking Layers, Noise Tag, Memory, Radius, Points, Interval, Rule, Prefer, Required, Weight | `root` | node | Up to 256 nodes, depth 32, named by path like root.children[0]. {type:selector\|sequence,children:[..]} (not empty); conditions {type:target_within,tag,distance}, {type:can_see,tag,distance,angle?,eye_height?,target_height?,blocking_layers?,store?} (store is an object key; angle is degrees across about the object's +Z, 360 when omitted; heights are added to the positions the ray joins; blocking_layers is a mask, bit n for layer n, every layer when omitted), {type:heard_noise,tag?,memory?,store?} (a noise a script made with host.ai.noise(position, radius[, tag]) reached the agent within the last memory seconds, 5 when omitted; store is a vector key), {type:find_spot,store,radius?,count?,interval?,rules} (stores in a vector key the best of count points on reachable ground within radius of the agent, at most once every interval seconds, and fails when none passes; 1 to 8 rules of {type:agent_distance,prefer?,weight?}, {type:tag_distance,tag,prefer?,weight?}, {type:hidden_from\|visible_to,tag,weight?,required?} with prefer near\|far and required true when omitted), {type:blackboard_is_set,key}, {type:script_check,function}; tasks {type:move_to_tag,tag}, {type:move_to,key} (object or vector key), {type:wait,seconds}, {type:set_blackboard,key,value?} (no value clears), {type:script_task,function}. A script node calls a function in a Script's functions table on this object: a check returns true or false, a task "running", "success" or "failure". Requires a Nav Agent; not with an AI Controller. | Long; see `topic:components` |

## Breakable

Breaks its object into the pieces of a prefab when something hits it hard enough. Inspector header: **Breakable**. Catalog type: `breakable`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Strength | `strength` | number | 0..1000000000 newton seconds: the impulse of one contact in one tick it withstands, a mass times a change of speed. A 2 kg ball stopped at 10 units a second hits with 20. Resting weight counts as mass times 0.16, so 100 kg on top presses with 16. The object needs a collider on itself or a child that is not a rigid_body of its own; sensors do not break it. | `10.0` |
| Pieces | `pieces` | string or null | Asset ID of the prefab that takes the object's place, turn and size in the next tick; its children go with it. Give each piece its own rigid_body and collider and lay them out as the object is. Pieces under one root start 2 percent further apart than laid out. null leaves nothing. | None |
| Carry Speed | `carry_speed` | boolean | true: the pieces keep the object's speed and spin. false: they start still. The pieces near the hit also share an impulse of strength. | `true` |
| Pieces Last | `pieces_last` | number | 0..3600 seconds of game time until the pieces are destroyed; 0 keeps them. | `0.0` |

## Button

Makes a Game UI element a button that a player clicks or activates with the keyboard or a gamepad. Inspector header: **Button**. Catalog type: `ui_button`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Interactable | `interactable` | boolean | Requires a Rect Transform on the same object under a Canvas. Controls pointer and focus eligibility. | `true` |
| Normal Tint | `normal` | RGBA | Multiplies Image and Text colors on this object and descendants. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlighted Tint | `highlighted` | RGBA | Tint when hovered or focused. Channels 0..1. | Long; see `topic:components` |
| Pressed Tint | `pressed` | RGBA | Tint while pressed. Channels 0..1. | Long; see `topic:components` |
| Disabled Tint | `disabled` | RGBA | Tint when Interactable is off. Channels 0..1. | Long; see `topic:components` |

## Camera

Shows the scene from this object in Game, a part of it, or a render texture. Inspector header: **Camera**. Catalog type: `camera`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Priority | `priority` | integer | Signed 32-bit whole number. Highest enabled gameplay Camera priority supplies the primary Game view. Ties prefer gameplay_camera, then Hierarchy order. | `0` |
| Output, Primary, Order, Exclude Object | `output` | object or null | {type:viewport, rect:[x,y,width,height], primary:boolean, order:integer} with normalized bottom-left coordinates; or {type:texture, name:ID, size:[width,height], format:rgba8_srgb, excluded_objects?:[object IDs]} with 1..4096 pixel dimensions. Omit for the legacy full Game view. Only primary viewports and cameras without an output enter gameplay selection. | None |
| Camera Mode, Projection, Vertical FOV, Near Clip, Far Clip, Vertical Size, Target, Pivot Height, Arm Distance, Elevation, Probe Radius, Recovery Speed, Player Look, Look At, Look At Offset, Look At Damping, Follow Target, Follow Offset, Dead Zone, Follow Damping, Look Ahead, Level Bounds, Bounds Min, Bounds Max, Fit Group, Fit Min, Fit Max, Fit Margin, Fit Damping, Confine To, Confine Size, Path, Path Position, Path Target, Path Offset, Path Damping | `view` | object | Transform: {type:transform_perspective, vertical_fov_degrees:10..120} or {type:transform_orthographic, vertical_size:0.01..10000, clip:{near,far}}. Optional aspect_ratio:0.01..100. Perspective clip is optional; near > 0, far > near if given. Orbit: {anchor, yaw, pitch, distance, vertical_fov_degrees}; anchor is {type:fixed,position:vec3} or {type:follow,target_id,offset:vec3}, coordinates within ±10000, yaw within ±10000 radians, pitch within ±89° in radians, distance 0.1..1000, FOV 10..120°. Third Person Follow uses type:third_person_follow and the fields described below. A Transform view's optional look_at, described below, turns it toward an object; an orthographic one's optional follow slides it to keep an object in view. | Required |
| Post-Processing, Scene, Off, Own, Override | `post_processing` | string or object | scene: the scene's post_process, host.post.set values and volumes. off: default values with the scene's anti_aliasing. {own: values shaped like a post_process_volume's overrides}: set at full weight after volumes; values not named still follow volumes. Same names, ranges and refusals as the volume's overrides; own.screen_color is this camera's Screen Color Shader in place of the scene's and volumes', and off draws none. A texture output does not draw color_lookup, film_grain, chromatic_aberration, motion_blur or screen_color. Omit when replacing to keep it. | `"scene"` |
| Culling Layers | `hidden_layers` | integer | Culling Layers: bit n (0..31) leaves objects on collision layer n, and their shadows and particles, out of this camera's view, its render texture and its Camera Preview. 0 draws every layer. Layers come from project_physics; a deleted layer's bit hides nothing. Lights, UI, debug shapes and the Scene view are not culled. Omit when replacing to keep it. | `0` |

## Camera Area

Shows its camera in Play while a target object, or any object with a tag, is inside its box. Inspector header: **Camera Area**. Catalog type: `camera_area`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Size | `size` | number[3] | Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it. | `[10.0,5.0,10.0]` |
| Camera | `camera` | ID or null | Camera component shown while the target is inside: one with no output or a split region, not a render texture. Null does nothing. | None |
| Target | `target` | ID or null | Object whose position is tested each fixed tick; no collider is needed. Use target or tag, not both. | None |
| Target Tag (when Target is Object with Tag) | `tag` | string or null | Instead of a target: any enabled object with this tag. | None |
| Priority | `priority` | integer | -1000..1000. Where areas holding their target overlap the highest wins, then the first in the Hierarchy. The area sits above Camera priorities and host.set_active_camera, which still apply beneath it. | `0` |
| Blend In | `blend_in` | number | 0..30 seconds to blend to the area's camera on entering. | `0.5` |
| Blend Out | `blend_out` | number | 0..30 seconds to blend back to the camera beneath on leaving. | `0.5` |

## Canvas

Is the root of a Game UI drawn over the game view or on a flat surface in the world, scaled from a reference height. Inspector header: **Canvas**. Catalog type: `ui_canvas`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Sort Order | `sort_order` | integer | Root Canvas order, low to high. Ties use Hierarchy order. | `0` |
| Reference Height | `reference_height` | number | 1..16384 reference pixels. Viewport height divided by reference height scales descendant offsets and fonts. | `1080` |
| Safe Area (when Space is Screen) | `safe_area` | boolean | On screen, keeps the elements directly on the Canvas, and so their children, clear of a phone's notch and system bars. On a desktop the safe area is the whole window. Not used in Space World. | `false` |
| Mirror for Right-to-Left | `mirror_right_to_left` | boolean | While the shown language reads from right to left, left and right change places on this Canvas: anchors, Layout Groups, scrolling rows, text alignment, slider and fill directions. Pictures are not turned round. Scripts keep reading and writing the authored positions. | `false` |
| Space, Width, Height, Pixels per Metre, Face Camera, Double Sided, Reach, Blocked By | `world` | object or null | Space World: {size, pixels_per_metre, face_camera, double_sided, reach, blocked_by}. The Canvas is a surface at its object instead of the screen. size [width, height] in metres, 0.01..100 each; reference_height units span its height. pixels_per_metre 1..8192 sets sharpness only. face_camera: off, upright or full. reach 0..1000 metres from the camera for the pointer. blocked_by: a bit per collision layer whose solid colliders keep the pointer off, all by default. Null: Space Screen. | None |

## Character Controller

Moves a character by script along the ground and up steps and slopes, stopped by colliders. Inspector header: **Character Controller**. Catalog type: `character_controller`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Radius | `radius` | number | 0.05..100; one controller per object, mutually exclusive with rigid_body | `0.4` |
| Height | `height` | number | 0.1..200 and at least twice the radius | `1.8` |
| Offset | `offset` | vec3 | Each axis -10000..10000 local units | `[0,0,0]` |
| Slope Limit | `slope_limit_degrees` | number | 0..89 | `45` |
| Step Height | `step_height` | number | 0..10 | `0.35` |
| Skin Width | `skin_width` | number | 0.001..1 | `0.02` |
| Snap To Ground | `snap_to_ground` | number | 0..10 | `0.2` |

## Collider

Gives the object a collision shape that blocks bodies or reports overlaps. Inspector header: **Collider**. Catalog type: `collider`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Role, Blocker, Sensor | `role` | enum | blocker or sensor | Required |
| Center | `offset` | vec3 | Each axis -10000..10000 local units | Required |
| Shape, Size, Radius, Height, Convex, Polygon, Points, Depth | `shape` | object | {type:box, half_extents:[x,y,z]}, {type:sphere, radius:r}, {type:capsule, radius:r, height:h}, {type:mesh, convex?:boolean}, or {type:polygon, points:[[x,y],...], depth?:d}. Half extents, radius and depth 0.001..1000; capsule full Y height from twice the radius to 2000. Mesh convex defaults to false and uses the first Mesh Renderer on the same object. Dynamic bodies always use the hull. Polygon: 3..32 points in -1000..1000 in the object's XY plane, either way round, concave allowed, edges must not cross; depth defaults to 1 along Z. | Required |
| Friction | `friction` | number | 0..1. Ignored while material is set. | `0.5` |
| Bounciness | `bounciness` | number | 0..1. Ignored while material is set. | `0` |
| One Way, Off, Up, Down, Left, Right | `one_way` | enum or null | up, down, left or right: a one-way platform bodies and Character Controllers land on from that side (the collider's own axes) and pass through from the others. Blockers only. null or omitted is an ordinary collider. Scripts drop through with RigidBody:drop_through(seconds) or CharacterController:drop_through(seconds). | None |
| Material, None | `material` | ID or null | Asset ID of a Physics Material file (.physmat.json, see project_physics_material_create). Its friction, bounciness and combine rules replace this collider's own; editing the file changes every collider that names it. A missing file stops Play with an error naming it. null or omitted uses friction and bounciness here, combining friction by minimum and bounciness by maximum. | None |

## Decal

Projects a texture down onto the opaque surfaces inside a box. Inspector header: **Decal**. Catalog type: `decal`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Texture | `texture` | ID or null | Base Color texture asset ID projected onto the opaque surfaces inside the box; null paints the color alone. The top of the texture faces the object's -Z. | None |
| Color | `color` | RGBA | Multiplies the texture, alpha included. Channels 0..1. A decal paints its own color over the surface; it cannot read the surface's color. | `[1.0,1.0,1.0,1.0]` |
| Size X, Size Y, Size Z | `size` | number[3] | The box [x, y, z] in scene units, each above 0 and at most 10000, before the object's scale, centred on the object. It projects along the object's local -Y onto its XZ plane, follows uneven ground and covers anything opaque inside it. One per object, not beside a mesh_renderer, sprite_renderer or water. Shows in the Surface HDR display only; not on blended surfaces. | `[1.0,1.0,1.0]` |
| Fade | `fade` | number | 0..1, the share of the box depth over which it fades out at the far (-Y) side, and of the turn away over which it fades on surfaces not facing +Y; 0 is a hard edge. | `0.25` |
| Sorting Layer | `sorting_layer` | integer | Sorting Layer ID, as sprite_renderer | `0` |
| Sorting Order | `sorting_order` | integer | -32768..32767, as sprite_renderer: a higher order draws over a lower one where decals overlap | `0` |
| Normal Map | `normal_texture` | ID or null | Normal map texture asset ID, imported as data_linear, projected as texture is: it bends the surface the decal lights, so a crack looks dented. null leaves the surface's own direction. | None |
| Normal Strength (when Normal Map is set) | `normal_strength` | number | 0..2, how far normal_texture bends the surface; 0 is flat. Fades with the decal's alpha. | `1.0` |
| Roughness | `roughness` | number | 0.08..1, how rough the decal is lit: low is glossy, such as a wet patch; high is matte. | `0.8999999761581421` |
| Metallic | `metallic` | number | 0..1, how metallic the decal is lit. | `0.0` |

## Dropdown

Lets a player choose one of a list of options that opens over a Game UI. Inspector header: **Dropdown**. Catalog type: `ui_dropdown`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Interactable | `interactable` | boolean | Requires a Rect Transform on the same object under a Canvas, and no Button, Slider, Input Field or Toggle there. The same-object Image is the box. | `true` |
| Add Option, Option {n}, Option {n} Key, Remove Option | `options` | array | At most 64 of {text, key}. text is at most 256 characters; key, when set, is a Localization Key whose string shows instead. | Long; see `topic:components` |
| Value | `value` | integer | The chosen option, counted from 0, below the number of options. Scripts read it from 1; on_value_changed runs when a player chooses another. | `0` |
| Font Size | `font_size` | number | Canvas units. 1..1024. | `20` |
| Text Color | `text_color` | RGBA | Option text and arrow. Channels 0..1. | Long; see `topic:components` |
| List Color | `list_color` | RGBA | The open list's background. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlight Color | `highlight_color` | RGBA | The marked row of the open list. Channels 0..1. | `[0.7799999713897705,0.8600000143051147,1.0,1.0]` |
| Normal Tint | `normal` | RGBA | Multiplies the dropdown and its descendants. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlighted Tint | `highlighted` | RGBA | Tint when hovered or focused. Channels 0..1. | Long; see `topic:components` |
| Pressed Tint | `pressed` | RGBA | Tint while held. Channels 0..1. | Long; see `topic:components` |
| Disabled Tint | `disabled` | RGBA | Tint when Interactable is off. Channels 0..1. | Long; see `topic:components` |

## Foliage

Draws many copies of one mesh painted onto a terrain. Inspector header: **Foliage**. Catalog type: `foliage`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Geometry | `geometry` | object | Same geometry as Mesh Renderer. An imported mesh must be ready in Assets. | `{"type":"cube"}` |
| Material | `material` | ID or null | Existing scene material for the prototype. | None |
| Placements | `placements` | array | Local [x,y,z,yaw,scale] tuples, with yaw in radians and positive uniform scale. Up to 200000 placements across a scene. Use scene_components_edit stamp_foliage on an enabled group beneath terrain and scene_components_inspect with placements_offset to page the result. Replacing a Foliage component without this field preserves the placements. | `[]` |
| Draw Distance | `draw_distance` | number or null | Metres from the camera, 1..100000. Plants beyond it are not drawn and cast no shadow; over its last quarter they thin out and shrink. Omit to draw every plant. | None |
| Wind Response | `wind_response` | number | 0..1. How far the plants sway in the scene's wind, by height above each plant's base. 0 does not move. | `0` |

## Force Volume

Pushes every Dynamic Rigid Body whose centre is inside its box: wind, a fan, an updraft or thick air. Inspector header: **Force Volume**. Catalog type: `force_volume`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Size | `size` | number[3] | Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it. No collider or rigid_body is needed. Before each fixed step it pushes every Dynamic rigid_body whose centre of mass is inside; Kinematic and Static bodies and bodies another networked game controls are left alone. | `[2.0,2.0,2.0]` |
| Force | `force` | number[3] | Each axis -1000000..1000000, in the volume's own axes (its rotation; scale does not change it). Units per second squared with force_is_acceleration, else newtons. Overlapping volumes add. Lua ForceVolume:set_force(x, y, z) changes it in Play. | `[0.0,10.0,0.0]` |
| Force Is Acceleration | `force_is_acceleration` | boolean | true: the same push for every mass, as wind or lift. false: force over mass, so heavy bodies move less. | `true` |
| Falloff | `falloff` | number | 0..1. The push and drag fade from full at the middle of the box to 1 - falloff at its faces; 0 is even throughout. | `0.0` |
| Drag | `drag` | number | 0..1000 per second. Slows a body in proportion to its speed, as Rigid Body linear damping does; it never reverses a body in a step. Lua ForceVolume:set_drag(d). | `0.0` |

## Image

Draws a texture or a solid rectangle in a Game UI, optionally partly filled like a bar. Inspector header: **Image**. Catalog type: `ui_image`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Texture, None (Solid Color) | `texture` | ID or null | Base Color texture asset ID, or omit for a solid rectangle. | None |
| Color | `color` | RGBA | Each channel 0..1 | `[1,1,1,1]` |
| Fill | `fill` | number | Visible fraction in 0..1 | `1` |
| Fill Direction, Left, Right, Up, Down | `fill_direction` | enum | left, right, up, down. Direction of growth. | `"right"` |
| Draw As, Simple, Sliced | `draw_as` | enum | simple stretches the whole texture; sliced keeps the border corners at their size, stretches the edges along one axis and the middle along both. A fill shows part of a sliced image, cut like a simple one. | `"simple"` |
| Border Left, Border Right, Border Top, Border Bottom (when Draw As is Sliced) | `border` | number[4] | [left, right, top, bottom] of a sliced image in texture pixels, 0..16384; one texture pixel is one reference unit. Left plus right fits the texture's width, top plus bottom its height. A smaller rectangle shrinks the borders in proportion. | `[0,0,0,0]` |
| Fill Center (when Draw As is Sliced) | `fill_center` | boolean | Whether a sliced image draws its middle. | `true` |

## Input Field

Lets a player type one line of text into a Game UI. Inspector header: **Input Field**. Catalog type: `ui_input_field`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Interactable | `interactable` | boolean | Requires a Rect Transform on the same object under a Canvas. The same-object Image is the background. A player types into it; Enter submits. | `true` |
| Text | `text` | string | Text at the start of Play. One line, at most max_length characters. Scripts read and set it; on_value_changed runs when a player changes it, on_submit on Enter. | `""` |
| Placeholder | `placeholder` | string | Shown while the field is empty. At most 256 characters. | `"Enter text"` |
| Max Length | `max_length` | integer | Most characters a player may enter. 1..256. | `32` |
| Font Size | `font_size` | number | Canvas units. 1..1024. | `20` |
| Text Color | `text_color` | RGBA | Channels 0..1. | Long; see `topic:components` |
| Placeholder Color | `placeholder_color` | RGBA | Channels 0..1. | Long; see `topic:components` |
| Normal Tint | `normal` | RGBA | Multiplies the field and its descendants. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlighted Tint | `highlighted` | RGBA | Tint when hovered or focused. Channels 0..1. | Long; see `topic:components` |
| Pressed Tint | `pressed` | RGBA | Tint while held. Channels 0..1. | Long; see `topic:components` |
| Disabled Tint | `disabled` | RGBA | Tint when Interactable is off. Channels 0..1. | Long; see `topic:components` |
| Font, Default | `font` | string | As ui_text.font: a Game Font path to draw the text and placeholder with first, or empty. | `""` |

## Joint

Connects a Rigid Body to another body or to a point in the world. Inspector header: **Joint**. Catalog type: `joint`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Joint Type | `kind` | enum | fixed, hinge, slider, ball or spring | `"fixed"` |
| Connected Body, World Anchor | `connected_body` | ID or null | Other body object ID, or null to anchor to the world | None |
| Anchor | `anchor` | vec3 | Each axis -10000..10000 local units | `[0,0,0]` |
| Connected Anchor | `connected_anchor` | vec3 | Each axis -10000..10000 local units | `[0,0,0]` |
| Axis (when Joint Type is Hinge or Slider) | `axis` | vec3 | Finite; squared length greater than 1e-8 | `[0,1,0]` |
| Use Limits, Min Limit, Max Limit (when Joint Type is Hinge, Slider or Ball) | `limits` | number[2] or null | Finite ordered [min,max] for a hinge (radians) or slider (units), measured on the owning object: positive is the positive way about or along the axis | None |
| Rest Length (when Joint Type is Spring) | `rest_length` | number | 0..10000 | `1` |
| Stiffness (when Joint Type is Spring) | `stiffness` | number | 0..1000000 | `10` |
| Damping (when Joint Type is Spring) | `damping` | number | 0..1000000 | `1` |
| Collide Connected | `collide_connected` | boolean | true allows the connected bodies to collide | `false` |
| Motor, Target Velocity, Max Force (when Joint Type is Hinge or Slider) | `motor` | object or null | {target_velocity, max_force} drives a hinge (radians per second, torque) or slider (units per second, force). A positive velocity turns or moves the owning object the positive way about or along the axis. Velocity -10000..10000; max force 0..1000000000. Scripts change it with the Joint handle's set_motor_velocity. | None |
| Break Force | `break_force` | number or null | 0.001..1000000000 newtons: past this pull the joint lets go for the rest of Play and scripts on both objects hear on_joint_break. A resting mass pulls with mass times gravity. null never breaks | None |
| Break Torque | `break_torque` | number or null | 0.001..1000000000 newton metres: the same for the twist about the anchor | None |

## Keep Across Scenes

Carries this object and its children into the next scene a script loads. Inspector header: **Keep Across Scenes**. Catalog type: `keep_across_scenes`.

It has no settings.

## Layout Group

Places its children in a column, a row or a grid, and can scroll them. Inspector header: **Layout Group**. Catalog type: `ui_layout`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Direction, Vertical, Horizontal, Grid | `direction` | enum | vertical stacks direct children from the top down; horizontal from the left; grid fills equal cells left to right, then down. | `"vertical"` |
| Columns (when Direction is Grid) | `columns` | integer | Cells across in a grid. 1..64. | `3` |
| Cell Width, Cell Height (when Direction is Grid) | `cell_size` | number[2] | [width, height] of each grid cell in reference units; every child takes it. Above 0, up to 10000. | `[100,100]` |
| Spacing | `spacing` | number | Gap between children in reference units. -10000..10000. | `0` |
| Padding Left, Padding Top, Padding Right, Padding Bottom | `padding` | number[4] | [left, top, right, bottom] inside the group's rect. 0..10000 each. | `[0,0,0,0]` |
| Scroll | `scroll` | boolean | Clip the children to the group's padded rect and scroll them along the direction when they do not fit: by mouse wheel, or to keep the focused control in view. | `false` |
| Child Alignment, Stretch, Start, Center, End (when Direction is not Grid) | `child_align` | enum | Across the direction: stretch fills the padded width or height; start, center and end keep each child's own size. Needs ui_rect on the same object. A child keeps its size along the direction from its own offsets; its anchors and position are ignored. Disabled children leave no gap. Not used by a grid. | `"stretch"` |

## Lens Flare

Draws the rings, discs and streaks a bright source throws across the view. Inspector header: **Lens Flare**. Catalog type: `lens_flare`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Intensity | `intensity` | number | 0..100, how bright every element is; 0 draws none. The flare adds light before tone mapping, so exposure and bloom act on it. Lua LensFlare:set_intensity. | `1.0` |
| Color | `color` | RGB | Channels 0..1; multiplies every element, and the colour of the light on the same object. | `[1.0,1.0,1.0]` |
| Size | `size` | number | 0..10, multiplies every element's size. | `1.0` |
| Source Radius | `source_radius` | number | 0..1000 scene units, how wide the source is. The flare fades by how much of this disc opaque objects leave in view, easing over about a quarter of a second, and near the view's edge. Glass, particles and world canvases do not hide it. With a directional light on the object the source is the light's direction, any distance away, with a width of its own; it shows in perspective cameras only. Otherwise it is the object's place. The flare goes out with that light. One per object. Shows in the Surface HDR display only. | `0.5` |
| Preset, Elements, Add Element, Remove Element, Shape, Texture, Color, Brightness, Position, Size, Angle, Softness | `elements` | array | 0..16 {shape?:disc\|ring\|streak\|texture (default disc), texture?:ID (Base Color, for shape texture), position?:-2..4 (default 0: at the source; 1 is the middle of the view, 2 as far again on the other side), size?:0.001..4 (default 0.2, width as a share of the view's height), color?:RGB channels 0..1, brightness?:0..100 (default 0.5), softness?:0..1 (default 1; 0 is a hard edge), angle?:-360..360 degrees counter-clockwise}. The default list is the Sun preset. A view draws at most 32 flares, the first in the Hierarchy. | Long; see `topic:components` |

## Light

Lights the scene from a point, a cone, a rectangle, a disc or one direction, with optional shadows. Inspector header: **Point Light**, **Spot Light**, **Area Light**, **Directional Light**. Catalog type: `light`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Color | `color` | RGB | Three numbers in 0..1 | Required |
| Intensity | `intensity` | number | 0..16 | Required |
| Shadows, Range, Inner Half-Angle, Outer Half-Angle, Shape, Width, Height, Radius, Two-Sided, Quality | `kind` | object |  | Required |
| Affects Layers | `affects_layers` | integer | Affects Layers: bit n (0..31) lights objects on collision layer n; an object on a layer left out gets no light and casts no shadow from this light. 4294967295 lights every layer and 0 none. Layers come from project_physics. Ambient light, sky, fog and other lights are unchanged; baked lighting, Light Probes and Reflection Probes ignore it. Omit when replacing to keep it. | `4294967295` |
| Cookie, Cookie Size (when Kind is Spot or Directional) | `cookie` | object or null | Spot and directional lights only: {texture: Base Color texture asset ID, size?: 0.01..10000 metres default 10}. The picture colours and masks the light: white passes it, black or transparent blocks it; its top is the object's local +Y. A spot fits it to its outer angle; a directional light repeats it every size metres from the object's position. Up to 16 different pictures draw at once, at 512 x 512; a light beyond that, or whose texture is missing, shines without one. Surface HDR only. Omit when replacing to keep it; null takes it off. | None |
| Light Shafts (when Kind is Point or Spot) | `light_shafts` | boolean | Light Shafts: a point or spot light shows in the scene's fog, where its fog.light_shafts are enabled (scene_display). Its Shadows cut the glow; without them it glows through walls. A view shows its 16 strongest. Directional and area lights ignore it: the sun follows the fog's switch alone. Surface HDR only. | `false` |

## Light 2D

Lights the Lit sprites and tilemaps around it, or all of them. Inspector header: **Light 2D**. Catalog type: `light_2d`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Kind | `kind` | enum | global or point. Global lights every Lit sprite and tilemap its orders reach the same; point is a disc or a cone in the object's XY plane. | `"point"` |
| Color | `color` | RGB | Channels 0..1. Lights that overlap add up; a Lit picture is multiplied by the sum, so with no light on it a Lit sprite is black. | `[1.0,1.0,1.0]` |
| Intensity | `intensity` | number | 0..100, multiplies color. A white light at 1 shows a picture's own colors. | `1.0` |
| Inner Radius | `inner_radius` | number | 0..outer_radius scene units: full strength this far out. Point only. | `0.0` |
| Outer Radius | `outer_radius` | number | 0.01..10000 scene units: the light fades to nothing here. The object's scale does not change it. Point only. Lua Light2D:set_outer_radius. | `4.0` |
| Angle | `angle` | number | 1..360 degrees: the cone the light fills around the object's local +Y, soft at its sides. 360 is all round. Point only. | `360.0` |
| Sorting Layers | `sorting_layers` | integer[] | Sorting Layer IDs it reaches, as sprite_renderer sorting_layer. Empty reaches every layer. | `[]` |
| Lowest Order | `min_order` | integer | -32768..32767: the lowest sorting_order it reaches on each of those layers | `-32768` |
| Highest Order | `max_order` | integer | min_order..32767: the highest it reaches. The light reaches a sprite in front of or behind it alike, whatever covers it. It never lights meshes, particles, decals or UI, and light components never light a Lit sprite. A view draws at most 64 point lights: those that cover most of it, then the first in the Hierarchy. | `32767` |

## Light Probe

Stores baked diffuse light for the objects inside its radius. Inspector header: **Light Probe**. Catalog type: `light_probe`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Radius | `radius` | number | Positive world-space influence radius. | `5.0` |
| Blend Distance | `blend_distance` | number | Distance to fade inside the outer radius, from zero to radius. | `1.0` |
| Intensity | `intensity` | number | Nonnegative linear diffuse multiplier. | `1.0` |
| Lighting, Bake from Scene | `sh` | array | Nine baked [r,g,b] irradiance coefficients, or null until baked. Bake from Scene or scene_light_probe_bake fills it; an unbaked probe lights nothing. | None |

## Light Probe Volume

Stores baked diffuse light at a grid of probes in a box and blends it across objects inside. Inspector header: **Light Probe Volume**. Catalog type: `light_probe_volume`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Size | `size` | number[3] | Full width, height and depth of the box, each positive. The object's transform places, turns and scales it. | `[8.0,3.0,8.0]` |
| Probes | `probes` | integer[3] | Probes along X, Y and Z, corners included: 2..8 each, at most 256 in all. | `[4,2,4]` |
| Intensity | `intensity` | number | Nonnegative linear diffuse multiplier. | `1.0` |
| Blend Distance | `blend_distance` | number | Nonnegative distance outside the box over which its light fades to single Light Probes or the sky. | `1.0` |
| Lighting, Bake from Scene, {count} inside scenery, Baked file missing. Bake again. | `baked` | object | {texture,inputs}: the baked Assets/BakedLighting .hdr and what the bake read, or null. scene_light_probe_bake fills it; an unbaked volume lights nothing. | None |

## Line Renderer

Draws a camera-facing ribbon through a list of points: a beam, a rope or a path. Inspector header: **Line Renderer**. Catalog type: `line_renderer`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Points, Add Point, Remove Point | `points` | number[3] array | 2..256 points [x,y,z], each axis -1000000..1000000. A camera-facing ribbon runs through them in order, in the object's space unless use_world_space. Lua LineRenderer:set_points and set_point replace them in Play only. | `[[0.0,0.0,0.0],[0.0,0.0,1.0]]` |
| Use World Space | `use_world_space` | boolean | The points are world positions and stay put when the object moves. | `false` |
| Loop | `loop` | boolean | Join the last point to the first; the way back counts as part of the length. With texture_mode tile, a whole number of copies fits it. A line of fewer than three places stays open. | `false` |
| Start Width | `start_width` | number | 0..1000 scene units at the first point; the width follows the distance along the line to end_width. | `0.5` |
| End Width | `end_width` | number | 0..1000 scene units at the last point. | `0.5` |
| Start Color | `start_color` | RGBA | Colour at the first point, alpha included; channels 0..1. It follows the distance along the line to end_color. | `[1.0,1.0,1.0,1.0]` |
| End Color | `end_color` | RGBA | Colour at the last point; channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Width Curve, Width Multiplier, Preset, Key Time, Key Value, Ease | `width_curve` | object or null | {keys:[{time,value,ease}]}: 1..64 keys as particle_system size_curve, times 0..1 from the first point to the last, values 0..1000 that multiply start_width. Replaces end_width. null or omitted is off. | None |
| Use Gradient, Gradient, Add Color Stop, Add Alpha Stop, Location, Color, Alpha | `gradient` | object or null | {colors:[{time,color:[r,g,b]}],alphas:[{time,alpha}]}: 2..8 of each, strictly increasing times 0..1 from the first point to the last, channels 0..1; colors omitted is white, alphas omitted is opaque. Replaces start_color and end_color. null or omitted is off. | None |
| End Cap, Flat, Round (when Loop is off) | `end_cap` | enum | flat cuts the ribbon straight at its ends; round adds a half circle past each, as wide as the ribbon there. Unused with loop. | `"flat"` |
| Texture | `texture` | ID or null | Base Color texture asset ID shown along the ribbon, its height across it. The colours or the gradient multiply it, and its alpha replaces the soft edges. null is plain colour. | None |
| Texture Mode, Stretch, Tile (when a texture is chosen) | `texture_mode` | enum | stretch shows the texture once from the first point to the last; tile repeats it every tile_length. | `"stretch"` |
| Tile Length (when a texture is chosen and Texture Mode is Tile) | `tile_length` | number | 0.001..10000 scene units one copy covers, for tile. | `1.0` |
| Scroll (when a texture is chosen) | `scroll` | number | -1000..1000 lengths of the texture a second it moves from the first point towards the last, on game time in Play. | `0.0` |
| Blend, Alpha, Additive | `blend` | enum | alpha or additive, as particle_system. Drawn with blended surfaces, at most 256 lines and trails a scene. | `"alpha"` |

## Look At

Turns a bone, such as a head, toward a target object in Play, within limits. Inspector header: **Look At**. Catalog type: `look_at`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Target | `target` | ID or null | Object this bone (a head) turns toward, in Play after animation and before Two Bone IK. Not this object; null leaves the animated pose. Lua LookAt.target reads and sets it. Scripts cannot move the bone while it is on. | None |
| Forward Axis | `forward_axis` | enum | z, -z, x, -x, y or -y: the bone's own axis that points the way it faces. Left-right turns are about the bone's +Y, or its +Z when forward is y or -y. | `"z"` |
| Weight | `weight` | number | 0..1: 0 keeps the animated pose, 1 turns all the way. Lua LookAt.weight reads and writes it. | `1.0` |
| Left/Right Limit | `left_right_limit` | number | 0..180 degrees left or right of the animated pose, in the bone's parent's space. A target past it holds the bone at the limit; one behind keeps the side the bone was turned to. | `70.0` |
| Up/Down Limit | `up_down_limit` | number | 0..90 degrees up or down from the animated pose. | `40.0` |
| Turn Speed | `speed` | number | Degrees a second the turn may change by, above 0 up to 100000. Play starts from the animated pose. | `240.0` |
| Parent Share | `parent_share` | number | 0..1 of the turn the bone's parent (a neck) makes; the bone makes the rest. Above 0 needs a parent, which scripts then cannot move. | `0.0` |

## Mesh Renderer

Draws a mesh with a material. Inspector header: **Mesh Renderer**. Catalog type: `mesh_renderer`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Geometry | `geometry` | object | {type:cube}, {type:primitive, shape:sphere\|capsule\|triangular_prism\|cylinder\|plane}, or {type:imported, asset:mesh ID} | Required |
| Material | `material` | ID or null | Existing scene material | None |
| Tint | `tint` | RGBA | Four numbers in 0..1 | Required |
| Level of Detail | `lod_levels` | array | Ordered {screen_height, geometry} levels after the base geometry. Fractions must be strictly descending in (0,1]. Each level applies strictly below its threshold. While an object stays in view its level changes only a tenth past the threshold. | `[]` |
| Cross-Fade (when Level of Detail has a level) | `cross_fade` | boolean | In Play an opaque or cutout object fades between its levels over 0.3 s of game time instead of changing at once. Both levels draw meanwhile. Blend materials change at once. Saved only when true. | `false` |
| Blend Shapes (when the mesh has blend shapes) | `shapes` | object | Blend shape weights by shape name, each 0..1, for example {"Smile": 0.5}. The names are the ones the mesh's model gives its morph targets. A weight of 0 is not saved. The 8 largest draw at once. | `{}` |
| Cast Shadows | `cast_shadows` | string | on, off or shadows_only. off draws without a shadow; shadows_only casts a shadow without drawing, and the editor's Scene view draws it while selected. | `"on"` |
| Static | `static` | boolean | Marks scenery that does not move. Saved only when true. Bake Lighting bakes sky and bounce light into its lightmap or vertices. | `false` |

## Nav Agent

Walks the object along a path to a destination over the walkable ground. Inspector header: **Nav Agent**. Catalog type: `nav_agent`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Speed | `speed` | number | Units per second along the path. 0..1000. | `3.5` |
| Stopping Distance | `stopping_distance` | number | Distance from the destination at which the agent stops. 0..1000. | `0.1` |
| Radius | `radius` | number | Clearance kept from obstacles. 0.05..100. | `0.4` |
| Slope Limit | `max_slope_degrees` | number | Steepest walkable ground. 0..89. | `45` |
| Avoid Other Agents | `avoidance` | boolean | Keep clear of other Nav Agents that also have it on. Scripts call set_destination on the NavAgent handle; one per object, not with a Character Controller or a Dynamic Rigid Body. | `true` |

## Navigation Area

Makes the ground inside a box cost more or less for Nav Agents to cross, or blocks it. Inspector header: **Navigation Area**. Catalog type: `nav_area`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Center | `center` | array | Local centre of the box [x,y,z]. Finite. | `[0.0,0.0,0.0]` |
| Size | `size` | array | Local full width, height and depth [x,y,z], each above 0 and at most 10000. Scaled with the object. | `[1.0,1.0,1.0]` |
| Cost | `cost` | number | Each unit walked inside counts as this many when Nav Agents and host.nav queries choose a route: above 1 to avoid, below 1 to prefer. 0.1..100. Speed is unchanged. Where areas overlap, the highest cost applies. | `1.0` |
| Blocked | `blocked` | boolean | No walkable ground inside the box or within an agent's radius of it; wins over any cost where areas overlap. Scripts change cost, blocked and enabled through the NavArea handle during Play. | `false` |

## Navigation Link

Lets Nav Agents cross a gap between two points on an arc. Inspector header: **Navigation Link**. Catalog type: `nav_link`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Start | `start` | array | Local takeoff position [x,y,z]. Must bind to walkable ground for the agent's radius and slope. | `[-1.0,0.0,0.0]` |
| End | `end` | array | Local landing position [x,y,z], horizontally separated from Start. | `[1.0,0.0,0.0]` |
| Bidirectional | `bidirectional` | boolean | Allow travel from End back to Start. | `false` |
| Arc Height | `arc_height` | number | Finite nonnegative height above the takeoff-to-landing line, in world units. | `0.5` |

## Navigation Obstacle

Removes the walkable ground under a box or cylinder that moves, so Nav Agents go round it. Inspector header: **Navigation Obstacle**. Catalog type: `nav_obstacle`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Shape, Box, Cylinder | `shape` | enum | box or cylinder (upright along the object's Y), in the object's local space and moving, turning and scaling with it. | `"box"` |
| Center | `center` | array | Local centre [x,y,z], finite, each axis within 10000. | `[0.0,0.0,0.0]` |
| Size (when Shape is Box) | `size` | array | Box width, height and depth [x,y,z], each above 0 and at most 10000. | `[1.0,1.0,1.0]` |
| Radius (when Shape is Cylinder) | `radius` | number | Cylinder radius, above 0 and at most 10000. | `0.5` |
| Height (when Shape is Cylinder) | `height` | number | Cylinder height, above 0 and at most 10000. | `2.0` |
| Move Threshold | `move_threshold` | number | 0..100 scene units. During Play the ground is updated when any part of the obstacle has moved further than this since the last update; turning it on or off always updates. Removes the walkable ground under it and within an agent's radius of it, where the ground is within 0.3 of its height; agents whose route it blocks find another. Not on an object with a Nav Agent; its object's own colliders are not ground. At most 32 enabled at once. Scripts turn it on and off through the NavObstacle handle. | `0.10000000149011612` |

## Net Sync

Sends this object's position and rotation, and optionally its Animator, to the other games in a network session. Inspector header: **Net Sync**. Catalog type: `net_sync`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Send Rate | `send_rate` | integer | Pose updates per second while the object moves. 1..60. | `20` |
| Interpolate | `interpolate` | boolean | Blend between received poses instead of jumping to each one. The game that owns the object sends its position and rotation; the host owns every synced scene object until a script calls host.net.set_owner, and the game that calls host.net.spawn owns what it spawns. One per object. Beside a Dynamic Rigid Body, the controlling game simulates it and the others move it to the received pose; things there still collide with it. Objects from host.spawn are not synced. | `true` |
| Sync Animator | `sync_animator` | boolean | Also send the object's first state machine Animator: state, time, transition, speed, changed parameters and triggers. Other games follow it and take no transitions of their own; their scripts' Animator writes are ignored. Root Motion and IK targets are not sent. | `false` |
| Host Decides | `host_decides` | boolean | The host decides where the object is, whichever game controls it. That game sends its input instead of its position, runs the script's on_predict at once and corrects itself by the host's answers, so a changed game cannot move it further than its script allows. Without on_predict only the host moves it. Everything else a controlling game may do stays. | `false` |
| Send To | `send_to` | enum | everyone, near or owner_only. Which games the host sends the object to: near means games that control an object within near_distance; owner_only means only the game that controls it. The host and the controlling game always have it. Elsewhere it is hidden, not destroyed, and comes back as it is by then. host.net.set_visible overrides it for one game. | `"everyone"` |
| Near Distance (when Send To is Near) | `near_distance` | number | World units from the nearest object the other game controls, for send_to near; it is hidden again past a tenth more. A game that controls nothing gets everything. 1..10000. | `50.0` |

## On-Screen Control

Is a stick or a button on a Game UI that feeds an Input Action, for a finger or the mouse. Inspector header: **On-Screen Control**. Catalog type: `ui_on_screen_control`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Control | `control` | enum | stick or button. Requires a Rect Transform on the same object under a Canvas on screen, and no Button, Slider, Input Field, Toggle or Dropdown there. It is the largest circle in the middle of the rect, held by one finger or the mouse. | `"stick"` |
| Input Action | `action` | string | ID of the project's Input Action it feeds, beside its keys, mouse and gamepad: a 1D or 2D Axis for a stick, a Button for a button. Empty for none. | `""` |
| Color | `color` | RGBA | The disc, over a same-object Image. Channels 0..1; alpha 0 for none. | `[1.0,1.0,1.0,0.25]` |
| Active Color | `active_color` | RGBA | A stick's knob, or a button's disc while held. Channels 0..1. | `[1.0,1.0,1.0,0.5]` |
| Touch Only | `touch_only` | boolean | Shown and working only while touch is the device in use. | `false` |

## Particle System

Emits and draws many small particles for smoke, sparks, dust and similar effects. Inspector header: **Particle System**. Catalog type: `particle_system`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Duration (when the Main section is open) | `duration` | number | 0.001..1000000 seconds | `5.0` |
| Looping (when the Main section is open) | `looping` | boolean | Restart emission at the end of Duration. | `true` |
| Play on Start (when the Main section is open) | `play_on_start` | boolean | Play when the system becomes active. | `true` |
| Max Particles (when the Main section is open) | `max_particles` | integer | 1..1000000 live particles | `1000` |
| Simulate on GPU (when the Main section is open) | `simulate_on_gpu` | boolean | Simulate on GPU: the graphics card moves the particles, for hundreds of thousands at little cost to the game. Leaves out collision (and on_particle_hit), trail, sub_emitters and mesh, and another system's sub_emitters cannot fire this one; the Console names what a playing scene leaves out. Particles take other random values from the same ranges, and each counts towards max_particles until the longest start_lifetime has passed. is_playing, play, stop and emit work as before. | `false` |
| Start Lifetime (when the Main section is open) | `start_lifetime` | number[2] | Ordered [min,max] in 0.001..1000000 seconds | `[5.0,5.0]` |
| Start Speed (when the Main section is open) | `start_speed` | number[2] | Ordered [min,max] in 0..1000000 scene units per second | `[5.0,5.0]` |
| Start Size (when the Main section is open) | `start_size` | number[2] | Ordered [min,max] in 0..1000000 scene units | `[1.0,1.0]` |
| Start Color (when the Main section is open) | `start_color` | RGBA | Each channel 0..1 | `[1.0,1.0,1.0,1.0]` |
| Gravity Modifier (when the Main section is open) | `gravity_modifier` | number | -100..100, multiplied by scene gravity | `0.0` |
| Drag (when the Main section is open) | `drag` | number | 0..100 per second: how fast particles lose speed. 0 keeps their speed for life; with gravity they approach a fall speed of gravity divided by drag | `0.0` |
| Force (when the Main section is open) | `force` | number[3] | A steady acceleration [x,y,z] on every particle, each -1000..1000 units per second squared, in the simulation space: it turns with the object for local, world axes for world. Wind and lift; with drag particles settle to a drift of force divided by drag | `[0.0,0.0,0.0]` |
| Wind (when the Main section is open) | `wind` | number | 0..100: how much the scene's wind and wind_zone push the particles. At 1, wind of strength 1 speeds them up by 10 units per second squared; with drag they settle to a drift | `0.0` |
| Simulation Space, Local, World (when the Main section is open) | `simulation_space` | enum | local or world | `"local"` |
| Rate over Time (when the Emission section is open) | `emission_rate` | number | 0..1000000 particles per second | `10.0` |
| Add Burst, Time, Count (when the Emission section is open) | `bursts` | object array | [{time,count}]; time in seconds from 0 to Duration; count is an integer in 1..1000000 | `[]` |
| Shape, Angle, Radius, Size (when the Shape section is open) | `shape` | object | {type:cone, angle_degrees:0..90, radius}, {type:sphere, radius}, or {type:box, size:[x,y,z]}; radius and each axis size in 0..1000000 scene units | `{"angle_degrees":25.0,"radius":1.0,"type":"cone"}` |
| Color Key, Time (when the Color over Lifetime section is open) | `color_over_lifetime` | object array | [{time,color:[r,g,b,a]}]; two to four keys with strictly increasing times; time and channels in 0..1 | Long; see `topic:components` |
| Start, End (when the Size over Lifetime section is open) | `size_over_lifetime` | number[2] | Start and end size multipliers, each in 0..1000000. Ignored while size_curve is set | `[1.0,1.0]` |
| Size Curve, Size Multiplier, Preset, Key Time, Key Value, Ease (when the Size over Lifetime section is open) | `size_curve` | object or null | {keys:[{time,value,ease}]}: 1..64 keys with strictly increasing times in 0..1 (birth to end of life) and values in 0..1000000 that multiply the start size; ease is linear (default), ease_in, ease_out, smooth or step and shapes the stretch to the next key. Replaces size_over_lifetime for drawing and collision. null or omitted is off. | None |
| Texture (when the Renderer section is open) | `texture` | ID or null | Optional Base Color texture asset ID | None |
| Blend, Alpha, Additive (when the Renderer section is open) | `blend` | enum | alpha or additive | `"alpha"` |
| Collide With World, Bounce, Lifetime Loss, Radius Scale (when the Collision section is open) | `collision` | object or null | {bounce:0..1 default 0.5, lifetime_loss:0..1 default 0, radius_scale:0..1 default 1}: particles hit solid colliders, in Play and the Scene preview, keep that share of their speed reflected, and lose that share of their lifetime per hit. radius_scale is the share of the drawn size that collides: 1 rests a particle's edge on the surface, 0 its centre. A Script on the object may define on_particle_hit to hear each hit. null or omitted is off. | None |
| Sheet Columns (when the Renderer section is open) | `sheet_columns` | integer | 1..256 frames across the texture; columns times rows is at most 256. 1 by 1 draws the whole texture | `1` |
| Sheet Rows (when the Renderer section is open) | `sheet_rows` | integer | 1..256 frames down the texture, numbered left to right, then top to bottom | `1` |
| Sheet Mode, Over Lifetime, Loop, Random Frame (when the Renderer section is open and the sheet has more than one frame) | `sheet_mode` | enum | lifetime plays the frames once over each particle's life, loop repeats them at sheet_frame_rate, random holds one frame chosen at emission | `"lifetime"` |
| Frame Rate (when the Renderer section is open and Sheet Mode is Loop) | `sheet_frame_rate` | number | 0.01..1000 frames per second, for loop | `10.0` |
| Start Rotation, Min, Max (when the Main section is open) | `start_rotation` | number[2] | Ordered [min,max] in -36000..36000 degrees, counter-clockwise as the camera sees it | `[0.0,0.0]` |
| Spin, Min, Max (when the Main section is open) | `spin` | number[2] | Ordered [min,max] in -36000..36000 degrees per second, positive counter-clockwise | `[0.0,0.0]` |
| Random Spin Direction (when the Main section is open) | `random_spin_direction` | boolean | Half of the particles, chosen at random, spin the other way | `false` |
| Trails, Trail Time, Trail Width, Fade to Tail (when the Renderer section is open) | `trail` | object or null | {time:0.01..10 seconds default 0.25, width:0.01..10 default 0.5, fade:boolean default true}: each particle draws a camera-facing ribbon through where it was over the last time seconds, width times its size wide, in its colour and the system's blend, fading to the tail when fade is on. Up to 4096 particles of a system carry one at once. null or omitted is off. | None |
| Render As, Billboard, Mesh, Geometry, Material, Cast Shadows, Tumble (when the Renderer section is open) | `mesh` | object or null | {geometry: as mesh_renderer, default cube, material: ID or null, cast_shadows: boolean default true, tumble: boolean default true}: Render As Mesh. Each particle draws as a lit mesh at the mesh's own size times the particle's, tinted by its colour, and its alpha multiplies the opacity of a Blend or Mask material. tumble starts each turned at random and turns it about an axis of its own by start_rotation and spin; off turns it about its up axis. texture, sheet_* and blend then apply to trails and billboards only. At most 20000 mesh particles live at once in a scene. null or omitted draws billboards. | None |
| Use Noise, Strength, Frequency, Scroll Speed (when the Noise section is open) | `noise` | object or null | {strength:0..1000 units per second default 1, frequency:0.001..100 swirls per unit default 0.5, scroll_speed:0..100 swirls per second default 0}: particles drift through a smooth swirling field in the simulation space, at about strength units per second, on top of their velocity, which is unchanged. Higher frequency is finer motion; scroll_speed moves the field itself. Strength 0 is the same as none. Runs in Play and the Scene preview. null or omitted is off. | None |
| Add Sub Emitter, Trigger, Death, Collision, Target, Count (when the Sub Emitters section is open) | `sub_emitters` | object array | Up to 4 [{trigger:death\|collision default death, target: object ID, count:1..1000000 default 1}]. Where a particle dies (lifetime ends or a hit ends it) or hits a solid collider, the target object's first enabled Particle System emits count particles from its own shape and settings, placed there; nothing is inherited. The target must exist and following targets must not lead back to this system. Up to 4096 deaths and hits fire per tick in a scene. | `[]` |

## Path

A line through its enabled child objects, in Hierarchy order, that a camera can ride. Inspector header: **Path**. Catalog type: `path`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Smooth | `smooth` | boolean | true: a curve through every point. false: straight lines between them. The points are not a field: they are the object's enabled direct children in Hierarchy order, at their world positions, at most 1000; move, add, duplicate, delete or reorder them as objects. Fewer than two points draws nothing and a camera on it holds still. | `true` |
| Closed | `closed` | boolean | true: the last point joins the first. | `false` |

## Path Mesh

Makes a road, track or wall along the Path on its object, drawn by the Mesh Renderer. Inspector header: **Path Mesh**. Catalog type: `path_mesh`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Width | `width` | number | 0.05..100 metres across. The mesh runs along the path on the same object. The object's first mesh_renderer draws it in place of its geometry, with that renderer's material, tint and cast_shadows; lod_levels and is_static do not apply. A collider with shape mesh on the object uses the same mesh. | `4.0` |
| Thickness | `thickness` | number | 0..50 metres down from the top; 0 makes a sheet seen from above only. | `0.30000001192092896` |
| Texture Length | `uv_length` | number | 0.05..1000 metres of path one copy of the texture covers. A closed path rounds it so whole copies fit. | `4.0` |
| Follow Ground | `follow_ground` | boolean | true: each point of the mesh takes the height of the terrain under or over it, the highest where terrains overlap. Only terrains count as ground. Over a hole or beside every terrain it keeps the path's shape, joined to the ground either side. | `false` |
| Height Offset | `height_offset` | number | -100..100 metres the top is lifted above the path or the ground. | `0.05000000074505806` |

## Post Process Volume

Overrides chosen post-processing values while a camera is inside its box, or everywhere. Inspector header: **Post Process Volume**. Catalog type: `post_process_volume`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Global | `global` | boolean | true applies everywhere with no box; size and blend_distance are then unused. | `false` |
| Size (when Global is off) | `size` | number[3] | Box width, height and depth, each above 0 and at most 10000, centred on the object and turning and scaling with it. | `[10.0,5.0,10.0]` |
| Blend Distance (when Global is off) | `blend_distance` | number | 0..1000 scene units outside the box over which the change fades to none. | `2.0` |
| Weight | `weight` | number | 0..1. How much of the change applies inside. | `1.0` |
| Priority | `priority` | integer | -1000..1000. Volumes apply lowest first, Global before local at equal priority, so the highest has the last word. | `0` |
| SSAO, Override, Bloom, Tonemapper, Saturation, Depth of Field, Auto Exposure, Film Grain, Chromatic Aberration, Motion Blur, Screen Reflections | `overrides` | object | Only the overridden values, shaped like the scene's post_process, for example {"grading": {"saturation": 0.2}}. Each keeps its post_process range. They apply over the scene's own values and over host.post.set. Numbers blend by weight; an effect turned on fades in from intensity 0; grading.tonemapper, auto_exposure.enabled, motion_blur.quality and screen_reflections.quality switch at half weight. Names: ssao.enabled, ssao.radius, ssao.intensity, ssao.bias, bloom.enabled, bloom.threshold, bloom.soft_knee, bloom.intensity, grading.tonemapper, grading.saturation, grading.contrast, grading.temperature, grading.tint, grading.vignette, depth_of_field.enabled, depth_of_field.focus_distance, depth_of_field.focus_range, depth_of_field.blur, auto_exposure.enabled, auto_exposure.min_stops, auto_exposure.max_stops, auto_exposure.speed, color_lookup.strength, film_grain.strength, film_grain.size, chromatic_aberration.strength, motion_blur.strength, motion_blur.quality, screen_reflections.enabled, screen_reflections.intensity, screen_reflections.distance, screen_reflections.roughness_limit, screen_reflections.thickness, screen_reflections.quality. Anti-aliasing and the lookup texture are set for the whole scene. screen_color: WGSL source (8 KiB) of a Screen Color Shader, checked as scene_display_set checks the scene's, that replaces the scene's while the camera is inside the box (everywhere when global, at any weight above 0); where several apply the highest priority wins, with no blending. | `{}` |

## Rect Transform

Places a Game UI element inside its parent with anchors and offsets. Inspector header: **Rect Transform**. Catalog type: `ui_rect`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Anchor Preset | `anchor_min` | vec2 | Lower-left corner normalized to the parent rectangle. X goes right, Y goes up. | `[0.5,0.5]` |
| Anchor Preset | `anchor_max` | vec2 | Upper-right corner normalized to the parent rectangle. Each axis lies in 0..1 and min <= max. | `[0.5,0.5]` |
| Pos X, Pos Y, Width, Height, Left, Bottom | `offset_min` | vec2 | Lower-left offset in reference pixels, +X right and +Y up. | `[-100,-30]` |
| Pos X, Pos Y, Width, Height, Right, Top | `offset_max` | vec2 | Upper-right offset in reference pixels, +X right and +Y up. | `[100,30]` |
| Opacity | `opacity` | number | 0..1. Multiplies the alpha of this element and its descendants. At 0 they take no pointer input and focus skips them. | `1` |
| Clip Children | `clip_children` | boolean | Its descendants are drawn and take the pointer only inside this rectangle. Nested clips intersect, with each other and with scrolling Layout Groups. A control cut away entirely takes no focus. | `false` |
| Follow | `follow` | object or null | Only on an element directly under a Canvas: {object, offset, hide_behind_camera}. Its anchor point is placed each frame where the object's world position plus offset (vec3, world units, default 0) appears on screen; anchors, offsets and size still apply from there. hide_behind_camera defaults to true. A missing or disabled object hides it. | None |

## Reflection Probe

Gives shiny surfaces inside its radius a reflection of a baked room or an HDR panorama. Inspector header: **Reflection Probe**. Catalog type: `reflection_probe`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Custom HDR Panorama, Bake from Scene | `panorama` | texture asset ID | Imported HDR panorama, or null for a new empty probe. Bake from Scene captures the room into an HDR asset. | None |
| Radius | `radius` | number | Positive world-space influence radius. | `5.0` |
| Blend Distance | `blend_distance` | number | Distance to fade inside the outer radius, from zero to radius. | `1.0` |
| Panorama Yaw | `yaw_degrees` | number | Panorama rotation around world Y in degrees, 0..360. | `0.0` |
| Intensity | `intensity` | number | Nonnegative linear specular multiplier. | `1.0` |

## Rigid Body

Moves the object under physics: falling, pushed by forces, or driven by script or animation. Inspector header: **Rigid Body**. Catalog type: `rigid_body`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Body Type | `body_type` | enum | dynamic, kinematic or static; one body per object, mutually exclusive with character_controller | `"dynamic"` |
| Mass | `mass` | number | 0.001..1000000 | `1` |
| Linear Damping | `linear_damping` | number | 0..1000 | `0` |
| Angular Damping | `angular_damping` | number | 0..1000 | `0.05` |
| Gravity Scale | `gravity_scale` | number | -100..100 | `1` |
| Wind | `wind` | number | 0..100: how much the scene's wind and wind_zone push a Dynamic body. At 1, wind of strength 1 speeds it up by 10 units per second squared, whatever its mass | `0` |
| Freeze Position, Constrain to 2D | `lock_translation` | boolean[3] | X, Y, Z | `[false,false,false]` |
| Freeze Rotation, Constrain to 2D | `lock_rotation` | boolean[3] | X, Y, Z | `[false,false,false]` |
| Continuous Collision | `ccd` | boolean | true enables continuous collision detection | `false` |

## Script

Runs a Lua file's callbacks on this object, with its declared properties. Inspector header: **Script**. Catalog type: `script`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Source | `binding` | object | For a Lua asset use {object_id:owner ID, source_id:Lua asset ID, enabled:same as component, properties:{}}. Up to 64 saved overrides. For Lua modules with a properties table, values follow the declared type and defaults are omitted. Values use {type,value}, with types number, bool, text, vec3, object_ref, asset_ref, prefab_ref, scene_ref, sound_ref and sensor_ref. Reference values use stable object or asset IDs; a scene_ref uses a saved scene's file name, such as room.scene.json. Legacy bindings can use a tagged target in place of object_id, plus optional state_defaults and commands. | Required |
| Not a row. Set when the script is attached; decides whether the Inspector shows its rows. | `source_kind` | enum or null | asset for a Lua asset; omit for embedded or baked source | None |
| Movement | `movement` | enum | ordinary or kinematic_sphere (file-backed only) | `"ordinary"` |

## Skin

Deforms an imported mesh with the bones of its skeleton. Inspector header: **Skin**. Catalog type: `skin`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Joints | `joints` | ID array | 1..256 existing joint object IDs in palette order; one skin per object | Required |
| Not a row. Written by import. | `inverse_bind_matrices` | matrix array | One 16-number finite column-major inverse bind matrix per joint | Required |

## Slider

Lets a player drag or step a value between a minimum and a maximum. Inspector header: **Slider**. Catalog type: `ui_slider`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Interactable | `interactable` | boolean | Requires a Rect Transform on the same object under a Canvas. The same-object Image is the track. | `true` |
| Min Value | `min_value` | number | Below max_value. | `0` |
| Max Value | `max_value` | number | Above min_value. | `1` |
| Value | `value` | number | Within min_value..max_value. Scripts read and set it; on_value_changed runs when a player changes it. | `0` |
| Whole Numbers | `whole_numbers` | boolean | Round to integers and step by 1. | `false` |
| Direction, Left, Right, Up, Down | `direction` | enum | left, right, up or down: the way the value grows. | `"right"` |
| Fill Color | `fill_color` | RGBA | Color of the filled part. Channels 0..1. | `[0.25,0.550000011920929,0.949999988079071,1.0]` |
| Handle Color | `handle_color` | RGBA | Color of the handle. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Normal Tint | `normal` | RGBA | Multiplies the slider and its descendants. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlighted Tint | `highlighted` | RGBA | Tint when hovered or focused. Channels 0..1. | Long; see `topic:components` |
| Pressed Tint | `pressed` | RGBA | Tint while dragged or held. Channels 0..1. | Long; see `topic:components` |
| Disabled Tint | `disabled` | RGBA | Tint when Interactable is off. Channels 0..1. | Long; see `topic:components` |

## Sprite Renderer

Draws a flat picture, or one frame of a sprite sheet, in the object's XY plane, and plays its named clips. Inspector header: **Sprite Renderer**. Catalog type: `sprite_renderer`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Texture | `texture` | ID or null | Base Color texture asset ID. Where it is transparent the sprite is too. null draws a plain rectangle. | None |
| Color | `color` | RGBA | Multiplies the texture, alpha included. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Width, Height (when no frames are cut) | `size` | number[2] | Width and height in scene units, each above 0 and at most 10000, before the object's scale. The sprite lies in the object's XY plane; nearer sprites draw over farther ones. Unused once frames are cut: each frame draws at its pixels over pixels_per_unit. | `[1.0,1.0]` |
| Flip X | `flip_x` | boolean | Mirror left to right. | `false` |
| Flip Y | `flip_y` | boolean | Mirror top to bottom. | `false` |
| Lit | `lit` | boolean | true: light_2d components light it, and it is black where none reaches. false shows the picture's own colors. light components never change it. | `false` |
| 2D Rig, Edit Rig…, Create Bones | `rig` | ID or null | Mesh asset ID of a .rig2d file: its mesh is drawn in place of the rectangle, bent by the skin component on the same object, whose joints are the rig's bones in order. flip_x and flip_y mirror the bent picture about the object's origin and leave the bones in place. Omit for none. | None |
| Columns (when no frames are cut) | `columns` | integer | 1..256: the texture is a grid sheet this many cells across | `1` |
| Rows (when no frames are cut) | `rows` | integer | 1..256 cells down the sheet | `1` |
| Frame | `frame` | integer | The frame shown from 0: an index into frames, or without frames a cell below columns*rows, counted left to right then top to bottom | `0` |
| Sorting Layer | `sorting_layer` | integer | Sorting Layer ID from scene_inspect project_physics.sorting_layers; layers draw in list order before sorting_order. 0 is Default; a removed layer's draws draw on Default | `0` |
| Sorting Order | `sorting_order` | integer | -32768..32767, like Unity's Order in Layer: a higher order draws over a lower one whatever their distance; equal orders draw nearer over farther | `0` |
| Animation, Frames per Second, First Frame, Last Frame, Loop, Play on Start | `animation` | object or null | {fps:0.1..240 default 12, first:frame default 0, last:frame or omitted for the last, looping default true, play_on_start default true}: plays frames first..last in Play without a script. Scripts use the SpriteRenderer handle. null or omitted is off. | None |
| Not a row. Set by Apply Frames in the Sprite Editor from the sheet's pixel size. | `sheet_size` | integer[2] | The sheet's [width, height] in pixels, 1..16384, that frames are cut from; required with frames, [0,0] without | `[0,0]` |
| Not a row. Cut in the Sprite Editor, opened with Edit Frames…: Slice Grid, Auto Slice, dragged rectangles and Pivot. | `frames` | array | Up to 4096 {rect:[left,top,width,height] pixels from the sheet's top-left, inside sheet_size, pivot?:[x,y] default [0.5,0.5]}. The pivot is a fraction of the frame from its bottom-left, -10..10, placed on the object's origin. Empty uses the columns by rows grid. | `[]` |
| Pixels Per Unit (when frames are cut) | `pixels_per_unit` | number | 0.01..100000 sheet pixels per scene unit for cut frames | `100.0` |
| Clips, Name, Clip Frames, Clip Frames per Second, Mode, Add Clip, Remove Clip | `clips` | array | Up to 256 {name:1..64 bytes, unique, frames:[frame,...] 1..4096 in play order, fps?:0.1..240 default 12, mode?:loop\|ping_pong\|once default loop}. Lua play(name) plays one; once holds its last frame. | `[]` |
| Default Clip (when the sprite has a clip) | `default_clip` | string or null | A clip name that plays when Play starts, before any animation | None |

## Target Group

Stands for several objects: in Play its object moves to their weighted centre, for a camera to name. Inspector header: **Target Group**. Catalog type: `target_group`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Add Member, Object, Weight, Radius, Remove Member | `members` | array | At most 16 of {object: object ID, weight?: 0..100 default 1, radius?: 0..10000 world units default 1}, no object twice and not the group's own object. Each fixed tick in Play the group's object moves to the weighted centre of the members that are in the scene, enabled and weigh more than 0; with none it stays where it was. Name the group's object as a camera's target. The object must have no parent and no rigid_body, collider or character_controller. Its moved position is not saved into the scene. Lua TargetGroup:add, :remove and :members change the list for the Play session. | `[]` |

## Text

Draws text in a Game UI, optionally replaced by a translation in Play. Inspector header: **Text**. Catalog type: `ui_text`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Text | `text` | string | UTF-8 text, up to 16 KiB. Requires an enabled Rect Transform under a Canvas to draw. `{action:jump}` shows the key or button for that Input Action on the device in use; `\{action:jump\}` writes it. | `"Text"` |
| Localization Key | `key` | string | Localization key, up to 128 bytes. In Play, when a script has registered a string for this key in the current language with host.locale, that string is shown in place of text. Empty for none. | `""` |
| Font Size | `font_size` | number | 1..1024 reference pixels | `24` |
| Color | `color` | RGBA | Each channel 0..1 | `[1,1,1,1]` |
| Horizontal, Left, Center, Right, Language Start | `align_x` | enum | left, center, right or start. start is the side the shown language starts on: left, or right for a language that reads from right to left. | `"center"` |
| Vertical, Top, Center, Bottom | `align_y` | enum | top, center, bottom | `"center"` |
| Wrap | `wrap` | boolean | Wrap to the Rect Transform's width | `true` |
| Font, Default | `font` | string | Project path of one of the Game Fonts in Project Settings > Localization to draw with first, such as Assets/Fonts/Title.ttf. Empty uses the list in order. A character it lacks comes from the rest of the list, then the built-in font. A path not in the list draws with the default and warns once. | `""` |
| Rich Text | `rich_text` | boolean | Read tags in the text: `<b>`, `<i>`, `<color=red>` or `<color=#rrggbb>`, `<size=150%>`, each closed as `</b>`. `&lt;` `&gt;` `&amp;` write `<` `>` `&`. A mistake shows the text as typed and warns once. | `false` |
| Bold Font, Default (when Rich Text is on) | `bold_font` | string | Game Font for `<b>` runs, as font. Empty draws them in the Text's own font: no bolder weight. | `""` |
| Italic Font, Default (when Rich Text is on) | `italic_font` | string | Game Font for `<i>` runs, as font. Empty slants the Text's own font. | `""` |
| Fit Width | `fit_width` | boolean | The Rect Transform's width follows the measured text on one line plus fit_padding. In a Layout Group that stretches its children, the group's width wins. | `false` |
| Fit Height | `fit_height` | boolean | The Rect Transform's height follows the measured text plus fit_padding; with wrap on and fit_width off, the text wraps to the rectangle's width. | `false` |
| Padding X, Padding Y (when Fit Width or Fit Height is on) | `fit_padding` | vec2 | Reference units added on each side of a fitted axis: [left and right, top and bottom], 0..1000. | `[0,0]` |
| Size Parent (when Fit Width or Fit Height is on) | `fit_parent` | boolean | The parent's Rect Transform takes the fitted size too, so a button fits its label. Ignored under a Layout Group, and for any but the parent's first such child. | `false` |

## Tilemap

Draws a grid of tiles from a tile sheet, painted in the Scene view, with optional collision. Inspector header: **Tilemap**. Catalog type: `tilemap`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Texture | `texture` | ID or null | Tile sheet texture asset ID; null draws plain squares. | None |
| Columns | `columns` | integer | 1..256 tiles across the sheet | `1` |
| Rows | `rows` | integer | 1..256 tiles down the sheet | `1` |
| Cell Size | `cell_size` | number | 0.01..32 scene units per cell | `1.0` |
| Width | `width` | integer | 1..256 cells across | `16` |
| Height | `height` | integer | 1..256 cells up | `8` |
| Not a row. Painted with Paint Tiles and Erase Tiles from the Tile Palette. | `cells` | string | Base64 of width*height little-endian u16, row 0 at the bottom; 0 empty, n is sheet tile n-1 (left to right, top to bottom). Empty is all empty. Paint with one scene_components_edit paint_tiles edit {object_id, component_id, cells:[[x,y,tile],...] (up to 4096), fill:[x0,y0,x1,y1,tile]}, or flood:[x,y,tile] alone to set the cells joined side by side to (x,y) holding its tile (any tile of one rule tile counts as one), as the Tile Palette's Fill; tile 0 erases. With rule_tile:<name>, any non-zero tile paints that rule tile and neighbours re-pick. scene_components_inspect returns rows, bottom first; page with placements_offset. | `""` |
| Collision | `collision` | boolean | Painted cells block like Box Colliders 1 unit deep. | `false` |
| Layers, Layer Name, Order Offset, Collision, Add Layer, Remove Layer | `layers` | array | 1..8 {name:1..64 bytes, unique, cells?:as cells, order?:integer added to sorting_order, visible?:boolean (default true), collision?:boolean}, drawn first to last; a hidden layer neither draws nor takes paint. Omit for one layer named Layer 1 kept in the top-level cells and collision, which must then be absent. paint_tiles takes layer:<name>; without it, the first layer. | `[]` |
| One Way Tiles (when Collision is on) | `one_way_tiles` | array | Up to 64 distinct tile numbers, as in cells (1..columns*rows), whose cells are one-way platforms: bodies land on them from above and pass through from below and the sides. Needs collision on the cell's layer. | `[]` |
| Rule Tiles, Name, Top-Left Tile | `rule_tiles` | array | Up to 16 {name:1..64 bytes, unique, tile:the top-left tile number of a 4x4 block of the sheet}; blocks fit the sheet and do not overlap. A cell whose tile lies in a block belongs to that rule tile and shows the block piece its up/right/down/left neighbours of the same rule tile pick. Block rows top to bottom: a 3x3 patch of corners, edges and centre, a vertical strip in column 4, a horizontal strip in row 4, the single tile at the bottom right. Paint with paint_tiles rule_tile. | `[]` |
| Animated Tiles, Frames, Speed, Add Animated Tile, Add Frame | `animated_tiles` | array | Up to 32 {tile:tile number painted in cells (1..columns*rows), each listed once, frames:1..64 tile numbers shown in turn, fps:0.1..240}. Cells keep tile and all show frames[floor(game time*fps) mod len] in step; editing shows frames[0]. Collision, one_way_tiles, rule_tiles, Lua get_cell and saves see tile, never a frame. A rule tile piece listed here animates. | `[]` |
| Sorting Layer | `sorting_layer` | integer | Sorting Layer ID, as sprite_renderer | `0` |
| Sorting Order | `sorting_order` | integer | -32768..32767, as sprite_renderer | `0` |
| Lit | `lit` | boolean | As sprite_renderer: light_2d components light every layer of it. | `false` |
| Color | `color` | RGBA | Multiplies the texture. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |

## Timeline

Plays keyed motion, events, sounds, camera cuts, Animator states, model clips, screen fades, particle effects and other Timelines over time, with no script. Inspector header: **Timeline**. Catalog type: `timeline`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Duration | `duration` | number | Length in seconds. 0.01..3600. | `5` |
| Speed | `speed` | number | Seconds of timeline per second of game time. 0..100. | `1` |
| Play On Start | `play_on_start` | boolean | Start playing when Play starts. | `true` |
| Loop | `looping` | boolean | Wrap to the start at the end instead of holding the last pose. | `false` |
| Add Track, Track Target, Time, Ease | `tracks` | array | At most 64 of {target: object ID, keys: [...]}, one per target. 1..256 keys in rising time within the duration: {time, translation:[x,y,z] default 0, rotation:[x,y,z] Euler radians default 0, scale:[x,y,z] default 1, ease: linear (default), smooth, ease_in, ease_out, step or curve, shaping the stretch to the next key, curve: [x1, y1, x2, y2] only with ease curve: a cubic Bezier's handles from (0,0) to (1,1) as in CSS, x in 0..1, y in -1..2 to overshoot or anticipate}. Values between keys are interpolated per component. Plays without a script; scripts use the Timeline handle. | `[]` |
| Events, Add Event, Event Name, Event Time, Event Value | `events` | array | At most 64 of {time: seconds within the duration, name: 1..128 bytes, value?: a finite number or text of 0..128 bytes}. When playback reaches one, scripts on this object get on_animation_event with the name and the value (nil when absent). | `[]` |
| Activation, Object, Start, End | `activations` | array | At most 64 of {target: object ID, start, end: seconds, 0 <= start < end <= duration}. While the timeline plays, the target is switched on when any of its ranges holds the time (start <= t < end) and off otherwise. Not the Timeline's own object or a parent of it. Scripts on the target get on_enable and on_disable. | `[]` |
| Audio, Audio Source, Time, Volume, Trim, Length, Clip In, Fade In, Fade Out | `audio` | array | At most 64 of {time: seconds within the duration, source: Audio Source component ID, volume: 0..1 default 1, length?, offset?, fade_in?, fade_out?: seconds}. Without length, plays the source as a one-shot when playback reaches the time, once per pass; a seek skips it. With length (0.01.., ending within the duration) it is a clip: it sounds from time for length seconds, offset seconds into the sound, rising over fade_in and falling over the last fade_out (fades fit within length); pause, stop and seek reach it, and a seek into it starts it at that point. A disabled source is skipped. | `[]` |
| Camera Cuts, Camera, Time, Blend | `camera_cuts` | array | At most 64 of {time: seconds within the duration, camera: Camera component ID, blend: seconds default 0}. Makes the camera the active gameplay camera when playback reaches the time, blending over blend seconds (0 cuts); a seek skips it. A disabled camera is skipped. | `[]` |
| Animations, Animator, State, Time, Cross-Fade | `animations` | array | At most 64 of {time: seconds within the duration, animator: ID of an Animator component with a state machine, state: one of its state names, crossfade: seconds 0..10 default 0}. Starts the state from its beginning when playback reaches the time, cross-fading from the current state; once per pass, a seek skips it. Two for one Animator in one tick: the later wins. A disabled Animator or a state it does not have is skipped; a script's Animator:play in the same tick wins. | `[]` |
| Clips, Animator, Clip, Time, Length, Clip In, Speed | `clips` | array | At most 64 of {time, length: seconds, length 0.01.. ending within the duration, animator: Animator component ID, clip: asset ID of one of its model's clips, offset: seconds into the clip default 0, speed: 0.01..10 default 1}. Poses the Animator's bones with the clip from time for length seconds, repeating past the clip's end; no state machine needed. Overlapping clips on one Animator: the later start shows. Paused or stopped inside, the pose holds; after it the Animator carries on. With Root Motion the clip's travel moves the object. A clip the model lacks shows nothing. Omitted when empty. | `[]` |
| Property Tracks, Component, Field, Add Property Track | `property_tracks` | array | At most 64 of {target: object ID, component: ID of a component on it, field: catalog field name (a.b for a nested one), keys: [{time, value, ease, curve}]}, one per component and field; 1..256 keys in rising time within the duration. value is a number, a boolean, or [r,g,b] / [r,g,b,a] channels as the field stores them; ease is linear (default), smooth, ease_in, ease_out, step or curve, shaping the stretch to the next key; curve needs curve: [x1, y1, x2, y2], a cubic Bezier's handles from (0,0) to (1,1) as in CSS, x in 0..1, y in -1..2 to overshoot or anticipate, written only with ease curve. Booleans and integers step. Values are held to the field's range. While the timeline plays, each tick writes the value as a script's setter does, before scripts run, so a script writing the same field wins. Keyable fields: light.color, light.enabled, light.intensity, light.kind.range, light.kind.outer_degrees, light.kind.shape.width, light.kind.shape.height, light.kind.shape.radius, light.light_shafts, lens_flare.enabled, lens_flare.intensity, light_2d.color, light_2d.enabled, light_2d.intensity, light_2d.outer_radius, mesh_renderer.enabled, mesh_renderer.tint, audio_source.doppler, audio_source.looping, audio_source.occlusion, audio_source.pitch, audio_source.volume, ui_image.color, ui_image.fill, ui_text.color, ui_text.rich_text, camera.enabled, camera.priority, camera.view.vertical_fov_degrees, camera.view.clip.near, camera.view.clip.far, camera.view.vertical_size, camera.view.path.position, sprite_renderer.frame, trail_renderer.emitting, ui_button.interactable, ui_slider.interactable, ui_slider.value, ui_toggle.interactable, ui_toggle.is_on, ui_input_field.interactable, ui_dropdown.interactable, ui_rect.clip_children, ui_rect.opacity, ui_rect.position.x, ui_rect.position.y, ui_rect.size.x, ui_rect.size.y, nav_agent.speed, nav_area.blocked, nav_area.cost, nav_area.enabled, nav_obstacle.enabled, timeline.speed, animation_player.speed, animator.enabled, two_bone_ik.weight, look_at.weight. A track whose object, component or field is missing does nothing. Omitted when empty. | `[]` |
| Fades, Add Fade, Direction, Start, End, Color, Ease | `fades` | array | At most 64 of {start, end: seconds, 0 <= start < end <= duration, direction: out (default) or in, color: [r,g,b] 0..1 default black, ease: linear (default), smooth, ease_in, ease_out or step}. Fades the whole game picture, Game UI included, to color (out) or back (in); after an out the color holds until the next in. Follows the playhead; a stop clears it. Of several Timelines the strongest fade shows. Omitted when empty. | `[]` |
| Effects, Add Effect, Particle System, Start, Set End, End | `effects` | array | At most 64 of {system: Particle System component ID, start, end?: seconds, 0 <= start < end <= duration, end defaulting to the duration}. Playing into start plays the system from empty; passing end stops emitting and the particles live out. A loop or a seek before start empties it. Omitted when empty. | `[]` |
| Timelines, Add Timeline, Timeline, Start, Set End, End | `timelines` | array | At most 64 of {timeline: another Timeline component ID, start, end?: seconds within the duration}. From start the other Timeline's time is (time - start) x its speed, until end, its own end or this one's; pause and seek carry through. It fires its own events, sounds and cuts; its play_on_start is ignored. Refused when it plays this one back, directly or through others. Omitted when empty. | `[]` |
| Timeline File, Save as Timeline File (when playing a Timeline file) | `sequence` | string | Asset ID of a Timeline file (.timeline.json) to play in place of this Timeline's own lists, which must then be empty; its duration comes from the file. Omit or empty for none. | `""` |
| Slots (when playing a Timeline file) | `bindings` | object | For a Timeline file: {slot name: object ID in this scene}. A slot's tracks move its object; its sound, camera and Animator entries use the first such component there; its property tracks the first component of their kind. An unbound slot is skipped with one Console warning. A slot with activations cannot bind this Timeline's object or a parent of it. Omit when empty. | `{}` |

## Toggle

Is a checkbox a player turns on and off, alone or as one choice of a group. Inspector header: **Toggle**. Catalog type: `ui_toggle`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Interactable | `interactable` | boolean | Requires a Rect Transform on the same object under a Canvas. The same-object Image is the box. | `true` |
| Is On | `is_on` | boolean | Whether it starts on. Scripts read and set it; on_value_changed runs when a player changes it. | `false` |
| Group | `group` | string | Toggles in the scene with the same group name are one choice, like radio buttons: a player turning one on turns the others off, and the one that is on cannot be turned off. Empty for none; at most 64 bytes, no spaces at the ends. Start exactly one of a group on. | `""` |
| Check Color | `check_color` | RGBA | Color of the check mark shown while on. Channels 0..1. | Long; see `topic:components` |
| Normal Tint | `normal` | RGBA | Multiplies the toggle and its descendants. Channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| Highlighted Tint | `highlighted` | RGBA | Tint when hovered or focused. Channels 0..1. | Long; see `topic:components` |
| Pressed Tint | `pressed` | RGBA | Tint while held. Channels 0..1. | Long; see `topic:components` |
| Disabled Tint | `disabled` | RGBA | Tint when Interactable is off. Channels 0..1. | Long; see `topic:components` |

## Trail Renderer

Leaves a ribbon behind a moving object that fades and narrows over its Time. Inspector header: **Trail Renderer**. Catalog type: `trail_renderer`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Time | `time` | number | 0.05..30 seconds a point stays on the trail. In Play the object leaves a camera-facing ribbon through where it was over that time; when it stops, the trail shortens to nothing. Not drawn while editing. | `1.0` |
| Start Width | `start_width` | number | 0..1000 scene units at the object; the width follows the point's age to end_width. | `0.5` |
| End Width | `end_width` | number | 0..1000 scene units at the tail. | `0.0` |
| Start Color | `start_color` | RGBA | Colour at the object, alpha included; channels 0..1. | `[1.0,1.0,1.0,1.0]` |
| End Color | `end_color` | RGBA | Colour at the tail; channels 0..1. Alpha 0 fades the trail out. | `[1.0,1.0,1.0,0.0]` |
| Width Curve, Width Multiplier, Preset, Key Time, Key Value, Ease | `width_curve` | object or null | {keys:[{time,value,ease}]}: 1..64 keys as particle_system size_curve, times 0..1 from the object to the tail, values 0..1000 that multiply start_width. Replaces end_width. null or omitted is off. | None |
| Use Gradient, Gradient, Add Color Stop, Add Alpha Stop, Location, Color, Alpha | `gradient` | object or null | {colors:[{time,color:[r,g,b]}],alphas:[{time,alpha}]}: 2..8 of each, strictly increasing times 0..1 from the object to the tail, channels 0..1; colors omitted is white, alphas omitted is opaque. Replaces start_color and end_color. null or omitted is off. | None |
| End Cap, Flat, Round | `end_cap` | enum | flat cuts the ribbon straight at its ends; round adds a half circle past each, as wide as the ribbon there. | `"flat"` |
| Texture | `texture` | ID or null | Base Color texture asset ID shown along the ribbon, its height across it. The colours or the gradient multiply it, and its alpha replaces the soft edges. null is plain colour. | None |
| Texture Mode, Stretch, Tile (when a texture is chosen) | `texture_mode` | enum | stretch shows the texture once from the object to the tail; tile repeats it every tile_length. | `"stretch"` |
| Tile Length (when a texture is chosen and Texture Mode is Tile) | `tile_length` | number | 0.001..10000 scene units one copy covers, for tile. | `1.0` |
| Scroll (when a texture is chosen) | `scroll` | number | -1000..1000 lengths of the texture a second it moves from the object towards the tail, on game time in Play. | `0.0` |
| Blend, Alpha, Additive | `blend` | enum | alpha or additive, as particle_system. | `"alpha"` |
| Emitting | `emitting` | boolean | Add new points while the object moves. Lua TrailRenderer:set_emitting changes it in Play and clear() empties the trail. | `true` |

## Two Bone IK

Bends a bone's parent and grandparent so the bone reaches a target in Play. Inspector header: **Two Bone IK**. Catalog type: `two_bone_ik`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Target | `target` | ID or null | Object the end bone reaches for: this object (a hand or foot) is the end, its parent the middle bone (forearm, shin) and its grandparent the upper bone. Solved in Play after animation, root motion, scripts and Nav Agents. Not one of the three bones; null does nothing. Scripts cannot move the three bones while it is on. | None |
| Pole | `pole` | ID or null | Object the middle joint (elbow, knee) bends toward; null keeps the bend of the animated pose. Not one of the three bones. | None |
| Weight | `weight` | number | 0..1: 0 keeps the animated pose, 1 reaches the target. Lua TwoBoneIk.weight reads and writes it. | `1.0` |
| Match Rotation | `match_rotation` | boolean | The end bone also takes the target's world rotation. With stick_to_ground it tilts to the ground's slope instead. | `false` |
| Stick to Ground, Reach Up, Reach Down, Lifted Above, Hips | `stick_to_ground` | object or null | Place the end bone (a foot) on the ground under its animated position instead of on target, which it then ignores. {reach_up, reach_down, lifted_above, hips}, each optional. Each tick a ray from reach_up metres above the character's own ground under the foot (the height of the character's origin: the highest object above the chain with an Animator, Character Controller or Rigid Body, else the topmost) goes down to reach_down below it, ignoring the character's own colliders and sensors; the foot moves up or down by the height of what it meets. reach_up, reach_down: 0..100 m, default 0.5. lifted_above: 0..100 m, default 0.25; a foot the animation holds higher than this above the origin swings free. hips: ID or null, a bone above the chain lowered by the larger drop of the feet naming it before the legs bend. No ground in reach, or no physics in the scene, leaves the animated foot. null or omitted is off. | None |

## Vehicle

Turns a Dynamic Rigid Body into a car on ray-cast wheels with springs. Inspector header: **Vehicle**. Catalog type: `vehicle`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Max Engine Force | `max_engine_force` | number | 0..1e9 newtons at full throttle, shared between the wheels that drive. Needs a Dynamic rigid_body on the same object; its forward is the object's -Z. Lua Vehicle.throttle (-1..1, negative reverses), brake (0..1) and steer (-1..1, positive right) drive it. Without an engine, top speed comes from the rigid_body's linear_damping. Unused while engine is set. | `6000.0` |
| Max Brake Force | `max_brake_force` | number | 0..1e9 newtons at full brake, shared between all wheels. Braking wins over throttle on a wheel. | `12000.0` |
| Max Steer | `max_steer_degrees` | number | 0..89 degrees the steering wheels turn at full lock. | `30.0` |
| Add Wheel, Object, Position, Radius, Rest Length, Stiffness, Damping, Grip, Steers, Drives | `wheels` | array | 1..8 wheels {object, position, radius, rest_length, stiffness, damping, grip, steers, drives}. object: ID or null, a child of this object shown as the wheel; in Play it rides the suspension, steers and spins, and scripts cannot move it; it and its children hold no rigid_body or blocker collider. position: [x,y,z] top of the suspension in this object's space, default [0,0,0]. radius: 0.001..1000 m, default 0.35. rest_length: 0..1000 m from position down to the wheel centre at rest, default 0.3. stiffness: spring N/m, default 35000. damping: N*s/m, default 4500. grip: 0..1000 share of the load the tyre can push with before sliding, default 1.5. steers, drives: booleans, default false. The default is four wheels: front pair steers, rear pair drives. | Long; see `topic:components` |
| Engine, Idle RPM, Max RPM, Torque Curve, Add Gear, Remove Gear, Reverse Ratio, Final Drive, Shift Up RPM, Shift Down RPM, Shift Time | `engine` | object or null | A torque curve and gearbox in place of max_engine_force; {} is the default engine, which the Inspector's Add Component starts with. Fields, each optional: idle_rpm (default 1000) and max_rpm (default 6000), 0..100000 with idle below max; the revs follow the driving wheels through the gear, held between them, and the engine stops pushing at max_rpm. torque_curve: {keys:[{time,value,ease}]}, N*m (value) at rpm (time), 1..64 keys, rpm 0..100000, torque 0..1e9; default {"keys":[{"time":1000.0,"value":170.0},{"time":4000.0,"value":200.0},{"time":6000.0,"value":170.0}]}. gears: 1..8 forward ratios, each 0.01..100, default [3.5, 2.2, 1.5, 1.1, 0.9]. reverse_ratio: 0.01..100, default 3.2. final_drive: 0.01..100, default 3. Wheel force is torque times gear ratio times final_drive over the radius, shared between driving wheels. Automatic shifting moves up at shift_up_rpm (idle..max, default 5200) and down at shift_down_rpm (idle..below up, default 2500), pausing shift_time seconds (0..10, default 0.25) with no drive after each change; negative throttle near rest selects reverse, and throttle against the gear brakes. Lua reads Vehicle.rpm and gear, sets handbrake and automatic, and calls Vehicle:shift(gear). null or omitted is off. | None |

## Water

Draws a lit, see-through water surface with waves that can float bodies. Inspector header: **Water**. Catalog type: `water`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Size X, Size Z | `size` | number[2] | Width along X and depth along Z in scene units, each above 0 and at most 100000, before the object's scale. A lit, see-through surface over the object's XZ plane that its waves move; one per object, not beside a mesh_renderer or sprite_renderer. Waves show in the Surface HDR display only. | `[20.0,20.0]` |
| Color | `color` | RGB | Colour of shallow water, linear 0..1. | Long; see `topic:components` |
| Deep Color | `deep_color` | RGB | Colour where the ground is far below; troughs lean toward it. Linear 0..1. | Long; see `topic:components` |
| Clarity | `clarity` | number | 0.05..100 metres of depth at which the colour reaches deep_color. | `2.0` |
| Shore Fade | `shore_fade` | number | 0..10 metres of depth over which the edge fades in where it meets the ground; 0 is a hard edge. | `0.30000001192092896` |
| Opacity | `opacity` | number | 0..1; 1 hides what is below. | `0.800000011920929` |
| Smoothness | `smoothness` | number | 0..1; higher gives a sharper sun glint and a clearer sky reflection. | `0.8999999761581421` |
| Wave Height | `wave_height` | number | 0..100 scene units the waves rise and fall; 0 is calm. Scripts read the same waves with Water:height_at(x, z). | `0.15000000596046448` |
| Wave Length | `wave_length` | number | 0.1..10000 scene units, crest to crest of the longest of three waves. | `4.0` |
| Wave Speed | `wave_speed` | number | 0..1000 scene units per second. Waves move with the Play clock. | `1.0` |
| Direction | `direction` | number | -360..360 degrees the waves travel: 0 is +X, 90 is +Z. | `0.0` |
| Foam | `foam` | number | 0..10 metres of depth the foam line covers where the water meets the ground and around anything standing in it; 0 is none. The Inspector's Add Component starts at 0.15. | `0.0` |
| Foam Color | `foam_color` | RGB | Colour of the shore foam and whitecaps, linear 0..1. | `[1.0,1.0,1.0]` |
| Whitecaps | `whitecaps` | number | 0..1, the top fraction of each wave's rise that foams; 0 is none, 0.3 caps the tallest crests. | `0.0` |
| Buoyancy | `buoyancy` | number | 0..10. Lifts Dynamic rigid bodies whose centre is over the surface, on nine points, so they tilt with the waves and right themselves: 1 floats any body half submerged, below 0.5 sinks slowly, 0 is off. The Inspector's Add Component starts at 1. | `0.0` |
| Drag | `drag` | number | 0..20 per second. Slows the speed and spin of bodies in the water so they settle. | `1.0` |
| Depth | `depth` | number | 0.01..100000 metres of water below the surface, before the object's scale. A point lower than this is not under water: Water:contains(x, y, z) and underwater stop there. Buoyancy does not read it. | `10.0` |
| Underwater | `underwater` | boolean | A camera under the waves, inside size and above depth sees the view fade to underwater_color with distance, a line where the surface cuts the view, and the surface from beneath. Surface HDR and perspective cameras only. The Inspector's Add Component starts with it on. | `false` |
| Fog Color | `underwater_color` | RGB | What the view fades to under water, linear 0..1. Like fog it is not lit, so pick a darker one for the night. | Long; see `topic:components` |
| Visibility | `underwater_visibility` | number | 0.1..10000 metres of water through which 5% of the view is left. | `15.0` |
| Distortion | `underwater_distortion` | number | 0..1, how much the view bends at the waterline and wavers under water; 0 is still. | `0.30000001192092896` |

## Wind Zone

Blows through the whole scene, a box or a sphere: a fan, a draught or a blast. Moves foliage, particles and Dynamic Rigid Bodies that take wind. Inspector header: **Wind Zone**. Catalog type: `wind_zone`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Shape, Whole Scene, Box, Sphere | `shape` | enum | scene (everywhere), box or sphere, at the object's position, turning and scaling with it. Adds to the scene's wind for foliage with a wind_response, particle_system with wind and Dynamic rigid_body with wind. Overlapping zones add. Lua host.wind.at(position) reads the sum. | `"box"` |
| Size (when Shape is Box) | `size` | number[3] | Box width, height and depth, each above 0 and at most 10000. | `[4.0,4.0,4.0]` |
| Radius (when Shape is Sphere) | `radius` | number | Of the sphere, above 0 and at most 10000. | `2.0` |
| Outward | `outward` | boolean | false: along the object's forward, -Z. true: away from its middle. | `false` |
| Strength | `strength` | number | 0..10, as the scene's wind strength: 1 leans a plant a metre for each metre of its height, the most zones lean one, and speeds a body or particle with wind 1 up by 10 units per second squared. | `0.5` |
| Gusts | `gusts` | number | 0..1: how much of the strength is gone between two gusts. 0 is steady. | `0.25` |
| Gust Speed | `speed` | number | 0..10 gusts per second. Gusts travel with the wind, 8 units apart. | `1.0` |
| Falloff (when Shape is Box or Sphere) | `falloff` | number | 0..1. The wind fades from full at the middle to 1 - falloff at the edge; the whole scene has no edge. | `0.5` |

## World Part

Brings a scene into Play while the camera, or a chosen object, is near its box, and takes it away when far. Inspector header: **World Part**. Catalog type: `world_part`.

| Inspector | Field | Type | Range | Default |
| --- | --- | --- | --- | --- |
| Scene File, Open Beside | `scene` | string or null | File name of a saved scene in the project folder. During Play its objects stand under this object while the camera is near, as host.load_additive places them; null places nothing. Many World Parts may name one scene. The scene may hold no Application script and no net_sync. | None |
| Center | `center` | number[3] | Centre of the box around the part in the object's own space, each axis within 20000. | `[0.0,0.0,0.0]` |
| Size | `size` | number[3] | Box width, height and depth, each above 0 and at most 20000. | `[100.0,100.0,100.0]` |
| Load Distance | `load_distance` | number | 0..20000 world units from the box. Within it the part is made ready beside the game and placed 60 fixed ticks later, all of it in one tick; at the start of Play, or with the camera inside the box, at once. | `100.0` |
| Unload Distance | `unload_distance` | number | Above load_distance, at most 20000. Beyond it the part's objects are taken away, wherever scripts moved them, but for those host.keep or a keep_across_scenes keeps. When it comes back it starts as its scene file has it, but for the objects of the last host.save.objects or host.save.restore. | `150.0` |
| Measure From | `from` | object ID or null | The object the distance is measured from, for example the player. null: the active camera. Each game of a network session measures from its own, so the host does not place a part that only a client is near; keep the ground of synced objects in the scene itself. Split screen counts one camera. | None |
