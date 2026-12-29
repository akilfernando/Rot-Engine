//! Scene-owned opaque materials; authoring and asset authority stay with the editor.
use serde_json::{json, Map, Value};

const TOOLS: &[(&str, &str, &[&str])] = &[
    (
        "material_inspect",
        "Read a bounded page of scene-owned opaque material definitions including response, imported maps and camera render texture, shared-user counts and separate texture-role/readiness/UV diagnostics, plus authored scene display/exposure. Only legacy scenes include separately labeled last-prepared viewport feedback, which may be stale. If a human material edit is pending, pending_material reports its intent, object_id, any known material_id or source_material_id, and affected_object_count. Listed materials show committed settings. Reports scene session/revision and asset_revision (string0 without a catalog); no image bytes, source bodies or filesystem access. Optional canonical-string offset and limit1..16; default limit16.",
        &[],
    ),
    (
        "scene_material_set",
        "Create or replace an opaque PBR material. Edits share across users; assign_object_id assigns to one object (component_id disambiguates). Imported maps require ready assets. For a named Camera output, set base_color_render_texture and pass null for base_color_texture. Textured meshes need complete UVs. Pass material, or overrides for a material instance file (material_inspect shows instance.parent): parent plus overrides creates a new instance file beside that parent material file.",
        &["material_id"],
    ),
    (
        "scene_material_assign",
        "Assign a scene-owned material to one object, or null to clear its assignment. Retains object tint; imported maps require ready content, and textured meshes need complete UVs. In v23, component_id selects an exact Mesh Renderer. Requires inspected scene and asset identities and clean human drafts. Unsaved, one shared Undo entry. Source imports/refresh remain outside scene Undo.",
        &["object_id", "material_id"],
    ),
    (
        "scene_material_copy",
        "Copy one material into a fresh scene-owned ID. In v23, assign_object_id and component_id are both required and the exact Mesh Renderer must use source_id. Copies and assigns in one Undo. Requires current scene and asset guards.",
        &["source_id", "new_material_id"],
    ),
];

pub fn supported(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.0 == name)
}

fn fields(name: &str) -> Option<Vec<&'static str>> {
    let mut required = TOOLS.iter().find(|tool| tool.0 == name)?.2.to_vec();
    if name != "material_inspect" {
        required.extend([
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
        ]);
    }
    Some(required)
}

fn optional(name: &str) -> &'static [&'static str] {
    match name {
        "material_inspect" => &["offset", "limit", "graph_material_id", "graph_node_id"],
        "scene_material_set" => &[
            "material",
            "overrides",
            "parent",
            "assign_object_id",
            "component_id",
        ],
        "scene_material_assign" => &["component_id"],
        "scene_material_copy" => &["name", "assign_object_id", "component_id"],
        _ => &[],
    }
}

fn id_schema(nullable: bool) -> Value {
    let mut shape = json!({
        "type":"string", "minLength":1, "maxLength":128,
        "pattern":"^[A-Za-z0-9_.-]+$"
    });
    if nullable {
        shape["type"] = json!(["string", "null"]);
    }
    shape
}

fn name_schema() -> Value {
    json!({
        "type":["string","null"], "minLength":1, "maxLength":128,
        "description":"Optional display name: null or1..128 UTF-8 bytes, without surrounding whitespace or control characters."
    })
}

fn response_schema() -> Value {
    json!({"description":"Optional whole response value. Omission selects Legacy Diffuse. Dielectric uses perceptual roughness from 0.08 to 1, with 0.5 as a starting point. Unlit uses base color without material lighting.",
    "oneOf":[
        super::object_schema(json!({"type":{"const":"legacy_diffuse"}}), vec!["type"]),
        super::object_schema(json!({"type":{"const":"unlit"}}), vec!["type"]),
        super::object_schema(json!({"type":{"const":"dielectric"},
            "roughness":{"type":"number","minimum":0.08,"maximum":1,
                "description":"Finite perceptual roughness from 0.08 (polished) to 1 (matte). Required for dielectric."}}), vec!["type","roughness"])
    ]})
}

fn graph_schema() -> Value {
    let position = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}});
    let input = id_schema(true);
    let kind = |name, ports: &[&str]| {
        let mut fields = json!({"type":{"const":name}});
        for port in ports {
            fields[*port] = input.clone();
        }
        super::object_schema(fields, vec!["type"])
    };
    let value = json!({"type":"number"});
    // A node with one Float input and required number fields.
    let fielded = |name, fields: &[(&str, &str)]| {
        let mut shape = json!({"type":{"const":name},"value":input.clone()});
        let mut required = vec!["type"];
        for &(field, description) in fields {
            shape[field] = json!({"type":"number","description":description});
            required.push(field);
        }
        super::object_schema(shape, required)
    };
    // A noise node: Float U and V, the mesh UV where unconnected.
    let noise = |name| {
        super::object_schema(
            json!({
                "type":{"const":name},"u":input.clone(),"v":input.clone(),
                "scale":{"type":"number","description":"Features across one unit of U or V. Default 8."}
            }),
            vec!["type"],
        )
    };
    let node = super::object_schema(
        json!({
            "id":id_schema(false),"position":position,"kind":{"oneOf":[
                kind("uv_u", &[]),kind("uv_v", &[]),kind("time", &[]),kind("base_color", &[]),
                super::object_schema(json!({
                    "type":{"const":"float"},"value":value,
                    "parameter":{"type":["string","null"],
                        "description":"Expose this Float under an optional shader parameter name. value seeds it when no override exists. A graph exposes at most 4 Float and Color parameters, one slot each."}
                }),vec!["type","value"]),
                super::object_schema(json!({
                    "type":{"const":"color"},
                    "value":{"type":"array","minItems":3,"maxItems":3,"items":value,
                        "description":"Linear red, green and blue channels."},
                    "parameter":{"type":["string","null"],
                        "description":"Expose this Color under an optional shader parameter name, set as [r,g,b] in shader_parameters. value seeds it."}
                }),vec!["type","value"]),
                kind("world_x", &[]),kind("world_y", &[]),kind("world_z", &[]),
                kind("add", &["a","b"]),kind("subtract", &["a","b"]),
                kind("multiply", &["a","b"]),kind("divide", &["a","b"]),
                kind("one_minus", &["value"]),kind("fract", &["value"]),kind("sine", &["value"]),
                fielded("power", &[("exponent", "Above 0. A negative value is read as 0.")]),
                fielded("clamp", &[("min", "Lowest result; not above max."), ("max", "Highest result.")]),
                fielded("smoothstep", &[("edge0", "Where the result is 0."), ("edge1", "Where the result is 1; differs from edge0, and below it fades out.")]),
                super::object_schema(json!({
                    "type":{"const":"shared_value"},
                    "name":{"type":"string","description":"A Shader Value of the project."},
                    "value_type":{"enum":["float","color"],"description":"float reads a Number; color reads a Color or a Vector 3."}
                }),vec!["type","name","value_type"]),
                super::object_schema(json!({
                    "type":{"const":"switch"},
                    "name":{"type":"string","description":"The switch each material sets in shader_switches. Nodes with one name are one switch; at most 4 names."},
                    "default":{"type":"boolean","description":"Used by a material that does not set it."},
                    "on":input.clone(),"off":input.clone()
                }),vec!["type","name","default"]),
                kind("step", &["edge","value"]),kind("mix", &["a","b","weight"]),
                kind("output", &["color","emission","roughness","metallic","normal","opacity","vertex_offset","coat"]),
                super::object_schema(json!({
                    "type":{"const":"fresnel"},"power":input.clone(),
                    "default_power":{"type":"number","exclusiveMinimum":0,
                        "description":"The Power used while power is unconnected; above 0. Default 5."}
                }),vec!["type"]),
                noise("gradient_noise"),noise("voronoi"),
                super::object_schema(json!({
                    "type":{"const":"normal_from_height"},"height":input.clone(),"strength":input.clone(),
                    "default_strength":{"type":"number",
                        "description":"The Strength used while strength is unconnected. Default 1."}
                }),vec!["type"]),
                super::object_schema(json!({
                    "type":{"const":"sample_texture"},"slot":{"enum":["a","b"]},
                    "channel":{"enum":["color","r","g","b","a"]},"u":input.clone(),"v":input.clone()
                }),vec!["type","slot","channel"]),
                super::object_schema(json!({
                    "type":{"const":"function"},
                    "function":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                        "description":"A Material Function file's ID from project_material_function_inspect."},
                    "inputs":{"type":"object","maxProperties":rot_scene::MAX_MATERIAL_FUNCTION_INPUTS,
                        "additionalProperties":input.clone(),
                        "description":"The file's input names, each mapped to the node ID it reads."},
                    "digest":{"type":"string","description":"Filled in by the editor; omit."},
                    "body":{"type":"object","description":"Filled in by the editor; omit."}
                }),vec!["type","function"])
            ]}
        }),
        vec!["id", "position", "kind"],
    );
    let mut graph = super::object_schema(
        json!({
            "nodes":{"type":"array","minItems":1,"maxItems":rot_scene::MAX_MATERIAL_GRAPH_NODES,"items":node}
        }),
        vec!["nodes"],
    );
    graph["type"] = json!(["object", "null"]);
    graph["description"] = json!("Node IDs in input fields connect that node's output. Add, Subtract, Multiply, Divide, One Minus, Clamp and Switch take two Floats or two Colors and output the same type; Divide by 0 gives 0. Fract, Sine (in turns: 1 is a full cycle, result -1..1), Power, Smoothstep, Step and Mix weight take Float. world_x/y/z output the world position in metres; time is seconds of Play. Mix A/B and Output color, emission and normal take Color; Output roughness, metallic and opacity take Float. Output color is required; an omitted emission, roughness, metallic, normal or opacity keeps the material's own value. Output normal is a tangent-space normal 0..1 per axis as a normal map texel (x toward +U, y toward V 0, 0.5,0.5,1 is flat) applied with the mesh tangent; its chain cannot use base_color. opacity fades alpha_mode blend and, with alpha_mode mask, cuts holes where it is below alpha_cutoff, in the surface and its shadow; opaque ignores it. Optional Output vertex_offset takes a Color read as X, Y, Z metres each vertex moves in world space (each axis held within 1 m; the shadow moves too); its chain cannot use base_color, sample_texture, fresnel or normal_from_height. Optional Output coat takes a Float, the clear coat's strength 0..1. fresnel outputs a Float: 0 facing the camera, 1 edge-on, raised to its Float power input (default_power when unconnected). sample_texture reads shader_textures slot a (texture_a) or b; channel color is a Color, r/g/b/a a Float; unconnected u/v use the mesh UV. gradient_noise (smooth, 0..1) and voronoi (distance to the nearest scattered point, 0..1) output a Float at (u, v) times scale; unconnected u/v use the mesh UV. normal_from_height outputs the normal Color for Output normal from the slopes of its Float height, read again a small step along +U and +V, times strength (default_strength when unconnected); its height cannot use another normal_from_height. shared_value outputs a project Shader Value (project_shader_values_set). switch outputs on or off by the material's shader_switches; what only the other input reads is not compiled. function places a Material Function file by ID: its inputs map each of the file's input names to a node, its output is the file's output type, and the editor fills in its stored copy. One connected Output is required. Omitted keeps the graph, null clears it. A graph replaces WGSL; to replace a graph with WGSL pass a null graph and surface_shader source together.");
    graph
}

fn shape(tool: &str, field: &str) -> Value {
    match field {
        "expected_revision" | "expected_asset_revision" | "offset" | "limit" => {
            let mut schema = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20,"description":"Canonical decimal u64 string."});
            if field == "limit" {
                schema["enum"] = json!([
                    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14",
                    "15", "16"
                ]);
            }
            schema
        }
        "expected_session_token" => {
            json!({"type":"string","minLength":1,"maxLength":256,"description":"Inspected scene session token; at most256 UTF-8 bytes."})
        }
        "name" if tool == "scene_material_copy" => {
            let mut schema = name_schema();
            schema["description"] = json!("Omitted or null uses a unique Copy name in v23 and preserves the source name in legacy. A replacement uses 1..128 UTF-8 bytes without surrounding whitespace or control characters.");
            schema
        }
        "name" => name_schema(),
        "graph_material_id" => {
            let mut shape = id_schema(false);
            shape["description"] = json!("Read authored nodes of one material graph. offset and limit then page nodes instead of materials.");
            shape
        }
        "graph_node_id" => {
            let mut shape = id_schema(false);
            shape["description"] = json!("With graph_material_id: node_range gives this node's min and max per channel over the Node Preview square (UV 0..1, time 0).");
            shape
        }
        "material" => {
            let mut shape = super::object_schema(
                json!({
                    "name":name_schema(),
                    "tint":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":0,"maximum":1},"description":"Linear RGB tint."},
                    "uv_tiling":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}},
                    "uv_offset":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}},
                    "double_sided":{"type":"boolean"},
                    "opacity":{"type":"number","minimum":0,"maximum":1},
                    "alpha_mode":{"enum":["opaque","mask","blend"]},
                    "alpha_cutoff":{"type":"number","minimum":0,"maximum":1},
                    "emission_color":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":0,"maximum":1}},
                    "emission_intensity":{"type":"number","minimum":0,"maximum":1000},
                    "metallic":{"type":"number","minimum":0,"maximum":1},
                    "normal_scale":{"type":"number","minimum":0,"maximum":2},
                    "occlusion_strength":{"type":"number","minimum":0,"maximum":1},
                    "base_color_texture":id_schema(true),
                    "base_color_render_texture":id_schema(true),
                    "roughness_texture":id_schema(true),
                    "metallic_texture":id_schema(true),
                    "normal_texture":id_schema(true),
                    "emissive_texture":id_schema(true),
                    "occlusion_texture":id_schema(true),
                    "terrain_layers":{"type":["array","null"],"maxItems":3,"items":id_schema(false),"description":"Up to three Base Color texture IDs a terrain paints over this material's Base Color map (layer 0) with terrain_sculpt mode paint. Omitted keeps them, null or [] clears."},
                    "terrain_layer_tiling":{"type":["array","null"],"maxItems":3,"items":{"type":"number","minimum":0.05,"maximum":64},"description":"Per terrain layer, how many times its texture repeats for each repeat of uv_tiling: entry i is layer i + 1, missing entries are 1; below 1 the texture reads larger. No more entries than terrain_layers. The Base Color layer keeps uv_tiling. Omitted keeps them, null or [] resets to 1."},
                    "shader_textures":{"type":["array","null"],"maxItems":2,"items":{"type":"object","additionalProperties":false,"properties":{"texture":id_schema(true),"linear":{"type":"boolean","description":"true for data (noise, masks, flow): the texture must be imported with texture_role data_linear. false (default) for colour: base_color_srgb."}}},"description":"The surface shader's own textures: the first is read by texture_a(uv), the second by texture_b(uv); a null texture reads white. Not with terrain_layers, which use the same slots. material_inspect lists which ones the shader reads. Omitted keeps them, null or [] clears."},
                    "filter":{"enum":["nearest","linear"]},
                    "address":{"enum":["repeat","clamp"]},
                    "response":response_schema(),
                    "surface_shader":{"type":["string","null"],"maxLength":8192,"description":"WGSL: fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32> returns the base color; fn emission, same shape, the light given off (above 1 glows); fn roughness and fn metallic take base: f32 and return f32; fn normal, shaped like surface, takes the world-space shading normal and returns the one to light with; fn alpha(base: f32, ...) -> f32 returns coverage: blend fades, mask cuts holes below alpha_cutoff (shadows too), opaque ignores it. fn vertex_offset(base: vec3<f32>, uv, world[, time]) -> vec3<f32> gets the vertex in the mesh's own space and its world position and returns metres to move it in world space, each axis held within 1 m; its shadow moves too, but picking, colliders, the outline and normals keep the rest shape, and it may call only gradient_noise and cell_noise. fn clear_coat(base: f32, uv, world[, time]) -> f32 gets coat and returns the coat's strength there, 0..1, and gives the material a coat. Any of these; time is seconds of Play. A function may read this material's maps at any UV with base_texture, roughness_texture, metallic_texture, emissive_texture, occlusion_texture, and its own shader_textures with texture_a and texture_b (uv: vec2<f32>) -> vec4<f32> (white when empty) and normal_texture(uv) -> vec3<f32> (decoded tangent-space, flat when empty); view_direction(world) -> vec3<f32> is the unit vector to the camera (the view's backward axis for orthographic; toward the light in shadows) and fresnel(world, power: f32) -> f32 is 0 facing the camera and 1 edge-on, using the shading normal; gradient_noise(p: vec2<f32>) -> f32 and cell_noise(p) -> f32 return noise 0..1 with features one unit across; tangent_to_world(normal, v: vec3<f32>) -> vec3<f32> turns a tangent-space vector into world space with the mesh tangent; surface_point(world, offset: vec2<f32>) -> vec3<f32> moves offset metres along the surface (x +U, y +V); call nothing else. After world and time a function may declare up to four named parameters of f32, vec2<f32>, vec3<f32> or vec4<f32>, set per material in shader_parameters. Statements: let, var and assignment, if/else, return on every path, and for (var i = 0; i < 8; i++) loops with constant start, bound and step, at most 64 turns, nested two deep; no while, loop or switch. override moss: bool = true; at the top declares a switch (up to 4) each material sets in shader_switches: if moss { ... } or select compiles only the side in use. shared.name reads the project's Shader Value of that name (project_shader_values_set). Up to 8 helper fns of your own taking and returning f32, bool or their vectors, called from these and never recursively. One cost budget covers the source. f32 math; integers only count loops. Omitted keeps it, null clears. Surface HDR only."},
                    "material_graph":graph_schema(),
                    "shader_parameters":{"type":["object","null"],"maxProperties":64,"additionalProperties":{"oneOf":[{"type":"number"},{"type":"array","minItems":1,"maxItems":4,"items":{"type":"number"}}]},"description":"Values for the surface shader's or graph's named parameters, e.g. {\"stripe\":[1,0.2,0.1],\"speed\":2}; a vec3 or graph Color is a linear colour. material_inspect lists the declared names and types. A declared name without a value is 0; a value with no declaration is kept and ignored. Omitted keeps them, null or {} clears."}
                }),
                vec!["tint", "base_color_texture", "filter", "address"],
            );
            // Added apart: one json! of every property passes the macro's
            // recursion limit.
            let properties = &mut shape["properties"];
            let map = |description: Value| {
                let mut shape = id_schema(true);
                let kept = description.as_str().unwrap_or_default();
                shape["description"] = json!(format!("{kept} Omitted keeps it, null clears."));
                shape
            };
            properties["shader_switches"] = json!({"type":["object","null"],"maxProperties":64,"additionalProperties":{"type":"boolean"},"description":"Settings of the shader's switches that differ from its defaults, by name; an off branch is compiled out. material_inspect lists the declared ones; one the shader lost is kept and ignored. Scripts cannot change them in Play. Omitted keeps them, null or {} clears."});
            properties["terrain_layer_normals"] = json!({"type":["array","null"],"maxItems":3,"items":id_schema(true),"description":"Per terrain layer, a normal map (texture_role normal_linear) blended by its paint like its colour, at its Tiling; null for none. No more entries than terrain_layers. Omitted keeps them, null or [] clears."});
            properties["terrain_layer_normal_strength"] = json!({"type":["array","null"],"maxItems":3,"items":{"type":"number","minimum":0,"maximum":2},"description":"Per terrain layer, how far its normal map bends the ground, like normal_scale; missing entries are 1. Omitted keeps them, null or [] resets to 1."});
            properties["height_texture"] = map(json!("Height Map: a texture imported with texture_role data_linear whose red channel is the height, white the mesh's surface and black height metres below it. Every map shifts as the view moves; shadows, depth and the mesh's edge stay flat. Not with terrain_layers, which use the same slot."));
            properties["height"] = json!({"type":"number","minimum":0,"maximum":rot_scene::MAX_HEIGHT,"description":"Metres from white to black in height_texture; new materials use 0.05."});
            properties["coat"] = json!({"type":"number","minimum":0,"maximum":1,"description":"Strength of a clear coat over the material, as on car paint; 0 is none. Needs response dielectric. Not with terrain_layers."});
            properties["coat_roughness"] = json!({"type":"number","minimum":0,"maximum":1,"description":"The coat's own roughness, drawn as at least 0.08; new materials use 0.1."});
            properties["coat_texture"] = map(json!("A data_linear texture whose red channel multiplies coat. The two coat maps use the shader_textures slots, so a material has one or the other."));
            properties["coat_roughness_texture"] = map(json!(
                "A data_linear texture whose green channel multiplies coat_roughness."
            ));
            shape
        }
        "material_id" => id_schema(tool == "scene_material_assign"),
        "parent" => {
            let mut shape = id_schema(false);
            shape["description"] = json!("Create material_id as a material instance of this material file's asset ID. Requires overrides; assign it afterwards with scene_material_assign.");
            shape
        }
        "overrides" => overrides_schema(),
        _ => id_schema(false),
    }
}

/// The fields a material instance changes; the rest come from its parent.
const OVERRIDE_FIELDS: &[&str] = &[
    "name",
    "tint",
    "opacity",
    "emission_color",
    "emission_intensity",
    "metallic",
    "roughness",
    "normal_scale",
    "occlusion_strength",
    "uv_tiling",
    "uv_offset",
    "base_color_texture",
    "roughness_texture",
    "metallic_texture",
    "normal_texture",
    "emissive_texture",
    "occlusion_texture",
    "height",
    "coat",
    "coat_roughness",
    "height_texture",
    "coat_texture",
    "coat_roughness_texture",
    "shader_parameters",
    "shader_switches",
];

fn overrides_schema() -> Value {
    let nullable = |shape: Value| {
        let mut shape = shape;
        let kind = shape["type"].clone();
        shape["type"] = json!([kind, "null"]);
        shape
    };
    let rgb = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":0,"maximum":1}});
    let pair = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let mut schema = super::object_schema(
        json!({
            "name":name_schema(),
            "tint":nullable(rgb.clone()),
            "opacity":nullable(unit.clone()),
            "emission_color":nullable(rgb),
            "emission_intensity":nullable(json!({"type":"number","minimum":0,"maximum":1000})),
            "metallic":nullable(unit.clone()),
            "roughness":nullable(json!({"type":"number","minimum":0.08,"maximum":1,"description":"Applies when the parent's response is dielectric."})),
            "normal_scale":nullable(json!({"type":"number","minimum":0,"maximum":2})),
            "occlusion_strength":nullable(unit.clone()),
            "height":nullable(json!({"type":"number","minimum":0,"maximum":rot_scene::MAX_HEIGHT})),
            "coat":nullable(unit.clone()),
            "coat_roughness":nullable(unit),
            "height_texture":id_schema(true),
            "coat_texture":id_schema(true),
            "coat_roughness_texture":id_schema(true),
            "uv_tiling":nullable(pair.clone()),
            "uv_offset":nullable(pair),
            "base_color_texture":id_schema(true),
            "roughness_texture":id_schema(true),
            "metallic_texture":id_schema(true),
            "normal_texture":id_schema(true),
            "emissive_texture":id_schema(true),
            "occlusion_texture":id_schema(true),
            "shader_parameters":{"type":"object","maxProperties":64,"additionalProperties":{"oneOf":[{"type":"number"},{"type":"array","minItems":1,"maxItems":4,"items":{"type":"number"}},{"type":"null"}]},"description":"Override the parent's value of these shader parameters; null reverts one."},
            "shader_switches":{"type":"object","maxProperties":64,"additionalProperties":{"type":["boolean","null"]},"description":"Override the parent's setting of these shader switches; null reverts one."}
        }),
        vec![],
    );
    schema["description"] = json!("A material instance's overrides. A field given here overrides the parent's value and null reverts it to the parent's; omitted fields keep their state. name is the instance's own name. The shader, graph, alpha mode, shader_textures and terrain_layers always come from the parent.");
    schema
}

fn valid_overrides(value: &Value) -> bool {
    let finite = |value: &Value| value.as_f64().is_some_and(f64::is_finite);
    value.as_object().is_some_and(|overrides| {
        overrides.iter().all(|(key, value)| {
            OVERRIDE_FIELDS.contains(&key.as_str())
                && match key.as_str() {
                    "name" => valid_name(value),
                    _ if value.is_null() => true,
                    "tint" | "emission_color" => valid_rgb(value),
                    "uv_tiling" | "uv_offset" => valid_uv_pair(value),
                    "shader_switches" => valid_switches(value, true),
                    "shader_parameters" => value.as_object().is_some_and(|values| {
                        values.len() <= 64
                            && values.values().all(|value| {
                                value.is_null()
                                    || finite(value)
                                    || value.as_array().is_some_and(|lanes| {
                                        (1..=4).contains(&lanes.len()) && lanes.iter().all(finite)
                                    })
                            })
                    }),
                    key if key.ends_with("_texture") => valid_id(value),
                    _ => finite(value),
                }
        })
    })
}

pub fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, _)| {
            let required = fields(name).unwrap();
            let properties: Map<String, Value> = required
                .iter()
                .copied()
                .chain(optional(name).iter().copied())
                .map(|field| (field.into(), shape(name, field)))
                .collect();
            json!({
                "name":name,
                "description":description,
                "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
                "annotations":{"readOnlyHint":*name=="material_inspect","destructiveHint":false,"openWorldHint":false}
            })
        })
        .collect()
}

pub(super) fn valid_id(value: &Value) -> bool {
    value.as_str().is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    })
}

fn valid_name(value: &Value) -> bool {
    value.is_null()
        || value.as_str().is_some_and(|name| {
            !name.is_empty()
                && name.len() <= 128
                && name.trim() == name
                && !name.chars().any(char::is_control)
        })
}

fn valid_shader_texture(value: &Value) -> bool {
    value.as_object().is_some_and(|slot| {
        slot.keys().all(|key| key == "texture" || key == "linear")
            && slot
                .get("texture")
                .is_none_or(|texture| texture.is_null() || valid_id(texture))
            && slot.get("linear").is_none_or(Value::is_boolean)
    })
}

fn valid_switches(value: &Value, reverts: bool) -> bool {
    value.as_object().is_some_and(|switches| {
        switches.len() <= 64
            && switches
                .values()
                .all(|on| on.is_boolean() || (reverts && on.is_null()))
    })
}

fn valid_shader_parameters(value: &Value) -> bool {
    let finite = |value: &Value| value.as_f64().is_some_and(f64::is_finite);
    value.is_null()
        || value.as_object().is_some_and(|values| {
            values.len() <= 64
                && values.values().all(|value| {
                    finite(value)
                        || value.as_array().is_some_and(|lanes| {
                            (1..=4).contains(&lanes.len()) && lanes.iter().all(finite)
                        })
                })
        })
}

fn valid_material(value: &Value) -> bool {
    let Some(material) = value.as_object() else {
        return false;
    };
    super::exact_keys(
        material,
        &["tint", "base_color_texture", "filter", "address"],
        &[
            "name",
            "response",
            "base_color_render_texture",
            "roughness_texture",
            "metallic_texture",
            "normal_texture",
            "emissive_texture",
            "occlusion_texture",
            "terrain_layers",
            "terrain_layer_tiling",
            "terrain_layer_normals",
            "terrain_layer_normal_strength",
            "shader_textures",
            "emission_color",
            "emission_intensity",
            "metallic",
            "normal_scale",
            "occlusion_strength",
            "double_sided",
            "opacity",
            "alpha_mode",
            "alpha_cutoff",
            "uv_tiling",
            "uv_offset",
            "surface_shader",
            "material_graph",
            "shader_parameters",
            "shader_switches",
            "height_texture",
            "height",
            "coat",
            "coat_roughness",
            "coat_texture",
            "coat_roughness_texture",
        ],
    ) && material.get("name").is_none_or(valid_name)
        && material
            .get("shader_parameters")
            .is_none_or(valid_shader_parameters)
        && material
            .get("shader_switches")
            .is_none_or(|v| v.is_null() || valid_switches(v, false))
        && material
            .get("surface_shader")
            .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|source| source.len() <= 8192))
        && material.get("material_graph").is_none_or(|graph| {
            graph.is_null()
                || (value["surface_shader"].is_null()
                    && serde_json::from_value::<rot_scene::MaterialGraph>(graph.clone()).is_ok_and(
                        |graph| {
                            (1..=rot_scene::MAX_MATERIAL_GRAPH_NODES).contains(&graph.nodes.len())
                        },
                    ))
        })
        && material.get("response").is_none_or(valid_response)
        && material.get("opacity").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        })
        && material.get("alpha_mode").is_none_or(|v| {
            v.as_str()
                .is_some_and(|m| ["opaque", "mask", "blend"].contains(&m))
        })
        && material.get("alpha_cutoff").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        })
        && [
            "roughness_texture",
            "metallic_texture",
            "normal_texture",
            "emissive_texture",
            "occlusion_texture",
            "height_texture",
            "coat_texture",
            "coat_roughness_texture",
        ]
        .into_iter()
        .all(|key| {
            material
                .get(key)
                .is_none_or(|value| value.is_null() || valid_id(value))
        })
        && material.get("terrain_layers").is_none_or(|v| {
            v.is_null()
                || v.as_array()
                    .is_some_and(|layers| layers.len() <= 3 && layers.iter().all(valid_id))
        })
        && material.get("terrain_layer_tiling").is_none_or(|v| {
            v.is_null()
                || v.as_array().is_some_and(|scales| {
                    scales.len() <= rot_scene::MAX_TERRAIN_LAYERS
                        && scales.iter().all(|scale| {
                            scale.as_f64().is_some_and(|scale| {
                                rot_scene::TERRAIN_LAYER_TILING_RANGE.contains(&(scale as f32))
                            })
                        })
                })
        })
        && material.get("terrain_layer_normals").is_none_or(|v| {
            v.is_null()
                || v.as_array().is_some_and(|maps| {
                    maps.len() <= rot_scene::MAX_TERRAIN_LAYERS
                        && maps.iter().all(|map| map.is_null() || valid_id(map))
                })
        })
        && material
            .get("terrain_layer_normal_strength")
            .is_none_or(|v| {
                v.is_null()
                    || v.as_array().is_some_and(|strengths| {
                        strengths.len() <= rot_scene::MAX_TERRAIN_LAYERS
                            && strengths.iter().all(|strength| {
                                strength.as_f64().is_some_and(|strength| {
                                    rot_scene::TERRAIN_LAYER_NORMAL_STRENGTH_RANGE
                                        .contains(&(strength as f32))
                                })
                            })
                    })
            })
        && material.get("shader_textures").is_none_or(|v| {
            v.is_null()
                || v.as_array().is_some_and(|slots| {
                    slots.len() <= rot_scene::MAX_SHADER_TEXTURES
                        && slots.iter().all(valid_shader_texture)
                })
        })
        && material.get("emission_intensity").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1000.0).contains(&n))
        })
        && material.get("metallic").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        })
        && material.get("normal_scale").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=2.0).contains(&n))
        })
        && material.get("occlusion_strength").is_none_or(|v| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        })
        && ["height", "coat", "coat_roughness"].into_iter().all(|key| {
            material.get(key).is_none_or(|v| {
                // Height is in metres; its limit is 1 as well.
                v.as_f64()
                    .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
            })
        })
        && valid_rgb(&material["tint"])
        && material.get("emission_color").is_none_or(valid_rgb)
        && ["uv_tiling", "uv_offset"]
            .into_iter()
            .all(|key| material.get(key).is_none_or(valid_uv_pair))
        && material.get("double_sided").is_none_or(Value::is_boolean)
        && material
            .get("base_color_render_texture")
            .is_none_or(|target| {
                target.is_null() || (valid_id(target) && material["base_color_texture"].is_null())
            })
        && (material["base_color_texture"].is_null() || valid_id(&material["base_color_texture"]))
        && material["filter"]
            .as_str()
            .is_some_and(|filter| ["nearest", "linear"].contains(&filter))
        && material["address"]
            .as_str()
            .is_some_and(|address| ["repeat", "clamp"].contains(&address))
}

fn valid_uv_pair(value: &Value) -> bool {
    value.as_array().is_some_and(|pair| {
        pair.len() == 2
            && pair.iter().all(|value| {
                value
                    .as_f64()
                    .is_some_and(|value| (value as f32).is_finite())
            })
    })
}

fn valid_rgb(value: &Value) -> bool {
    value.as_array().is_some_and(|color| {
        color.len() == 3
            && color.iter().all(|channel| {
                channel
                    .as_f64()
                    .is_some_and(|channel| (0.0..=1.0).contains(&channel))
            })
    })
}

fn valid_response(value: &Value) -> bool {
    value.as_object().is_some_and(
        |response| match response.get("type").and_then(Value::as_str) {
            Some("legacy_diffuse" | "unlit") => super::exact_keys(response, &["type"], &[]),
            Some("dielectric") => {
                super::exact_keys(response, &["type", "roughness"], &[])
                    && response["roughness"].as_f64().is_some_and(|roughness| {
                        roughness.is_finite() && (0.08..=1.0).contains(&roughness)
                    })
            }
            _ => false,
        },
    )
}

pub fn valid(name: &str, arguments: &Value) -> bool {
    let Some(required) = fields(name) else {
        return false;
    };
    let Some(args) = arguments.as_object() else {
        return false;
    };
    (name != "scene_material_copy"
        || args.contains_key("assign_object_id") == args.contains_key("component_id"))
        && (name != "scene_material_set"
            || (args.contains_key("material") != args.contains_key("overrides")
                && (args.contains_key("overrides") || !args.contains_key("parent"))
                && !(args.contains_key("overrides") && args.contains_key("assign_object_id"))))
        && super::exact_keys(args, &required, optional(name))
        && args.iter().all(|(field, value)| match field.as_str() {
            "expected_revision" | "expected_asset_revision" | "offset" => {
                super::canonical_u64(value)
            }
            "limit" => {
                super::canonical_u64(value)
                    && value
                        .as_str()
                        .and_then(|text| text.parse::<u64>().ok())
                        .is_some_and(|limit| (1..=16).contains(&limit))
            }
            "expected_session_token" => value
                .as_str()
                .is_some_and(|token| !token.is_empty() && token.len() <= 256),
            "material" => valid_material(value),
            "overrides" => valid_overrides(value),
            "material_id" if name == "scene_material_assign" && value.is_null() => true,
            "name" => valid_name(value),
            _ => valid_id(value),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_graph_is_discoverable_as_a_typed_optional_source() {
        let mut server = super::super::tests::ready();
        let definition = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":"scene_material_set"}),
            &mut |_, _| panic!("describing material edits should not contact the editor"),
        );
        let graph = &definition["result"]["inputSchema"]["properties"]["material"]["properties"]
            ["material_graph"];
        let nodes = &graph["properties"]["nodes"];
        assert_eq!(graph["type"], json!(["object", "null"]));
        assert_eq!(nodes["maxItems"], rot_scene::MAX_MATERIAL_GRAPH_NODES);
        let kinds = nodes["items"]["properties"]["kind"]["oneOf"]
            .as_array()
            .unwrap();
        // The 13 earlier kinds, ten maths and world-position kinds, Fresnel,
        // Function, the two noise kinds, Normal From Height, Shared Value
        // and Switch.
        assert_eq!(kinds.len(), 30);
        let kind = |name: &str| {
            kinds
                .iter()
                .find(|kind| kind["properties"]["type"]["const"] == name)
                .unwrap_or_else(|| panic!("{name} is listed"))
        };
        assert_eq!(kind("clamp")["required"], json!(["type", "min", "max"]));
        assert_eq!(
            kind("smoothstep")["required"],
            json!(["type", "edge0", "edge1"])
        );
        assert_eq!(kind("power")["required"], json!(["type", "exponent"]));
        assert_eq!(
            kind("divide")["properties"]["b"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(kind("world_y")["required"], json!(["type"]));
        assert_eq!(kind("fresnel")["required"], json!(["type"]));
        assert_eq!(
            kind("fresnel")["properties"]["power"]["type"],
            json!(["string", "null"])
        );
        assert!(kind("fresnel")["properties"]["default_power"].is_object());
        assert_eq!(kind("function")["required"], json!(["type", "function"]));
        assert_eq!(
            kind("function")["properties"]["inputs"]["additionalProperties"]["type"],
            json!(["string", "null"])
        );
        // The WGSL source describes both view builtins and Mask alpha.
        let wgsl = definition["result"]["inputSchema"]["properties"]["material"]["properties"]
            ["surface_shader"]["description"]
            .as_str()
            .unwrap();
        for needed in [
            "view_direction(world) -> vec3<f32>",
            "fresnel(world, power: f32) -> f32",
            "mask cuts holes below alpha_cutoff",
            "fn vertex_offset(base: vec3<f32>, uv, world[, time]) -> vec3<f32>",
            "fn clear_coat(base: f32, uv, world[, time]) -> f32",
            "for (var i = 0; i < 8; i++)",
            "Up to 8 helper fns",
        ] {
            assert!(wgsl.contains(needed), "{needed}: {wgsl}");
        }
        assert!(graph["description"]
            .as_str()
            .unwrap()
            .contains("with alpha_mode mask, cuts holes"));
        for name in ["subtract", "one_minus", "sine", "world_x", "world_z"] {
            assert_eq!(kind(name)["additionalProperties"], false, "{name}");
        }
        assert!(graph["description"]
            .as_str()
            .unwrap()
            .contains("Divide by 0 gives 0"));
        let sample = kinds
            .iter()
            .find(|kind| kind["properties"]["type"]["const"] == "sample_texture")
            .unwrap();
        assert_eq!(sample["required"], json!(["type", "slot", "channel"]));
        assert!(kinds
            .iter()
            .any(|kind| kind["properties"]["type"]["const"] == "uv_v"));
        let mix = kinds
            .iter()
            .find(|kind| kind["properties"]["type"]["const"] == "mix")
            .unwrap();
        assert_eq!(
            mix["properties"]["weight"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(mix["additionalProperties"], false);

        let graph = json!({"nodes":[
            {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
            {"id":"output","position":[250,0],"kind":{"type":"output","color":"base"}}
        ]});
        let mut fields = json!({"tint":[1,1,1],"base_color_texture":null,"filter":"linear","address":"repeat","material_graph":graph});
        assert!(valid_material(&fields));
        fields["surface_shader"] = json!("raw WGSL");
        assert!(!valid_material(&fields));
        fields["material_graph"] = Value::Null;
        assert!(valid_material(&fields));
        fields["surface_shader"] = Value::Null;
        let sampling = json!({"nodes":[
            {"id":"v","position":[0,0],"kind":{"type":"uv_v"}},
            {"id":"arrow","position":[0,0],"kind":{"type":"sample_texture","slot":"b","channel":"color","v":"v"}},
            {"id":"output","position":[250,0],"kind":{"type":"output","color":"arrow"}}
        ]});
        fields["material_graph"] = sampling.clone();
        assert!(valid_material(&fields));
        for (pointer, value) in [
            ("/nodes/1/kind/slot", json!("c")),
            ("/nodes/1/kind/channel", json!("rgb")),
        ] {
            let mut malformed = sampling.clone();
            *malformed.pointer_mut(pointer).unwrap() = value;
            fields["material_graph"] = malformed;
            assert!(!valid_material(&fields), "{pointer}");
        }
        for (pointer, value) in [
            ("/nodes/0/position", json!([1.0, "0"])),
            ("/nodes/0/kind", json!({"type":"base_color","bogus":true})),
            ("/nodes/1/kind/color", json!(7)),
        ] {
            let mut malformed = graph.clone();
            *malformed.pointer_mut(pointer).unwrap() = value;
            fields["material_graph"] = malformed;
            assert!(!valid_material(&fields), "{pointer}");
        }
        let pulse = json!({"nodes":[
            {"id":"time","position":[0,0],"kind":{"type":"time"}},
            {"id":"wave","position":[0,0],"kind":{"type":"sine","value":"time"}},
            {"id":"soft","position":[0,0],"kind":{"type":"smoothstep","value":"wave","edge0":-1,"edge1":1}},
            {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
            {"id":"output","position":[250,0],"kind":{"type":"output","color":"base","roughness":"soft"}}
        ]});
        fields["material_graph"] = pulse.clone();
        assert!(valid_material(&fields));
        // A missing field, a field Sine does not have, an unknown kind.
        let mut missing = pulse.clone();
        missing["nodes"][2]["kind"]
            .as_object_mut()
            .unwrap()
            .remove("edge1");
        let mut extra = pulse.clone();
        extra["nodes"][1]["kind"]["exponent"] = json!(2);
        let mut unknown = pulse.clone();
        unknown["nodes"][0]["kind"]["type"] = json!("world_w");
        for malformed in [missing, extra, unknown] {
            fields["material_graph"] = malformed.clone();
            assert!(!valid_material(&fields), "{malformed}");
        }
        let output = kinds
            .iter()
            .find(|kind| kind["properties"]["type"]["const"] == "output")
            .unwrap();
        for port in [
            "color",
            "emission",
            "roughness",
            "metallic",
            "normal",
            "opacity",
            "vertex_offset",
            "coat",
        ] {
            assert_eq!(
                output["properties"][port]["type"],
                json!(["string", "null"]),
                "{port}"
            );
        }
        let mut outputs = graph.clone();
        outputs["nodes"][1]["kind"] = json!({"type":"output","color":"base",
            "emission":"base","roughness":"r","metallic":"r","opacity":"r","coat":"r"});
        fields["material_graph"] = outputs.clone();
        assert!(valid_material(&fields));
        outputs["nodes"][1]["kind"]["shine"] = json!("r");
        fields["material_graph"] = outputs;
        assert!(!valid_material(&fields));
        // Noise, Normal From Height and the Output's Normal.
        for (name, required) in [
            ("gradient_noise", json!(["type"])),
            ("voronoi", json!(["type"])),
            ("normal_from_height", json!(["type"])),
        ] {
            assert_eq!(kind(name)["required"], required, "{name}");
            assert_eq!(kind(name)["additionalProperties"], false, "{name}");
        }
        let bumps = json!({"nodes":[
            {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
            {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
            {"id":"ripple","position":[0,0],"kind":{"type":"gradient_noise","u":"u","scale":6}},
            {"id":"cells","position":[0,0],"kind":{"type":"voronoi"}},
            {"id":"bump","position":[0,0],"kind":{"type":"normal_from_height","height":"ripple","default_strength":0.5}},
            {"id":"output","position":[250,0],"kind":{"type":"output","color":"base","roughness":"cells","normal":"bump"}}
        ]});
        fields["material_graph"] = bumps.clone();
        assert!(valid_material(&fields));
        for (node, field, value) in [
            (2, "scale", json!("6")),
            (3, "octaves", json!(2)),
            (4, "default_strength", json!(null)),
            (5, "normal", json!(3)),
        ] {
            let mut malformed = bumps.clone();
            malformed["nodes"][node]["kind"][field] = value;
            fields["material_graph"] = malformed;
            assert!(!valid_material(&fields), "{field}");
        }
        let description = definition["result"]["inputSchema"]["properties"]["material"]
            ["properties"]["material_graph"]["description"]
            .as_str()
            .unwrap();
        for needed in ["gradient_noise", "voronoi", "normal_from_height", "normal"] {
            assert!(description.contains(needed), "{needed}");
        }
        for needed in ["gradient_noise(p: vec2<f32>) -> f32", "surface_point(world"] {
            assert!(wgsl.contains(needed), "{needed}: {wgsl}");
        }
        assert!(valid(
            "material_inspect",
            &json!({"graph_material_id":"belt","offset":"16","limit":"8"})
        ));
        assert!(valid(
            "material_inspect",
            &json!({"graph_material_id":"belt","graph_node_id":"stripe"})
        ));
    }

    #[test]
    fn material_shape_accepts_a_surface_shader_or_null_and_bounds_it() {
        let material = |shader: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":null, "filter":"linear",
                "address":"repeat", "surface_shader":shader})
        };
        assert!(valid_material(&material(json!(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }"
        ))));
        assert!(valid_material(&material(Value::Null)));
        assert!(!valid_material(&material(json!(7))));
        assert!(!valid_material(&material(json!("x".repeat(8193)))));
    }

    #[test]
    fn material_shape_accepts_up_to_two_shader_textures() {
        let material = |slots: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":null, "filter":"linear",
                "address":"repeat", "shader_textures":slots})
        };
        assert!(valid_material(&material(json!([
            {"texture":"noise", "linear":true},
            {"texture":"mask"}
        ]))));
        assert!(valid_material(&material(
            json!([{"texture":null}, {"texture":"b"}])
        )));
        assert!(valid_material(&material(json!([]))));
        assert!(valid_material(&material(Value::Null)));
        assert!(!valid_material(&material(json!([{}, {}, {}]))));
        assert!(!valid_material(&material(json!([{"texture":"bad id"}]))));
        assert!(!valid_material(&material(
            json!([{"texture":"a", "linear":"yes"}])
        )));
        assert!(!valid_material(&material(
            json!([{"texture":"a", "srgb":true}])
        )));
        assert!(!valid_material(&material(json!(["noise"]))));
        let schema = shape("scene_material_set", "material");
        assert_eq!(
            schema["properties"]["shader_textures"]["maxItems"],
            json!(2)
        );
        assert!(schema["properties"]["surface_shader"]["description"]
            .as_str()
            .unwrap()
            .contains("texture_a and texture_b"));
    }

    #[test]
    fn material_shape_accepts_up_to_three_terrain_layers() {
        let material = |layers: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":"dirt", "filter":"linear",
                "address":"repeat", "terrain_layers":layers})
        };
        assert!(valid_material(&material(json!(["grass", "rock"]))));
        assert!(valid_material(&material(json!([]))));
        assert!(valid_material(&material(Value::Null)));
        assert!(!valid_material(&material(json!(["a", "b", "c", "d"]))));
        assert!(!valid_material(&material(json!(["bad id"]))));
        assert!(!valid_material(&material(json!("grass"))));
        let schema = shape("scene_material_set", "material");
        assert_eq!(schema["properties"]["terrain_layers"]["maxItems"], json!(3));
    }

    #[test]
    fn material_shape_accepts_a_tiling_per_terrain_layer() {
        let material = |tiling: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":"dirt", "filter":"linear",
                "address":"repeat", "terrain_layers":["grass", "rock"], "terrain_layer_tiling":tiling})
        };
        assert!(valid_material(&material(json!([1, 0.25]))));
        assert!(valid_material(&material(json!([0.05, 64]))));
        assert!(valid_material(&material(json!([]))));
        assert!(valid_material(&material(Value::Null)));
        assert!(!valid_material(&material(json!([0.01]))));
        assert!(!valid_material(&material(json!([65]))));
        assert!(!valid_material(&material(json!(["2"]))));
        assert!(!valid_material(&material(json!([1, 1, 1, 1]))));
        assert!(!valid_material(&material(json!(2))));
        let schema = shape("scene_material_set", "material");
        let field = &schema["properties"]["terrain_layer_tiling"];
        assert_eq!(field["maxItems"], json!(3));
        assert_eq!(field["items"]["minimum"], json!(0.05));
        assert_eq!(field["items"]["maximum"], json!(64));
    }

    #[test]
    fn material_shape_accepts_a_normal_map_and_strength_per_terrain_layer() {
        let material = |normals: Value, strength: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":"dirt", "filter":"linear",
                "address":"repeat", "terrain_layers":["grass", "rock"],
                "terrain_layer_normals":normals, "terrain_layer_normal_strength":strength})
        };
        assert!(valid_material(&material(
            json!([null, "rock_n"]),
            json!([1, 0.5])
        )));
        assert!(valid_material(&material(json!([]), json!([0, 2]))));
        assert!(valid_material(&material(Value::Null, Value::Null)));
        assert!(!valid_material(&material(
            json!(["a", "b", "c", "d"]),
            json!([])
        )));
        assert!(!valid_material(&material(json!(["bad id"]), json!([]))));
        assert!(!valid_material(&material(json!([]), json!([2.5]))));
        assert!(!valid_material(&material(json!([]), json!([-0.1]))));
        assert!(!valid_material(&material(json!([]), json!([1, 1, 1, 1]))));
        let schema = shape("scene_material_set", "material");
        assert_eq!(
            schema["properties"]["terrain_layer_normals"]["maxItems"],
            json!(3)
        );
        let strength = &schema["properties"]["terrain_layer_normal_strength"];
        assert_eq!(strength["items"]["maximum"], json!(2));
    }

    #[test]
    fn material_shape_accepts_shader_parameter_numbers_or_up_to_four_lanes() {
        let material = |values: Value| {
            json!({"tint":[1.0, 1.0, 1.0], "base_color_texture":null, "filter":"linear",
                "address":"repeat", "shader_parameters":values})
        };
        assert!(valid_material(&material(
            json!({"speed":2, "stripe":[1, 0.2, 0.1], "glow":[0, 0, 0, 1], "uv":[0.5]})
        )));
        assert!(valid_material(&material(json!({}))));
        assert!(valid_material(&material(Value::Null)));
        for invalid in [
            json!([1, 2]),
            json!({"speed":"fast"}),
            json!({"speed":[]}),
            json!({"speed":[1, 2, 3, 4, 5]}),
            json!({"speed":[1, "2"]}),
        ] {
            assert!(!valid_material(&material(invalid.clone())), "{invalid}");
        }
        let schema = shape("scene_material_set", "material");
        assert!(schema["properties"]["shader_parameters"]["description"]
            .as_str()
            .unwrap()
            .contains("material_inspect lists the declared names"));
    }

    // Unique wire risk: the full material shape, nullable assignment, independent
    // catalog authority and pre-f32 numeric bounds must match discovery metadata.
    #[test]
    fn material_wire_contract_preserves_shape_bounds_and_authority() {
        let guards = json!({"expected_session_token":"scene","expected_revision":"9007199254740993","expected_asset_revision":"0"});
        let mut set = guards.clone();
        set["material_id"] = json!("surface-1");
        set["material"] = json!({"tint":[0,0.25,1],"base_color_texture":null,"filter":"linear","address":"repeat"});
        let mut assign = guards.clone();
        assign["object_id"] = json!("object.1");
        assign["material_id"] = Value::Null;
        let mut copy = guards.clone();
        copy["source_id"] = json!("surface-1");
        copy["new_material_id"] = json!("surface_2");
        copy["name"] = Value::Null;
        let mut unique = copy.clone();
        unique["assign_object_id"] = json!("object.1");
        assert!(
            !valid("scene_material_copy", &unique),
            "exact renderer required"
        );
        unique["component_id"] = json!("renderer.2");

        let advertised = list();
        let accepted = [
            ("material_inspect", json!({})),
            (
                "material_inspect",
                json!({"offset":"18446744073709551615","limit":"16"}),
            ),
            ("scene_material_set", set.clone()),
            ("scene_material_assign", assign.clone()),
            ("scene_material_copy", copy),
            ("scene_material_copy", unique),
        ];
        assert_eq!(advertised.len(), 4);
        for (name, args) in accepted {
            assert!(supported(name));
            assert!(valid(name, &args), "accepted {name}: {args}");
            let tool = advertised.iter().find(|tool| tool["name"] == name).unwrap();
            let schema = &tool["inputSchema"];
            assert_eq!(schema["additionalProperties"], false);
            assert_eq!(
                tool["annotations"]["readOnlyHint"],
                name == "material_inspect"
            );
            let properties = schema["properties"].as_object().unwrap();
            assert!(args
                .as_object()
                .unwrap()
                .keys()
                .all(|key| properties.contains_key(key)));
            for field in schema["required"].as_array().unwrap() {
                let mut missing = args.clone();
                missing
                    .as_object_mut()
                    .unwrap()
                    .remove(field.as_str().unwrap());
                assert!(!valid(name, &missing), "missing {name}.{field}");
            }
        }
        assert_eq!(
            advertised[1]["inputSchema"]["properties"]["material"]["additionalProperties"],
            false
        );
        assert_eq!(
            advertised[1]["inputSchema"]["properties"]["material"]["properties"]["tint"]["items"]
                ["maximum"],
            1
        );
        assert_eq!(
            advertised[2]["inputSchema"]["properties"]["material_id"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(
            advertised[1]["inputSchema"]["properties"]["material"]["properties"]
                ["roughness_texture"]["type"],
            json!(["string", "null"])
        );
        for texture in [Value::Null, json!("roughness-map")] {
            let mut args = set.clone();
            args["material"]["roughness_texture"] = texture;
            assert!(valid("scene_material_set", &args));
        }
        for texture in [
            json!(false),
            json!({"asset_id":"roughness-map"}),
            json!("folder/map"),
            json!(""),
        ] {
            let mut args = set.clone();
            args["material"]["roughness_texture"] = texture;
            assert!(!valid("scene_material_set", &args));
        }
        let mut emission = set.clone();
        emission["material"]["emission_color"] = json!([0.25, 0, 1]);
        assert!(valid("scene_material_set", &emission));
        for (intensity, accepted) in [
            (json!(0), true),
            (json!(4.5), true),
            (json!(1000), true),
            (json!(1000.5), false),
            (json!(-1), false),
            (json!("4"), false),
            (Value::Null, false),
        ] {
            let mut args = emission.clone();
            args["material"]["emission_intensity"] = intensity.clone();
            assert_eq!(valid("scene_material_set", &args), accepted, "{intensity}");
        }
        for color in [Value::Null, json!([0.]), json!([0, 1.0000000001, 0])] {
            emission["material"]["emission_color"] = color;
            assert!(!valid("scene_material_set", &emission));
        }
        for (flag, accepted) in [
            (json!(true), true),
            (json!(false), true),
            (Value::Null, false),
            (json!("true"), false),
        ] {
            let mut args = set.clone();
            args["material"]["double_sided"] = flag;
            assert_eq!(valid("scene_material_set", &args), accepted);
        }
        for (mode, accepted) in [
            (json!("opaque"), true),
            (json!("mask"), true),
            (json!("blend"), true),
            (json!("additive"), false),
            (Value::Null, false),
        ] {
            let mut args = set.clone();
            args["material"]["alpha_mode"] = mode;
            assert_eq!(valid("scene_material_set", &args), accepted);
        }
        for field in ["opacity", "alpha_cutoff"] {
            for (val, accepted) in [
                (json!(0.0), true),
                (json!(0.5), true),
                (json!(1.0), true),
                (json!(-0.01), false),
                (json!(1.01), false),
                (Value::Null, false),
            ] {
                let mut args = set.clone();
                args["material"][field] = val;
                assert_eq!(valid("scene_material_set", &args), accepted);
            }
        }
        for (pair, accepted) in [
            (json!([-2, 0.125]), true),
            (json!([0, 0]), true),
            (json!([1.0e100, 0]), false),
            (json!([1]), false),
            (json!(["1", 0]), false),
            (Value::Null, false),
        ] {
            for field in ["uv_tiling", "uv_offset"] {
                let mut args = set.clone();
                args["material"][field] = pair.clone();
                assert_eq!(valid("scene_material_set", &args), accepted);
            }
        }
        for response in [
            json!({"type":"legacy_diffuse"}),
            json!({"type":"unlit"}),
            json!({"type":"dielectric","roughness":0.08}),
            json!({"type":"dielectric","roughness":1}),
        ] {
            let mut args = set.clone();
            args["material"]["response"] = response;
            assert!(valid("scene_material_set", &args));
        }
        for response in [
            Value::Null,
            json!({"type":"legacy_diffuse","roughness":0.5}),
            json!({"type":"unlit","roughness":0.5}),
            json!({"type":"dielectric"}),
            json!({"type":"dielectric","roughness":0.07999999821186066}),
            json!({"type":"dielectric","roughness":1.00000001}),
            json!({"type":"dielectric","roughness":"0.5"}),
            json!({"type":"dielectric","roughness":0.5,"extra":0}),
            json!({"type":"metallic","roughness":0.5}),
        ] {
            let mut args = set.clone();
            args["material"]["response"] = response;
            assert!(!valid("scene_material_set", &args), "{args}");
        }

        for (pointer, rejected) in [
            ("/expected_revision", json!(9007199254740993u64)),
            ("/expected_revision", json!("01")),
            ("/expected_asset_revision", json!("18446744073709551616")),
            ("/expected_asset_revision", Value::Null),
            ("/material_id", json!("bad/id")),
            ("/material_id", json!("é")),
            ("/material_id", Value::Null),
            ("/material/tint", json!([0, 1])),
            ("/material/tint", json!([0, 1, 1, 1])),
            ("/material/tint", json!(["0", 0, 1])),
            ("/material/tint", json!([-1e-50, 0, 1])),
            ("/material/tint", json!([1.00000001, 0, 1])),
            ("/material/base_color_texture", json!("folder/image")),
            ("/material/filter", json!("trilinear")),
            ("/material/address", json!("mirror")),
        ] {
            let mut args = set.clone();
            *args.pointer_mut(pointer).unwrap() = rejected;
            assert!(
                !valid("scene_material_set", &args),
                "rejected {pointer}: {args}"
            );
        }
        for name in [Value::Null, json!("Sphère 1")] {
            let mut args = set.clone();
            args["material"]["name"] = name;
            args["material"]["base_color_texture"] = json!("texture.1");
            args["assign_object_id"] = json!("object_1");
            assert!(valid("scene_material_set", &args));
        }
        for name in [
            json!(""),
            json!(" padded"),
            json!("line\nbreak"),
            json!("é".repeat(65)),
        ] {
            let mut args = set.clone();
            args["material"]["name"] = name;
            assert!(!valid("scene_material_set", &args));
        }
        for field in ["tint", "base_color_texture", "filter", "address"] {
            let mut args = set.clone();
            args["material"].as_object_mut().unwrap().remove(field);
            assert!(!valid("scene_material_set", &args));
        }
        for (name, args) in [
            ("material_inspect", json!({"limit":"0"})),
            ("material_inspect", json!({"limit":"17"})),
            ("material_inspect", json!({"offset":0})),
            ("material_inspect", json!({"path":"source.png"})),
            ("scene_material_set", {
                let mut args = set.clone();
                args["material"]["path"] = json!("source.png");
                args
            }),
            ("scene_material_assign", {
                let mut args = assign;
                args["assign_object_id"] = json!("object_2");
                args
            }),
        ] {
            assert!(!valid(name, &args), "rejected {name}: {args}");
        }
        assert!(!supported("material_unknown"));
        assert!(!valid("material_unknown", &json!({})));
        assert!(!valid("material_inspect", &Value::Null));
    }
}
