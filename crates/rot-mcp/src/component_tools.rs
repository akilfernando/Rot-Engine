use super::{canonical_u64, exact_keys, object_schema};
use rot_scene::component_catalog::COMPONENT_TYPES;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub(super) fn supported(name: &str) -> bool {
    matches!(name, "scene_components_inspect" | "scene_components_edit")
}

fn animator_state_machine_schema() -> Value {
    use rot_scene::{
        MAX_ANIMATOR_NAME_LEN, MAX_ANIMATOR_PARAMS, MAX_ANIMATOR_STATES, MAX_ANIMATOR_TRANSITIONS,
    };

    let name = json!({"type":"string","minLength":1,"maxLength":MAX_ANIMATOR_NAME_LEN});
    let clip_id = json!({"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"});
    let blend = object_schema(
        json!({
             "parameter": {"type":"string","minLength":1,"maxLength":MAX_ANIMATOR_NAME_LEN,
                "description":"Name of a declared Float parameter."},
            "parameter_y": {"type":"string","minLength":1,"maxLength":MAX_ANIMATOR_NAME_LEN,
                "description":"Optional second Float parameter. Each child then has a position (threshold, threshold_y); no two alike."},
            "children": {"type":"array","minItems":2,
                "description":"Use clips from the placed model, in strictly rising threshold order unless parameter_y is set.",
                "items":object_schema(
                json!({"clip":clip_id,"threshold":{"type":"number"},
                    "threshold_y":{"type":"number","description":"Y position; only with parameter_y. Default 0."}}),
                vec!["clip","threshold"])},
        }),
        vec!["parameter", "children"],
    );
    let events = json!({"type":"array","items":object_schema(json!({
        "name":name,"time":{"type":"number","minimum":0,"maximum":1},
        "clip":{"anyOf":[clip_id,{"type":"null"}],
            "description":"Optional clip from this state's motion. In a blend, the dominant child supplies clip events."},
    }),vec!["name","time"])});
    let mut state = object_schema(
        json!({
            "name":name,"clip":{"type":"string","maxLength":128},
            "blend":{"anyOf":[blend,{"type":"null"}]},"events":events,
            "looping":{"type":"boolean"},"speed":{"type":"number","exclusiveMinimum":0,"maximum":100},
        }),
        vec!["name"],
    );
    state["anyOf"] = json!([
        {"required":["clip"],"properties":{"clip":clip_id}},
        {"required":["blend"],"properties":{"blend":{"type":"object"}}}
    ]);
    let mut machine = object_schema(
        json!({
            "entry_state":name,
            "states":{"type":"array","minItems":1,"maxItems":MAX_ANIMATOR_STATES,"items":state},
            "parameters":{"type":"object","maxProperties":MAX_ANIMATOR_PARAMS,"additionalProperties":
                object_schema(json!({"type":{"enum":["bool","float","int","trigger"]},
                    "default":{"type":["boolean","number"]}}),vec!["type"])},
            "transitions":{"type":"array","maxItems":MAX_ANIMATOR_TRANSITIONS,"items":{"type":"object"}},
            "layers":rot_scene::component_catalog::animator_layers_schema(),
            "groups":rot_scene::component_catalog::animator_groups_schema(),
        }),
        vec!["entry_state", "states"],
    );
    machine["type"] = json!(["object", "null"]);
    machine
}

pub(super) fn list() -> [Value; 2] {
    let id = json!({"type":"string","minLength":1,"maxLength":128});
    let offset = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$"});
    let endpoint = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let mut component = json!({
        "type":"object",
        "required":["id","enabled","type"],
        "properties":{
            "id":id,"enabled":{"type":"boolean"},
            "type":{"enum":COMPONENT_TYPES},
            "geometry":{"type":"object"},"tint":{"type":"array"},"material":{"type":["string","null"]},
            "role":{"enum":["blocker","sensor"]},"offset":{"type":"array"},
            "shape":{"type":"object"},
            "friction":{"type":"number"},
            "bounciness":{"type":"number"},
            "view":{"anyOf":[
                rot_scene::component_catalog::chase_camera_view_schema(),
                {"type":"object","not":{"required":["type"],"properties":{"type":{"const":"third_person_follow"}}}}
            ]},"priority":{"type":"integer"},
            "binding":{"type":"object"},"playback_speed":{"type":"number","exclusiveMinimum":0},
            "start_playback":{"oneOf":[
                object_schema(json!({"type":{"const":"on_play"}}),vec!["type"]),
                object_schema(json!({"type":{"const":"on_button_press"},"action_id":id}),vec!["type","action_id"])
            ]},
            "state_machine":animator_state_machine_schema(),
            "source_kind":{"enum":["asset"]},
            "color":{"type":"array"},"intensity":{"type":"number"},
            "sort_order":{"type":"integer"},"reference_height":{"type":"number"},
            "anchor_min":{"type":"array"},"anchor_max":{"type":"array"},
            "offset_min":{"type":"array"},"offset_max":{"type":"array"},
            "text":{"type":"string"},"font_size":{"type":"number"},
            "align_x":{"enum":["left","center","right","start"]},"align_y":{"enum":["top","center","bottom"]},
            "wrap":{"type":"boolean"},"texture":{"type":["string","null"]},
            "fill":{"type":"number","minimum":0,"maximum":1},"fill_direction":{"enum":["left","right","up","down"]},
            "kind":{"type":["object","string"]}
        }
    });
    component["properties"]["start"] = endpoint.clone();
    component["properties"]["end"] = endpoint;
    component["properties"]["bidirectional"] = json!({"type":"boolean"});
    component["properties"]["arc_height"] = json!({"type":"number","minimum":0});
    component["properties"]["entry"] = json!({
        "type":"string","minLength":1,"maxLength":128,
        "description":"AI Controller entry state ID. Defaults to idle."
    });
    let limit = rot_scene::timeline::MAX_TIMELINE_DURATION;
    component["properties"]["camera_cuts"] = json!({
        "type":"array","maxItems":rot_scene::timeline::MAX_TIMELINE_ENTRIES,
        "description":"Timeline cuts in sequence seconds. The camera is a Camera component ID. Omit blend or use zero for an immediate cut.",
        "items":object_schema(json!({
            "time":{"type":"number","minimum":0,"maximum":limit},
            "camera":id,
            "blend":{"type":"number","minimum":0,"maximum":limit},
        }),vec!["time","camera"]),
    });
    component["properties"]["panorama"] = json!({
        "type":["string","null"],"maxLength":128,
        "description":"Reflection Probe. Ready HDR Panorama asset ID. Use expected_asset_revision to change it."
    });
    component["properties"]["radius"] = json!({"type":"number","exclusiveMinimum":0});
    component["properties"]["blend_distance"] = json!({
        "type":"number","minimum":0,"description":"Reflection Probe inward fade, at most radius."
    });
    component["properties"]["yaw_degrees"] = json!({"type":"number","minimum":0,"maximum":360});
    component["properties"]["states"] = json!({
        "type":"array","minItems":1,"maxItems":rot_scene::ai_controller::MAX_STATES,
        "description":"AI Controller states. Add a same-object Nav Agent in the same edit batch when needed.",
        "items":object_schema(json!({
            "id":id,"name":{"type":"string","minLength":1,"maxLength":128},
            "action":object_schema(json!({
                "type":{"enum":["wait","move_to"]},"tag":{"type":"string","description":"Required for move_to"}
            }),vec!["type"]),
            "transitions":{"type":"array","description":"First matching condition wins","items":object_schema(json!({
                "target":id,
                "condition":object_schema(json!({
                    "type":{"enum":["arrived","unreachable","after","target_within","target_outside"]},
                    "seconds":{"type":"number","minimum":0,"description":"Required for after"},
                    "tag":{"type":"string","description":"Required for target_within or target_outside"},
                    "distance":{"type":"number","minimum":0,"description":"Required for target_within or target_outside"}
                }),vec!["type"])
            }),vec!["target","condition"])}
        }), vec!["id","name","action"])
    });
    component["properties"]["output"] = json!({"type":["object","null"]});
    component["properties"]["post_processing"] = json!({"type":["string","object"]});
    component["properties"]["lod_levels"] = json!({
        "type":"array", "maxItems":rot_scene::component_scene::MAX_MESH_LOD_LEVELS,
        "description":"Omit when replacing a Mesh Renderer to keep its existing LODs. Pass an empty array to clear them.",
        "items":object_schema(json!({
            "screen_height":{"type":"number","exclusiveMinimum":0,"maximum":1},
            "geometry":{"type":"object"}
        }), vec!["screen_height","geometry"])
    });
    component["properties"]["cross_fade"] = json!({
        "type":"boolean",
        "description":"Mesh Renderer. Fades between lod_levels in Play over 0.3 s. Omit when replacing to keep the current value."
    });
    component["properties"]["shapes"] = json!({
        "type":"object","maxProperties":rot_scene::shapes::MAX_SHAPES,
        "additionalProperties":{"type":"number","minimum":0,"maximum":1},
        "description":"Mesh Renderer. Blend shape weights by name. Omit when replacing to keep the current ones."
    });
    component["properties"]["cast_shadows"] = json!({
        "enum":["on","off","shadows_only"],
        "description":"Mesh Renderer. off draws without a shadow; shadows_only casts one without drawing. Omit when replacing to keep the current value."
    });
    component["properties"]["static"] = json!({
        "type":"boolean",
        "description":"Mesh Renderer. Marks scenery that does not move; scene_lighting_bake bakes its sky and bounce light. Omit when replacing to keep the current value."
    });
    component["properties"]["placements"] = json!({
        "type":"array","maxItems":rot_scene::foliage::MAX_PLACEMENTS,
        "description":"Foliage local [x,y,z,yaw,scale] tuples. Omit when replacing to preserve them.",
        "items":{"type":"array","minItems":5,"maxItems":5,"items":{"type":"number"}}
    });
    let brush = object_schema(
        json!({
            "mode":{"enum":["paint","erase"]},
            "center":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}},
            "radius":{"type":"number","minimum":0.001,"maximum":rot_scene::foliage::MAX_BRUSH_RADIUS},
            "count":{"type":"integer","minimum":1,"maximum":rot_scene::foliage::MAX_STAMP_COUNT},
            "seed":{"type":"integer","minimum":0,"maximum":u32::MAX}
        }),
        vec!["mode", "center", "radius"],
    );
    let audio = json!({
    "clip":{"type":["string","null"]},"bus":id,"volume":{"type":"number"},"pitch":{"type":"number"},
            "looping":{"type":"boolean"},"play_on_start":{"type":"boolean"},
            "spatial_blend":{"type":"number"},"min_distance":{"type":"number"},"max_distance":{"type":"number"},
            "rolloff":{"enum":["logarithmic","linear"]}
    });
    component["properties"]
        .as_object_mut()
        .unwrap()
        .extend(match audio {
            Value::Object(fields) => fields,
            _ => unreachable!(),
        });
    // One shape for both: the advertised list keeps one copy of a field.
    let layer = json!({"type":"string","minLength":1,"maxLength":128,"description":"Exact name from project_physics, or a Tilemap layer."});
    let edit = json!({"oneOf":[
        object_schema(json!({"operation":{"enum":["add","replace"]},"object_id":id,"component":component}),vec!["operation","object_id","component"]),
        object_schema(json!({"operation":{"const":"stamp_foliage"},"object_id":id,"component_id":id,"brush":brush}),vec!["operation","object_id","component_id","brush"]),
        object_schema(json!({"operation":{"const":"paint_tiles"},"object_id":id,"component_id":id,
            "cells":{"type":"array","description":"[x,y,tile]; tile 0 erases.","maxItems":4096,"items":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0}}},
            "fill":{"type":"array","description":"[x0,y0,x1,y1,tile].","minItems":5,"maxItems":5,"items":{"type":"integer","minimum":0}},
            "flood":{"type":"array","description":"[x,y,tile], alone: sets the cells joined side by side to (x,y) that hold its tile, like the Tile Palette's Fill.","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":0}},
            "rule_tile":{"type":"string","description":"Rule tile name: non-zero tiles paint it."},"layer":layer}),vec!["operation","object_id","component_id"]),
        object_schema(json!({"operation":{"const":"remove"},"object_id":id,"component_id":id}),vec!["operation","object_id","component_id"]),
        object_schema(json!({"operation":{"const":"aim_spot_at_object"},"object_id":id,"component_id":id,"target_object_id":id}),vec!["operation","object_id","component_id","target_object_id"]),
        object_schema(json!({"operation":{"const":"aim_directional_at_object"},"object_id":id,"component_id":id,"target_object_id":id}),vec!["operation","object_id","component_id","target_object_id"]),
        object_schema(json!({"operation":{"const":"create_and_bind_box_sensor"},"object_id":id,"component_id":id,"property_name":id,"sensor_object_id":id}),vec!["operation","object_id","component_id","property_name"]),
        object_schema(json!({"operation":{"const":"fit_box_to_mesh"},"object_id":id,"component_id":id,"renderer_component_id":id}),vec!["operation","object_id","component_id"]),
        object_schema(json!({"operation":{"const":"fit_capsule_to_mesh"},"object_id":id,"component_id":id,"renderer_component_id":id}),vec!["operation","object_id","component_id"]),
        object_schema(json!({"operation":{"const":"fit_sphere_to_mesh"},"object_id":id,"component_id":id,"renderer_component_id":id}),vec!["operation","object_id","component_id"]),
        object_schema(json!({"operation":{"const":"set_script_number"},"object_id":id,"component_id":id,"name":id,"value":{"anyOf":[{"type":["number","null"]},{"type":"array","items":{"type":"number"},"maxItems":64,"description":"A list of numbers, declared { \"number\", ... }."}]}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_bool"},"object_id":id,"component_id":id,"name":id,"value":{"type":["boolean","null"]}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_vec3"},"object_id":id,"component_id":id,"name":id,"value":{"type":["array","null"],"items":{"type":"number"},"minItems":3,"maxItems":3}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_text"},"object_id":id,"component_id":id,"name":id,"value":{"type":["string","null"],"maxLength":1024}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_text_list"},"object_id":id,"component_id":id,"name":id,"value":{"type":["array","null"],"items":{"type":"string","maxLength":1024},"maxItems":64}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_curve"},"object_id":id,"component_id":id,"name":id,"value":{"type":["object","null"],"description":"{keys:[{time,value,ease}]}: 1 to 64 keys, times rising; ease linear, ease_in, ease_out, smooth or step.","required":["keys"],"properties":{"keys":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","required":["time","value"],"properties":{"time":{"type":"number"},"value":{"type":"number"},"ease":{"enum":["linear","ease_in","ease_out","smooth","step"]}}}}}}}),vec!["operation","object_id","component_id","name","value"]),
        object_schema(json!({"operation":{"const":"set_script_reference"},"object_id":id,"component_id":id,"name":id,"reference_kind":{"enum":["object","asset","prefab","scene","sound"]},"value":{"anyOf":[id,{"type":"string","minLength":1,"maxLength":255,"description":"A scene reference names a saved scene file, such as room.scene.json."},{"type":"null"},{"type":"array","maxItems":64,"items":{"type":["string","null"],"minLength":1,"maxLength":255},"description":"A list of references, declared { \"object\" } and so on (not sound); null is an empty entry."}]}}),vec!["operation","object_id","component_id","name","reference_kind","value"]),
        object_schema(json!({"operation":{"const":"set_tags"},"object_id":id,"tags":{"type":"array","uniqueItems":true,"items":{"type":"string","minLength":1,"maxLength":128}}}),vec!["operation","object_id","tags"]),
        object_schema(json!({"operation":{"const":"set_layer"},"object_id":id,"layer":layer}),vec!["operation","object_id","layer"]),
        object_schema(json!({"operation":{"const":"set_enabled"},"object_id":id,"component_id":id,"enabled":{"type":"boolean"}}),vec!["operation","object_id","component_id","enabled"])
    ]});
    [
        json!({"name":"scene_components_inspect","description":"",
            "inputSchema":object_schema(json!({"object_id":id,"component_id":id,"offset":offset,"placements_offset":offset}), vec!["object_id"]),
            "annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":"scene_components_edit","description":"",
            "inputSchema":object_schema(json!({"expected_session_token":{"type":"string","minLength":1,"maxLength":256},
                "expected_revision":offset,"expected_asset_revision":{
                    "type":"string","pattern":"^(0|[1-9][0-9]*)$",
                    "description":"Pass the current asset revision from asset_inspect when stamping foliage or changing imported component references."
                },"edits":{"type":"array","minItems":1,"maxItems":64,"items":edit}}),
                vec!["expected_session_token","expected_revision","edits"]),
            "annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

fn edit_operations(items: &Value) -> impl Iterator<Item = (&Value, &Value)> {
    items["oneOf"]
        .as_array()
        .expect("component edit variants")
        .iter()
        .flat_map(|variant| {
            let token = &variant["properties"]["operation"];
            let names = token["enum"]
                .as_array()
                .map_or_else(|| std::slice::from_ref(&token["const"]), Vec::as_slice);
            names.iter().map(move |name| (name, variant))
        })
}

pub(super) fn advertised_edit_items(items: &Value) -> Value {
    let mut fields: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut names = Vec::new();
    for (operation, variant) in edit_operations(items) {
        names.push(operation.clone());
        for (name, field) in variant["properties"].as_object().expect("edit fields") {
            let schema = match name.as_str() {
                "operation" => continue,
                "component" => json!({
                    "type":"object","required":field["required"],"properties":{
                        "id":field["properties"]["id"],"enabled":field["properties"]["enabled"],
                        "type":{"type":"string"}
                    }
                }),
                "brush" => json!({"type":"object"}),
                _ => field.clone(),
            };
            let shapes = fields.entry(name.clone()).or_default();
            if !shapes.contains(&schema) {
                shapes.push(schema);
            }
        }
    }
    // A shared field can take a different shape for each operation.
    let mut properties: Map<String, Value> = fields
        .into_iter()
        .map(|(name, mut shapes)| {
            let schema = if shapes.len() == 1 {
                shapes.pop().expect("one field schema")
            } else {
                json!({"anyOf":shapes})
            };
            (name, schema)
        })
        .collect();
    properties.insert("operation".into(), json!({"enum":names}));
    object_schema(Value::Object(properties), vec!["operation", "object_id"])
}

pub(super) fn describe_edit_items(items: &Value, operation: &str) -> Option<Value> {
    let (_, variant) = edit_operations(items).find(|(name, _)| *name == operation)?;
    let mut variant = variant.clone();
    variant["properties"]["operation"] = json!({"const":operation});
    Some(variant)
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let id = |value: &Value| {
        value
            .as_str()
            .is_some_and(|id| rot_scene::validate_id(id).is_ok())
    };
    if name == "scene_components_inspect" {
        return exact_keys(
            map,
            &["object_id"],
            &["component_id", "offset", "placements_offset"],
        ) && args.get("placements_offset").is_none_or(canonical_u64)
            && (!map.contains_key("placements_offset") || map.contains_key("component_id"))
            && id(&args["object_id"])
            && args.get("component_id").is_none_or(id)
            && args.get("offset").is_none_or(canonical_u64)
            && !(map.contains_key("component_id") && map.contains_key("offset"));
    }
    exact_keys(
        map,
        &["expected_session_token", "expected_revision", "edits"],
        &["expected_asset_revision"],
    ) && args["expected_session_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty() && token.len() <= 256)
        && canonical_u64(&args["expected_revision"])
        && args
            .get("expected_asset_revision")
            .is_none_or(canonical_u64)
        && args["edits"].as_array().is_some_and(|edits| {
            (1..=64).contains(&edits.len())
                && edits.iter().all(|edit| {
                    id(&edit["object_id"])
                        && edit
                            .as_object()
                            .is_some_and(|op| match edit["operation"].as_str() {
                                Some("add" | "replace") => {
                                    exact_keys(op, &["operation", "object_id", "component"], &[])
                                        && id(&edit["component"]["id"])
                                        && serde_json::from_value::<
                                            rot_scene::component_scene::ComponentInstance,
                                        >(
                                            edit["component"].clone()
                                        )
                                        .is_ok()
                                }
                                Some("stamp_foliage") => {
                                    edits.len() == 1
                                        && args
                                            .get("expected_asset_revision")
                                            .is_some_and(canonical_u64)
                                        && exact_keys(
                                            op,
                                            &["operation", "object_id", "component_id", "brush"],
                                            &[],
                                        )
                                        && id(&edit["component_id"])
                                        && serde_json::from_value::<rot_scene::foliage::Brush>(
                                            edit["brush"].clone(),
                                        )
                                        .is_ok_and(|brush| brush.validate().is_ok())
                                }
                                Some("paint_tiles") => {
                                    edits.len() == 1
                                        && exact_keys(
                                            op,
                                            &["operation", "object_id", "component_id"],
                                            &["cells", "fill", "flood", "rule_tile", "layer"],
                                        )
                                        && id(&edit["component_id"])
                                        && paint_tiles(op)
                                }
                                Some("remove") => {
                                    exact_keys(op, &["operation", "object_id", "component_id"], &[])
                                        && id(&edit["component_id"])
                                }
                                Some("aim_spot_at_object" | "aim_directional_at_object") => {
                                    edits.len() == 1
                                        && exact_keys(
                                            op,
                                            &[
                                                "operation",
                                                "object_id",
                                                "component_id",
                                                "target_object_id",
                                            ],
                                            &[],
                                        )
                                        && id(&edit["component_id"])
                                        && id(&edit["target_object_id"])
                                }
                                Some("create_and_bind_box_sensor") => {
                                    edits.len() == 1
                                        && exact_keys(
                                            op,
                                            &[
                                                "operation",
                                                "object_id",
                                                "component_id",
                                                "property_name",
                                            ],
                                            &["sensor_object_id"],
                                        )
                                        && id(&edit["component_id"])
                                        && id(&edit["property_name"])
                                        && edit.get("sensor_object_id").is_none_or(id)
                                }
                                Some(
                                    "fit_box_to_mesh"
                                    | "fit_sphere_to_mesh"
                                    | "fit_capsule_to_mesh",
                                ) => {
                                    edits.len() == 1
                                        && exact_keys(
                                            op,
                                            &["operation", "object_id", "component_id"],
                                            &["renderer_component_id"],
                                        )
                                        && id(&edit["component_id"])
                                        && edit.get("renderer_component_id").is_none_or(id)
                                }
                                Some(
                                    operation @ ("set_script_number"
                                    | "set_script_bool"
                                    | "set_script_vec3"
                                    | "set_script_text"
                                    | "set_script_text_list"),
                                ) => {
                                    exact_keys(
                                        op,
                                        &[
                                            "operation",
                                            "object_id",
                                            "component_id",
                                            "name",
                                            "value",
                                        ],
                                        &[],
                                    ) && id(&edit["component_id"])
                                        && id(&edit["name"])
                                        && (edit["value"].is_null()
                                            || match operation {
                                                "set_script_bool" => edit["value"].is_boolean(),
                                                "set_script_text" => {
                                                    edit["value"].as_str().is_some_and(|text| {
                                                        text.len()
                                                            <= rot_scene::MAX_PROPERTY_TEXT_BYTES
                                                    })
                                                }
                                                "set_script_text_list" => edit["value"]
                                                    .as_array()
                                                    .is_some_and(|entries| {
                                                        entries.len()
                                                            <= rot_scene::MAX_PROPERTY_LIST_ENTRIES
                                                            && entries.iter().all(|entry| {
                                                                entry.as_str().is_some_and(|text| {
                                                                    text.len()
                                                            <= rot_scene::MAX_PROPERTY_TEXT_BYTES
                                                                })
                                                            })
                                                    }),
                                                "set_script_number" if edit["value"].is_array() => {
                                                    edit["value"].as_array().is_some_and(
                                                        |entries| {
                                                            entries.len()
                                                            <= rot_scene::MAX_PROPERTY_LIST_ENTRIES
                                                            && entries.iter().all(|entry| {
                                                                entry
                                                                    .as_f64()
                                                                    .is_some_and(f64::is_finite)
                                                            })
                                                        },
                                                    )
                                                }
                                                "set_script_vec3" => {
                                                    edit["value"].as_array().is_some_and(|axes| {
                                                        axes.len() == 3
                                                            && axes.iter().all(|axis| {
                                                                axis.as_f64()
                                                                    .is_some_and(f64::is_finite)
                                                            })
                                                    })
                                                }
                                                _ => edit["value"]
                                                    .as_f64()
                                                    .is_some_and(f64::is_finite),
                                            })
                                }
                                Some("set_script_curve") => {
                                    exact_keys(
                                        op,
                                        &[
                                            "operation",
                                            "object_id",
                                            "component_id",
                                            "name",
                                            "value",
                                        ],
                                        &[],
                                    ) && id(&edit["component_id"])
                                        && id(&edit["name"])
                                        && (edit["value"].is_null()
                                            || serde_json::from_value::<rot_scene::Curve>(
                                                edit["value"].clone(),
                                            )
                                            .is_ok_and(|curve| curve.validate().is_ok()))
                                }
                                Some("set_script_reference") => {
                                    exact_keys(
                                        op,
                                        &[
                                            "operation",
                                            "object_id",
                                            "component_id",
                                            "name",
                                            "reference_kind",
                                            "value",
                                        ],
                                        &[],
                                    ) && id(&edit["component_id"])
                                        && id(&edit["name"])
                                        && matches!(
                                            edit["reference_kind"].as_str(),
                                            Some("object" | "asset" | "prefab" | "scene" | "sound")
                                        )
                                        && (edit["value"].is_null()
                                            || reference_entry(
                                                &edit["reference_kind"],
                                                &edit["value"],
                                            )
                                            || (edit["reference_kind"] != "sound"
                                                && edit["value"].as_array().is_some_and(
                                                    |entries| {
                                                        entries.len()
                                                            <= rot_scene::MAX_PROPERTY_LIST_ENTRIES
                                                            && entries.iter().all(|entry| {
                                                                entry.is_null()
                                                                    || reference_entry(
                                                                        &edit["reference_kind"],
                                                                        entry,
                                                                    )
                                                            })
                                                    },
                                                )))
                                }
                                Some("set_tags") => {
                                    exact_keys(op, &["operation", "object_id", "tags"], &[])
                                        && edit["tags"].as_array().is_some_and(|tags| {
                                            tags.iter().all(|tag| {
                                                tag.as_str().is_some_and(|tag| {
                                                    !tag.trim().is_empty()
                                                        && tag.len() <= 128
                                                        && !tag.chars().any(char::is_control)
                                                })
                                            })
                                        })
                                }
                                Some("set_layer") => {
                                    exact_keys(op, &["operation", "object_id", "layer"], &[])
                                        && edit["layer"].as_str().is_some_and(|name| {
                                            !name.is_empty()
                                                && name.len() <= 128
                                                && name.trim() == name
                                                && !name.chars().any(char::is_control)
                                        })
                                }
                                Some("set_enabled") => {
                                    exact_keys(
                                        op,
                                        &["operation", "object_id", "component_id", "enabled"],
                                        &[],
                                    ) && id(&edit["component_id"])
                                        && edit["enabled"].is_boolean()
                                }
                                _ => false,
                            })
                })
        })
}

/// `cells` holds up to 4096 `[x, y, tile]` and `fill` is `[x0, y0, x1, y1, tile]`;
/// one of them is present, or `flood` `[x, y, tile]` alone. Ranges against the
/// map are checked by the editor. `rule_tile` and `layer` are names,
/// checked there too.
fn paint_tiles(op: &serde_json::Map<String, Value>) -> bool {
    let named = |key: &str, most: usize| {
        op.get(key).is_none_or(|name| {
            name.as_str()
                .is_some_and(|name| (1..=most).contains(&name.len()))
        })
    };
    if !named("rule_tile", 64) || !named("layer", 128) {
        return false;
    }
    let numbers = |value: &Value, len: usize| {
        value.as_array().is_some_and(|items| {
            items.len() == len
                && items
                    .iter()
                    .all(|item| item.as_u64().is_some_and(|n| n <= u64::from(u16::MAX)))
        })
    };
    if let Some(flood) = op.get("flood") {
        return !op.contains_key("cells") && !op.contains_key("fill") && numbers(flood, 3);
    }
    (op.contains_key("cells") || op.contains_key("fill"))
        && op.get("cells").is_none_or(|cells| {
            cells.as_array().is_some_and(|cells| {
                cells.len() <= 4096 && cells.iter().all(|cell| numbers(cell, 3))
            })
        })
        && op.get("fill").is_none_or(|fill| numbers(fill, 5))
}

/// The first edit field `valid` refuses that the schema accepts: an ID that
/// is not one (often a display name), or a component that does not read.
pub(super) fn hint(args: &Value) -> Option<String> {
    let edits = args["edits"].as_array()?;
    edits.iter().take(64).enumerate().find_map(|(index, edit)| {
        let path = format!("arguments.edits[{index}]");
        let fields = [
            "object_id",
            "component_id",
            "target_object_id",
            "renderer_component_id",
            "sensor_object_id",
            "property_name",
            "name",
        ];
        if let Some(field) = fields.iter().find(|field| {
            edit[**field]
                .as_str()
                .is_some_and(|id| rot_scene::validate_id(id).is_err())
        }) {
            return Some(format!(
                "{path}.{field} is not an ID: use 1 to 128 ASCII letters, digits, -, _ or . \
                 as scene_components_inspect lists them."
            ));
        }
        if matches!(edit["operation"].as_str(), Some("add" | "replace")) {
            let error = serde_json::from_value::<rot_scene::component_scene::ComponentInstance>(
                edit["component"].clone(),
            )
            .err()?;
            let error: String = error.to_string().chars().take(240).collect();
            return Some(format!("{path}.component: {error}"));
        }
        None
    })
}

/// tools/list shows the edit operations' fields merged, so a client may send
/// `property_name` (create_and_bind_box_sensor's field) for a script
/// property; read it as `name`.
pub(super) fn accept_property_name(args: &mut Value) {
    for edit in args["edits"].as_array_mut().into_iter().flatten() {
        let script = edit["operation"]
            .as_str()
            .is_some_and(|operation| operation.starts_with("set_script_"));
        if let Some(edit) = edit
            .as_object_mut()
            .filter(|edit| script && !edit.contains_key("name"))
        {
            if let Some(name) = edit.remove("property_name") {
                edit.insert("name".into(), name);
            }
        }
    }
}

/// One reference: a stable ID, or a scene's file name.
fn reference_entry(kind: &Value, value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        rot_scene::validate_id(text).is_ok()
            || (kind == "scene" && rot_scene::validate_scene_file(text).is_ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_paints_are_single_edits_with_capped_cells_or_a_fill() {
        let edit = |fields: Value| {
            let mut edit =
                json!({"operation":"paint_tiles","object_id":"map","component_id":"tiles"});
            edit.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            json!({"expected_session_token":"session","expected_revision":"1","edits":[edit]})
        };
        assert!(valid(
            "scene_components_edit",
            &edit(json!({"cells":[[0,0,1],[3,2,0]]}))
        ));
        assert!(valid(
            "scene_components_edit",
            &edit(json!({"fill":[0,0,15,0,2]}))
        ));
        assert!(!valid("scene_components_edit", &edit(json!({}))));
        assert!(valid(
            "scene_components_edit",
            &edit(json!({"flood":[3,2,4]}))
        ));
        // A rule tile name goes with cells, a fill or a flood.
        for named in [
            json!({"rule_tile":"ground","cells":[[0,0,1]]}),
            json!({"rule_tile":"ground","fill":[0,0,3,0,1]}),
            json!({"rule_tile":"ground","flood":[3,2,1]}),
            json!({"layer":"Foreground","cells":[[0,0,1]]}),
            json!({"layer":"Decoration","rule_tile":"ground","flood":[3,2,1]}),
        ] {
            assert!(valid("scene_components_edit", &edit(named)));
        }
        // The layer field is the one set_layer uses, so the list stays small.
        let variants = &list()[1]["inputSchema"]["properties"]["edits"]["items"]["oneOf"];
        let layer_of = |operation: &str| {
            variants
                .as_array()
                .unwrap()
                .iter()
                .find(|variant| variant["properties"]["operation"]["const"] == operation)
                .unwrap()["properties"]["layer"]
                .clone()
        };
        assert_eq!(layer_of("paint_tiles"), layer_of("set_layer"));
        for refused in [
            json!({"flood":[3,2]}),
            json!({"flood":[3,2,-1]}),
            json!({"flood":[0,0,1],"fill":[0,0,1,1,1]}),
            json!({"rule_tile":3,"cells":[[0,0,1]]}),
            json!({"rule_tile":"","cells":[[0,0,1]]}),
            json!({"rule_tile":"ground"}),
            json!({"layer":"","cells":[[0,0,1]]}),
            json!({"layer":2,"cells":[[0,0,1]]}),
        ] {
            assert!(!valid("scene_components_edit", &edit(refused)));
        }
        assert!(!valid(
            "scene_components_edit",
            &edit(json!({"cells":[[0,0]]}))
        ));
        assert!(!valid(
            "scene_components_edit",
            &edit(json!({"cells":[[0,-1,1]]}))
        ));
        assert!(!valid(
            "scene_components_edit",
            &edit(json!({"fill":[0,0,1,1]}))
        ));
        assert!(!valid(
            "scene_components_edit",
            &edit(json!({"cells":[], "brush":{}}))
        ));
        let many = vec![json!([0, 0, 1]); 4097];
        assert!(!valid(
            "scene_components_edit",
            &edit(json!({"cells":many}))
        ));
        let mut two = edit(json!({"fill":[0,0,0,0,1]}));
        let first = two["edits"][0].clone();
        two["edits"].as_array_mut().unwrap().push(first);
        assert!(!valid("scene_components_edit", &two));
    }

    #[test]
    fn foliage_stamps_are_guarded_single_edits_and_inspection_pages() {
        let mut args = json!({
            "expected_session_token":"session","expected_revision":"1","expected_asset_revision":"2",
            "edits":[{"operation":"stamp_foliage","object_id":"grove","component_id":"leaves",
                "brush":{"mode":"paint","center":[2,-3],"radius":4,"count":16,"seed":7}}]
        });
        assert!(valid("scene_components_edit", &args));
        let first = args["edits"][0].clone();
        args["edits"].as_array_mut().unwrap().push(first);
        assert!(!valid("scene_components_edit", &args));
        args["edits"].as_array_mut().unwrap().pop();
        args.as_object_mut()
            .unwrap()
            .remove("expected_asset_revision");
        assert!(!valid("scene_components_edit", &args));
        assert!(valid(
            "scene_components_inspect",
            &json!({
                "object_id":"grove","component_id":"leaves","placements_offset":"32"
            })
        ));
        assert!(!valid(
            "scene_components_inspect",
            &json!({
                "object_id":"grove","placements_offset":"32"
            })
        ));
    }

    #[test]
    fn component_edit_advertises_light_and_joint_kind_shapes() {
        let [_, edit] = list();
        let properties = &edit["inputSchema"]["properties"]["edits"]["items"]["oneOf"][0]
            ["properties"]["component"]["properties"];
        assert_eq!(properties["kind"]["type"], json!(["object", "string"]));
        assert!(valid(
            "scene_components_edit",
            &json!({
                "expected_session_token":"s:1", "expected_revision":"1",
                "edits":[{"operation":"add", "object_id":"arm", "component":{
                    "id":"pivot", "enabled":true, "type":"joint", "kind":"hinge"
                }}]
            })
        ));
    }

    #[test]
    fn collision_layer_wire_accepts_exact_names() {
        let mut request = json!({
            "expected_session_token":"session", "expected_revision":"1",
            "edits":[{"operation":"set_layer","object_id":"body","layer":"Ground Cover"}]
        });
        let check = |args: &Value| valid("scene_components_edit", args);
        assert!(check(&request));
        for layer in [
            json!(null),
            json!(7),
            json!(""),
            json!(" Ground"),
            json!("Bad\nName"),
        ] {
            request["edits"][0]["layer"] = layer;
            assert!(!check(&request));
        }
        let [_, edit] = list();
        let variants = edit["inputSchema"]["properties"]["edits"]["items"]["oneOf"]
            .as_array()
            .unwrap();
        let layer = variants
            .iter()
            .find(|variant| variant["properties"]["operation"]["const"] == "set_layer")
            .unwrap();
        assert_eq!(
            layer["required"],
            json!(["operation", "object_id", "layer"])
        );
        assert_eq!(layer["properties"]["layer"]["type"], "string");
    }

    #[test]
    fn animator_blend_and_single_clip_states_are_accepted_by_the_adapter() {
        let request = json!({
            "expected_session_token":"session","expected_revision":"1","expected_asset_revision":"2",
            "edits":[{"operation":"replace","object_id":"rig","component":{
                "type":"animator","id":"animator","enabled":true,
                "binding":{"clip":"idle","looping":true,"targets":{"Bone":"bone"}},
                "state_machine":{
                    "entry_state":"Locomotion",
                    "parameters":{"speed":{"type":"float"}},
                    "states":[
                        {"name":"Locomotion","blend":{"parameter":"speed","children":[
                            {"clip":"idle","threshold":0},{"clip":"run","threshold":1}
                        ]},"events":[{"name":"footstep","time":0.5,"clip":"run"}]},
                        {"name":"Jump","clip":"jump","looping":false}
                    ]
                }
            }}]
        });
        assert!(valid("scene_components_edit", &request));
    }

    #[test]
    fn animator_layers_are_discoverable_and_typed() {
        let mut server = super::super::tests::ready();
        let describe = |server: &mut _, name: &str| {
            super::super::tool_catalog::handle(
                server,
                &json!({"action":"describe","name":name}),
                &mut |_, _| panic!("describing a tool should not call the editor"),
            )
        };
        let edit = describe(&mut server, "scene_components_edit");
        let variants = edit["result"]["inputSchema"]["properties"]["edits"]["items"]["oneOf"]
            .as_array()
            .unwrap();
        let replace = variants
            .iter()
            .find(|variant| variant["properties"]["operation"]["enum"] == json!(["add", "replace"]))
            .unwrap();
        let layers = &replace["properties"]["component"]["properties"]["state_machine"]
            ["properties"]["layers"];
        assert_eq!(layers["maxItems"], rot_scene::MAX_ANIMATOR_LAYERS);
        let item = &layers["items"];
        assert_eq!(
            item["required"],
            json!(["name", "clip", "mask_root", "weight"])
        );
        assert_eq!(item["additionalProperties"], false);
        assert_eq!(item["properties"]["weight"]["minimum"], 0);
        assert_eq!(item["properties"]["weight"]["maximum"], 1);
        assert_eq!(
            item["properties"]["weight_parameter"]["anyOf"][0]["type"],
            "string"
        );
        let topic = describe(&mut server, "topic:components");
        assert_eq!(
            topic["result"]["components"]["animator"]["state_machine"]["layers"],
            *layers
        );

        let mut request = json!({
            "expected_session_token":"session","expected_revision":"1","expected_asset_revision":"2",
            "edits":[{"operation":"replace","object_id":"rig","component":{
                "type":"animator","id":"animator","enabled":true,
                "binding":{"clip":"run","looping":true,"targets":{"Rig/Shoulder":"shoulder"}},
                "state_machine":{
                    "entry_state":"Run",
                    "parameters":{"wave":{"type":"float"}},
                    "states":[{"name":"Run","clip":"run"}],
                    "layers":[{"name":"Wave","clip":"wave","mask_root":"Rig/Shoulder",
                        "weight":0.5,"weight_parameter":"wave"}]
                }
            }}]
        });
        let check = |request: &Value| valid("scene_components_edit", request);
        assert!(check(&request));
        let layer = "/edits/0/component/state_machine/layers/0";
        let mut shape = request.pointer(layer).unwrap().clone();
        for (key, value) in [
            ("weight", json!("0.5")),
            ("mask_root", json!(42)),
            ("weight_parameter", json!(true)),
            ("mask", json!("Rig/Shoulder")),
        ] {
            let mut malformed = shape.clone();
            malformed[key] = value;
            *request.pointer_mut(layer).unwrap() = malformed;
            assert!(!check(&request), "{key}");
        }
        shape.as_object_mut().unwrap().remove("weight");
        *request.pointer_mut(layer).unwrap() = shape;
        assert!(!check(&request));
    }

    #[test]
    fn two_parameter_trees_and_additive_layers_are_typed_in_the_expanded_schema() {
        let mut request = json!({
            "expected_session_token":"session","expected_revision":"1","expected_asset_revision":"2",
            "edits":[{"operation":"replace","object_id":"rig","component":{
                "type":"animator","id":"animator","enabled":true,
                "binding":{"clip":"idle","looping":true,"targets":{"Rig/Torso":"torso"}},
                "state_machine":{
                    "entry_state":"Move",
                    "parameters":{"move_x":{"type":"float"},"move_y":{"type":"float"}},
                    "states":[{"name":"Move","blend":{"parameter":"move_x","parameter_y":"move_y",
                        "children":[{"clip":"idle","threshold":0},
                            {"clip":"walk","threshold":0,"threshold_y":1},
                            {"clip":"strafe","threshold":1}]}}],
                    "layers":[{"name":"Breathe","clip":"breathe","mask_root":"Rig/Torso",
                        "weight":1,"blending":"additive","reference_time":0.5}]
                }
            }}]
        });
        let check = |request: &Value| valid("scene_components_edit", request);
        assert!(check(&request));
        let machine = "/edits/0/component/state_machine";
        for (pointer, value) in [
            ("/layers/0/blending", json!("multiply")),
            ("/layers/0/reference_time", json!("0.5")),
            ("/states/0/blend/parameter_y", json!(3)),
            ("/states/0/blend/children/1/threshold_y", json!("1")),
        ] {
            let mut malformed = request.clone();
            *malformed
                .pointer_mut(&format!("{machine}{pointer}"))
                .unwrap() = value;
            assert!(!check(&malformed), "{pointer}");
        }
        request["edits"][0]["component"]["state_machine"]["layers"][0]
            .as_object_mut()
            .unwrap()
            .remove("blending");
        assert!(check(&request));
    }

    #[test]
    fn script_vec3_wire_requires_three_numbers_or_explicit_null() {
        let mut request = json!({
            "expected_session_token":"s:1", "expected_revision":"7",
            "edits":[{"operation":"set_script_vec3","object_id":"object","component_id":"script",
                "name":"offset","value":[1,-2,3.5]}]
        });
        let check = |args: &Value| valid("scene_components_edit", args);
        assert!(check(&request));
        request["edits"][0]["value"] = Value::Null;
        assert!(check(&request));
        for invalid in [
            json!([1, 2]),
            json!([1, 2, 3, 4]),
            json!([1, 2, false]),
            json!(0),
            json!({"x":1,"y":2,"z":3}),
        ] {
            request["edits"][0]["value"] = invalid;
            assert!(!check(&request));
        }
        request["edits"][0].as_object_mut().unwrap().remove("value");
        assert!(!check(&request));
    }

    #[test]
    fn local_light_shadow_payload_validates() {
        let local_shadow = json!({
            "expected_session_token": "s:1",
            "expected_revision": "1",
            "edits": [
                {
                    "operation": "replace",
                    "object_id": "lamp",
                    "component": {
                        "id": "spot",
                        "enabled": true,
                        "type": "light",
                        "color": [1.0, 0.9, 0.8],
                        "intensity": 4.0,
                        "kind": {
                            "type": "spot",
                            "range": 12.0,
                            "inner_degrees": 12.0,
                            "outer_degrees": 35.0,
                            "shadow": {
                                "enabled": true,
                                "depth_bias_texels": 0.25,
                                "normal_bias_texels": 0.1
                            }
                        }
                    }
                },
                {
                    "operation": "replace",
                    "object_id": "bulb",
                    "component": {
                        "id": "point",
                        "enabled": true,
                        "type": "light",
                        "color": [1.0, 1.0, 1.0],
                        "intensity": 2.0,
                        "kind": {
                            "type": "point",
                            "range": 8.0,
                            "shadow": {
                                "enabled": true,
                                "depth_bias_texels": 0.2,
                                "normal_bias_texels": 0.0
                            }
                        }
                    }
                }
            ]
        });
        assert!(valid("scene_components_edit", &local_shadow));
    }

    #[test]
    fn chase_view_is_discoverable_and_a_generic_camera_replace_is_typed() {
        let mut server = super::super::tests::ready();
        let description = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":"scene_components_edit"}),
            &mut |_, _| panic!("a tool description does not contact the editor"),
        );
        let schema = &description["result"]["inputSchema"]["properties"]["edits"]["items"]["oneOf"]
            [0]["properties"]["component"]["properties"]["view"]["anyOf"][0];
        let request = |view: Value| {
            json!({
                "expected_session_token":"scene","expected_revision":"3","edits":[
                    {"operation":"replace","object_id":"rig","component":{
                        "id":"chase-view","enabled":true,"type":"camera","view":view
                    }}
                ]
            })
        };
        let view = schema["examples"][0].clone();
        assert!(valid("scene_components_edit", &request(view.clone())));
        let mut missing = view;
        missing.as_object_mut().unwrap().remove("target");
        assert!(!valid("scene_components_edit", &request(missing)));
        assert!(valid(
            "scene_components_edit",
            &request(json!({
                "type":"transform_perspective","vertical_fov_degrees":45
            }))
        ));
        assert!(valid(
            "scene_components_edit",
            &request(json!({
                "anchor":{"type":"fixed","position":[0,0,0]},"yaw":0,"pitch":0,
                "distance":4,"vertical_fov_degrees":45
            }))
        ));
    }

    #[test]
    fn navigation_link_schema_matches_the_typed_edit() {
        let tools = list();
        let fields = &tools[1]["inputSchema"]["properties"]["edits"]["items"]["oneOf"][0]
            ["properties"]["component"]["properties"];
        assert!(fields["type"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("nav_link")));
        assert_eq!(fields["start"]["minItems"], 3);
        assert_eq!(fields["end"]["maxItems"], 3);
        assert_eq!(fields["bidirectional"]["type"], "boolean");
        assert_eq!(fields["arc_height"]["minimum"], 0);
        let mut edit = json!({"expected_session_token":"scene","expected_revision":"0","edits":[
            {"operation":"add","object_id":"bridge","component":{"id":"crossing","enabled":true,"type":"nav_link",
                "start":[-2,0,0],"end":[2,0,0],"bidirectional":true,"arc_height":1}}
        ]});
        assert!(valid("scene_components_edit", &edit));
        edit["edits"][0]["component"]["start"] = json!([-2, 0]);
        assert!(!valid("scene_components_edit", &edit));
    }

    #[test]
    fn behavior_tree_is_discoverable_and_accepted_by_generic_edits() {
        let tools = list();
        let component = &tools[1]["inputSchema"]["properties"]["edits"]["items"]["oneOf"][0]
            ["properties"]["component"]["properties"];
        assert!(component["type"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "behavior_tree"));
        let request = json!({"expected_session_token":"scene","expected_revision":"0","edits":[
            {"operation":"add","object_id":"guard","component":{
                "id":"guard-nav", "enabled":true,"type":"nav_agent"
            }},
            {"operation":"add","object_id":"guard","component":{
                "id":"guard-tree", "enabled":true, "type":"behavior_tree",
                "blackboard":[{"name":"target","type":"object"}],
                "root":{"type":"selector","children":[
                    {"type":"sequence","children":[
                        {"type":"can_see","tag":"visitor","distance":8,"store":"target"},
                        {"type":"move_to","key":"target"}]},
                    {"type":"move_to_tag","tag":"post"}]}
            }}
        ]});
        assert!(valid("scene_components_edit", &request));
    }

    #[test]
    fn ai_controller_graph_is_discoverable_and_accepted_by_generic_edits() {
        let tools = list();
        let component = &tools[1]["inputSchema"]["properties"]["edits"]["items"]["oneOf"][0]
            ["properties"]["component"]["properties"];
        assert!(component["type"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "ai_controller"));
        assert_eq!(
            component["states"]["items"]["properties"]["transitions"]["items"]["properties"]
                ["condition"]["properties"]["type"]["enum"][3],
            "target_within"
        );

        let request = json!({"expected_session_token":"scene","expected_revision":"0","edits":[
            {"operation":"add","object_id":"guard","component":{
                "id":"guard-nav", "enabled":true,"type":"nav_agent"
            }},
            {"operation":"add","object_id":"guard","component":{
                "id":"guard-ai", "enabled":true, "type":"ai_controller", "entry":"patrol",
                "states":[{"id":"patrol","name":"Patrol","action":{"type":"move_to","tag":"post"},
                    "transitions":[{"target":"patrol","condition":{"type":"unreachable"}}]}]
            }}
        ]});
        assert!(valid("scene_components_edit", &request));
    }
}
