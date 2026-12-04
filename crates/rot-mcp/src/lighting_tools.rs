//! Scene Display and background color; the editor owns transactions and authority.
use serde_json::{json, Map, Value};

const TOOLS: &[(&str, &str, &[&str])] = &[(
    "scene_display_set",
    "Edit Scene Display with shared Undo. Omit unchanged fields or use null to reset. Retry the identical request with its original guards only after shader_preparing. Inspect before acting on an unknown outcome.",
    &[],
)];

pub fn supported(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.0 == name)
}

fn fields(name: &str) -> Option<Vec<&'static str>> {
    let mut required = TOOLS.iter().find(|tool| tool.0 == name)?.2.to_vec();
    required.extend(["expected_session_token", "expected_revision"]);
    Some(required)
}

fn vector_schema(minimum: f64, maximum: f64) -> Value {
    json!({"type":"array","minItems":3,"maxItems":3,
        "items":{"type":"number","minimum":minimum,"maximum":maximum}})
}

fn display_schema() -> Value {
    json!({"oneOf":[
        super::object_schema(json!({"type":{"const":"legacy_sdr"}}), vec!["type"]),
        super::object_schema(json!({"type":{"const":"surface_hdr"},
            "exposure_stops":{"type":"number","minimum":-8,"maximum":8,
                "description":"Finite manual exposure in stops;0 is the opt-in starting point. Required in a present Surface HDR value."}}), vec!["type","exposure_stops"])
    ]})
}

fn sky_schema() -> Value {
    let rgb = vector_schema(0.0, 1.0);
    json!({"anyOf":[
        super::object_schema(
            json!({
                "zenith":rgb,
                "horizon":rgb,
                "ground":rgb,
                "intensity":{"type":"number","minimum":0.0,"maximum":8.0},
                "show_backdrop":{"type":"boolean"}
            }),
            vec!["zenith","horizon","ground","intensity"]
        ),
        {"type":"null"}
    ]})
}

fn fog_schema() -> Value {
    let rgb = vector_schema(0.0, 1.0);
    json!({"anyOf":[
        super::object_schema(
            json!({
                "mode":{"enum":["linear","exponential","exponential_squared"]},
                "color":rgb,
                "density":{"type":"number","minimum":0.0,"maximum":1.0},
                "start":{"type":"number","minimum":0.0,"maximum":100000.0},
                "end":{"type":"number","minimum":0.0,"maximum":100000.0},
                "height":{"type":"number","minimum":-10000.0,"maximum":10000.0},
                "height_falloff":{"type":"number","minimum":0.0,"maximum":10.0},
                "max_opacity":{"type":"number","minimum":0.0,"maximum":1.0},
                "sky_affect":{"type":"number","minimum":0.0,"maximum":1.0}
            }),
            vec!["color"]
        ),
        {"type":"null"}
    ]})
}

fn post_process_schema() -> Value {
    json!({"anyOf":[
        super::object_schema(
            json!({
                "anti_aliasing":{"enum":["msaa4x","msaa2x","fxaa","off"]},
                "ssao":super::object_schema(json!({
                    "enabled":{"type":"boolean"},
                    "radius":{"type":"number","minimum":0.05,"maximum":5.0},
                    "intensity":{"type":"number","minimum":0.0,"maximum":4.0},
                    "bias":{"type":"number","minimum":0.0,"maximum":0.5}
                }), vec![]),
                "bloom":super::object_schema(json!({
                    "enabled":{"type":"boolean"},
                    "threshold":{"type":"number","minimum":0.0,"maximum":16.0},
                    "soft_knee":{"type":"number","minimum":0.0,"maximum":1.0},
                    "intensity":{"type":"number","minimum":0.0,"maximum":2.0}
                }), vec![]),
                "grading":super::object_schema(json!({
                    "tonemapper":{"enum":["pbr_neutral","aces_fitted","reinhard","none"]},
                    "saturation":{"type":"number","minimum":0.0,"maximum":2.0},
                    "contrast":{"type":"number","minimum":0.5,"maximum":2.0},
                    "temperature":{"type":"number","minimum":-1.0,"maximum":1.0},
                    "tint":{"type":"number","minimum":-1.0,"maximum":1.0},
                    "vignette":{"type":"number","minimum":0.0,"maximum":1.0}
                }), vec![]),
                "depth_of_field":super::object_schema(json!({
                    "enabled":{"type":"boolean"},
                    "focus_distance":{"type":"number","minimum":0.1,"maximum":1000.0},
                    "focus_range":{"type":"number","minimum":0.0,"maximum":1000.0},
                    "blur":{"type":"number","minimum":0.0,"maximum":1.0}
                }), vec![]),
                "auto_exposure":super::object_schema(json!({
                    "enabled":{"type":"boolean"},
                    "min_stops":{"type":"number","minimum":-8.0,"maximum":8.0},
                    "max_stops":{"type":"number","minimum":-8.0,"maximum":8.0},
                    "speed":{"type":"number","minimum":0.1,"maximum":20.0}
                }), vec![])
            }),
            vec![]
        ),
        {"type":"null"}
    ]})
}

fn shape(field: &str) -> Value {
    match field {
        "expected_session_token" => json!({"type":"string","minLength":1,"maxLength":256,
            "description":"Current inspected scene session token; at most256 UTF-8 bytes."}),
        "expected_revision" => json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20,
            "description":"Canonical decimal u64 scene revision; maximum18446744073709551615."}),
        "display" => display_schema(),
        "background" => json!({"anyOf":[vector_schema(0.0, 1.0), {"type":"null"}],
            "description":"v23 linear RGB clear, or null for Engine Default."}),
        "sky" => sky_schema(),
        "sky_image" => json!({"anyOf":[
            {"type":"object","additionalProperties":false,"required":["texture"],"properties":{
                "texture":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$",
                    "description":"Asset ID of an imported .hdr panorama."},
                "rotation_degrees":{"type":"number","minimum":0,"maximum":360}}},
            {"type":"null"}],
            "description":"HDRI sky used while sky is set, or null for the sky colors."}),
        "fog" => fog_schema(),
        "post_process" => post_process_schema(),
        "screen_color" => {
            json!({"type":["string","null"],"maxLength":rot_scene::MAX_SCREEN_COLOR_BYTES,"description":"Scene WGSL source (8 KiB UTF-8 maximum), or null to clear."})
        }
        _ => unreachable!("fixed lighting tool field"),
    }
}

pub fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, _)| {
            let required = fields(name).unwrap();
            let mut properties: Map<String, Value> = required
                .iter()
                .map(|field| ((*field).into(), shape(field)))
                .collect();
            properties.extend(
                [
                    "display",
                    "background",
                    "sky",
                    "sky_image",
                    "fog",
                    "post_process",
                    "screen_color",
                ]
                .map(|field| (field.into(), shape(field))),
            );
            let mut schema = super::object_schema(Value::Object(properties), required);
            schema["anyOf"] = json!([
                {"required":["display"]},
                {"required":["background"]},
                {"required":["sky"]},
                {"required":["sky_image"]},
                {"required":["fog"]},
                {"required":["post_process"]},
                {"required":["screen_color"]}
            ]);
            json!({"name":name,"description":description,
                "inputSchema":schema,
                "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}})
        })
        .collect()
}

fn number(value: &Value, minimum: f64, maximum: f64) -> bool {
    value
        .as_f64()
        .is_some_and(|value| value.is_finite() && (minimum..=maximum).contains(&value))
}

fn vector(value: &Value, minimum: f64, maximum: f64) -> bool {
    value.as_array().is_some_and(|values| {
        values.len() == 3 && values.iter().all(|value| number(value, minimum, maximum))
    })
}

fn valid_display(value: &Value) -> bool {
    value.as_object().is_some_and(
        |display| match display.get("type").and_then(Value::as_str) {
            Some("legacy_sdr") => super::exact_keys(display, &["type"], &[]),
            Some("surface_hdr") => {
                super::exact_keys(display, &["type", "exposure_stops"], &[])
                    && number(&display["exposure_stops"], -8.0, 8.0)
            }
            _ => false,
        },
    )
}

fn valid_sky(value: &Value) -> bool {
    value.is_null()
        || value.as_object().is_some_and(|sky| {
            super::exact_keys(
                sky,
                &["zenith", "horizon", "ground", "intensity"],
                &["show_backdrop"],
            ) && vector(&sky["zenith"], 0.0, 1.0)
                && vector(&sky["horizon"], 0.0, 1.0)
                && vector(&sky["ground"], 0.0, 1.0)
                && number(&sky["intensity"], 0.0, 8.0)
                && sky.get("show_backdrop").is_none_or(Value::is_boolean)
        })
}

fn valid_fog(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(fog) = value.as_object() else {
        return false;
    };
    if !super::exact_keys(
        fog,
        &["color"],
        &[
            "mode",
            "density",
            "start",
            "end",
            "height",
            "height_falloff",
            "max_opacity",
            "sky_affect",
        ],
    ) {
        return false;
    }
    let mode = fog.get("mode").map_or(Some("exponential"), Value::as_str);
    let Some(mode) =
        mode.filter(|m| matches!(*m, "linear" | "exponential" | "exponential_squared"))
    else {
        return false;
    };
    let start = fog.get("start").and_then(Value::as_f64).unwrap_or(10.0);
    let end = fog.get("end").and_then(Value::as_f64).unwrap_or(120.0);
    if mode == "linear" && end <= start {
        return false;
    }
    vector(&fog["color"], 0.0, 1.0)
        && fog.get("density").is_none_or(|v| number(v, 0.0, 1.0))
        && fog.get("start").is_none_or(|v| number(v, 0.0, 100_000.0))
        && fog.get("end").is_none_or(|v| number(v, 0.0, 100_000.0))
        && fog
            .get("height")
            .is_none_or(|v| number(v, -10_000.0, 10_000.0))
        && fog
            .get("height_falloff")
            .is_none_or(|v| number(v, 0.0, 10.0))
        && fog.get("max_opacity").is_none_or(|v| number(v, 0.0, 1.0))
        && fog.get("sky_affect").is_none_or(|v| number(v, 0.0, 1.0))
}

fn valid_post_process(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(post) = value.as_object() else {
        return false;
    };
    if !super::exact_keys(
        post,
        &[],
        &[
            "ssao",
            "bloom",
            "grading",
            "anti_aliasing",
            "depth_of_field",
            "auto_exposure",
        ],
    ) {
        return false;
    }
    let aa_ok = post.get("anti_aliasing").is_none_or(|v| {
        v.as_str()
            .is_some_and(|s| matches!(s, "msaa4x" | "msaa2x" | "fxaa" | "off"))
    });
    let ssao_ok = post.get("ssao").is_none_or(|v| {
        v.as_object().is_some_and(|m| {
            super::exact_keys(m, &[], &["enabled", "radius", "intensity", "bias"])
                && m.get("enabled").is_none_or(Value::is_boolean)
                && m.get("radius").is_none_or(|x| number(x, 0.05, 5.0))
                && m.get("intensity").is_none_or(|x| number(x, 0.0, 4.0))
                && m.get("bias").is_none_or(|x| number(x, 0.0, 0.5))
        })
    });
    let bloom_ok = post.get("bloom").is_none_or(|v| {
        v.as_object().is_some_and(|m| {
            super::exact_keys(m, &[], &["enabled", "threshold", "soft_knee", "intensity"])
                && m.get("enabled").is_none_or(Value::is_boolean)
                && m.get("threshold").is_none_or(|x| number(x, 0.0, 16.0))
                && m.get("soft_knee").is_none_or(|x| number(x, 0.0, 1.0))
                && m.get("intensity").is_none_or(|x| number(x, 0.0, 2.0))
        })
    });
    let grading_ok = post.get("grading").is_none_or(|v| {
        v.as_object().is_some_and(|m| {
            super::exact_keys(
                m,
                &[],
                &[
                    "tonemapper",
                    "saturation",
                    "contrast",
                    "temperature",
                    "tint",
                    "vignette",
                ],
            ) && m.get("tonemapper").is_none_or(|x| {
                x.as_str().is_some_and(|s| {
                    matches!(s, "pbr_neutral" | "aces_fitted" | "reinhard" | "none")
                })
            }) && m.get("saturation").is_none_or(|x| number(x, 0.0, 2.0))
                && m.get("contrast").is_none_or(|x| number(x, 0.5, 2.0))
                && m.get("temperature").is_none_or(|x| number(x, -1.0, 1.0))
                && m.get("tint").is_none_or(|x| number(x, -1.0, 1.0))
                && m.get("vignette").is_none_or(|x| number(x, 0.0, 1.0))
        })
    });
    let dof_ok = post.get("depth_of_field").is_none_or(|v| {
        v.as_object().is_some_and(|m| {
            super::exact_keys(
                m,
                &[],
                &["enabled", "focus_distance", "focus_range", "blur"],
            ) && m.get("enabled").is_none_or(Value::is_boolean)
                && m.get("focus_distance")
                    .is_none_or(|x| number(x, 0.1, 1000.0))
                && m.get("focus_range").is_none_or(|x| number(x, 0.0, 1000.0))
                && m.get("blur").is_none_or(|x| number(x, 0.0, 1.0))
        })
    });
    let exposure_ok = post.get("auto_exposure").is_none_or(|v| {
        v.as_object().is_some_and(|m| {
            let stops = |key, default: f64| m.get(key).map_or(Some(default), Value::as_f64);
            super::exact_keys(m, &[], &["enabled", "min_stops", "max_stops", "speed"])
                && m.get("enabled").is_none_or(Value::is_boolean)
                && m.get("min_stops").is_none_or(|x| number(x, -8.0, 8.0))
                && m.get("max_stops").is_none_or(|x| number(x, -8.0, 8.0))
                && m.get("speed").is_none_or(|x| number(x, 0.1, 20.0))
                && stops("min_stops", -2.0)
                    .zip(stops("max_stops", 2.0))
                    .is_some_and(|(min, max)| min <= max)
        })
    });
    aa_ok && ssao_ok && bloom_ok && grading_ok && dof_ok && exposure_ok
}

pub fn valid(name: &str, arguments: &Value) -> bool {
    let Some(required) = fields(name) else {
        return false;
    };
    let Some(args) = arguments.as_object() else {
        return false;
    };
    if !args.contains_key("display")
        && !args.contains_key("background")
        && !args.contains_key("sky")
        && !args.contains_key("sky_image")
        && !args.contains_key("fog")
        && !args.contains_key("post_process")
        && !args.contains_key("screen_color")
    {
        return false;
    }
    super::exact_keys(
        args,
        &required,
        &[
            "display",
            "background",
            "sky",
            "sky_image",
            "fog",
            "post_process",
            "screen_color",
        ],
    ) && args.iter().all(|(field, value)| match field.as_str() {
        "expected_revision" => super::canonical_u64(value),
        "expected_session_token" => value
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 256),
        "display" => valid_display(value),
        "background" => value.is_null() || vector(value, 0.0, 1.0),
        "sky" => valid_sky(value),
        "sky_image" => {
            value.is_null()
                || value.as_object().is_some_and(|image| {
                    image
                        .keys()
                        .all(|key| matches!(key.as_str(), "texture" | "rotation_degrees"))
                        && image
                            .get("texture")
                            .is_some_and(super::material_tools::valid_id)
                        && image.get("rotation_degrees").is_none_or(|turn| {
                            turn.as_f64()
                                .is_some_and(|turn| (0.0..=360.0).contains(&turn))
                        })
                })
        }
        "fog" => valid_fog(value),
        "post_process" => valid_post_process(value),
        "screen_color" => {
            value.is_null()
                || value
                    .as_str()
                    .is_some_and(|source| rot_scene::validate_screen_color_size(source).is_ok())
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_color_wire_accepts_source_or_clear() {
        for value in [json!("source"), Value::Null] {
            assert!(valid(
                "scene_display_set",
                &json!({
                    "expected_session_token":"scene", "expected_revision":"0", "screen_color":value
                })
            ));
        }
        for value in [json!(true), json!("é".repeat(4097))] {
            assert!(!valid(
                "scene_display_set",
                &json!({
                    "expected_session_token":"scene", "expected_revision":"0", "screen_color":value
                })
            ));
        }
        assert_eq!(
            list()[0]["inputSchema"]["properties"]["screen_color"]["maxLength"],
            8192
        );
    }

    #[test]
    fn display_wire_preserves_bounds_and_revision_precision() {
        let advertised = list();
        assert_eq!(advertised.len(), 1);
        let display = json!({"expected_session_token":"scene","expected_revision":"9007199254740993",
            "display":{"type":"surface_hdr","exposure_stops":0}});
        assert!(supported("scene_display_set"));
        assert!(valid(
            "scene_display_set",
            &json!({"expected_session_token":"scene","expected_revision":"0","display":{"type":"legacy_sdr"}})
        ));
        for (image, accepted) in [
            (Value::Null, true),
            (json!({"texture":"harbor"}), true),
            (json!({"texture":"harbor","rotation_degrees":360}), true),
            (json!({"texture":"harbor","rotation_degrees":360.5}), false),
            (json!({"texture":"harbor","rotation_degrees":"90"}), false),
            (json!({"texture":"folder/harbor"}), false),
            (json!({"rotation_degrees":90}), false),
            (json!({"texture":"harbor","extra":1}), false),
            (json!("harbor"), false),
        ] {
            let args =
                json!({"expected_session_token":"scene","expected_revision":"0","sky_image":image});
            assert_eq!(valid("scene_display_set", &args), accepted, "{args}");
        }
        for exposure in [-8.0, 8.0] {
            let mut args = display.clone();
            args["display"]["exposure_stops"] = json!(exposure);
            assert!(valid("scene_display_set", &args));
        }
        for rejected in [
            Value::Null,
            json!({"type":"legacy_sdr","exposure_stops":0}),
            json!({"type":"surface_hdr"}),
            json!({"type":"surface_hdr","exposure_stops":8.000000001}),
            json!({"type":"surface_hdr","exposure_stops":-8.000000001}),
            json!({"type":"surface_hdr","exposure_stops":0,"extra":0}),
        ] {
            let mut args = display.clone();
            args["display"] = rejected;
            assert!(!valid("scene_display_set", &args), "{args}");
        }
        for background in [json!([0.2, 0, 1]), Value::Null] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","background":background});
            assert!(valid("scene_display_set", &args));
        }
        for sky in [
            json!({"zenith":[0.1,0.3,0.8],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":1.5}),
            json!({"zenith":[0.1,0.3,0.8],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":1.0,"show_backdrop":false}),
            Value::Null,
        ] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","sky":sky});
            assert!(valid("scene_display_set", &args), "{args}");
        }
        for bad_sky in [
            json!({"zenith":[0.1,0.3,0.8],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1]}),
            json!({"zenith":[0.1,0.3,1.1],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":1.0}),
            json!({"zenith":[0.1,0.3,0.8],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":8.1}),
            json!({"zenith":[0.1,0.3,0.8],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":1.0,"extra":true}),
        ] {
            let args =
                json!({"expected_session_token":"scene","expected_revision":"0","sky":bad_sky});
            assert!(!valid("scene_display_set", &args), "{args}");
        }
        for background in [
            json!([0, 1]),
            json!([-1e-99, 0, 0]),
            json!([0, 0, 1.000000000001]),
            json!("blue"),
        ] {
            let mut args = display.clone();
            args["background"] = background;
            assert!(!valid("scene_display_set", &args));
        }
        assert!(!valid(
            "scene_display_set",
            &json!({"expected_session_token":"scene","expected_revision":"0"})
        ));
        let mut extra_authority = display;
        extra_authority["expected_asset_revision"] = json!("0");
        assert!(!valid("scene_display_set", &extra_authority));
        for legacy in [
            "lighting_inspect",
            "scene_light_create",
            "scene_light_set",
            "scene_ambient_set",
        ] {
            assert!(!supported(legacy));
            assert!(!valid(legacy, &json!({})));
        }
        for fog in [
            json!({"color":[0.6,0.7,0.8]}),
            json!({"mode":"linear","color":[0.6,0.7,0.8],"start":5,"end":80,"max_opacity":0.9}),
            json!({"mode":"exponential_squared","color":[0.7,0.8,0.9],"density":0.03,"height":1.5,"height_falloff":0.4,"sky_affect":0.6}),
            Value::Null,
        ] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","fog":fog});
            assert!(valid("scene_display_set", &args), "{args}");
        }
        for bad_fog in [
            json!({"mode":"linear","color":[0.6,0.7,0.8],"start":50,"end":40}),
            json!({"color":[0.6,0.7,1.2]}),
            json!({"color":[0.6,0.7,0.8],"density":1.1}),
            json!({"color":[0.6,0.7,0.8],"height_falloff":11.0}),
            json!({"color":[0.6,0.7,0.8],"extra":1}),
        ] {
            let args =
                json!({"expected_session_token":"scene","expected_revision":"0","fog":bad_fog});
            assert!(!valid("scene_display_set", &args), "{args}");
        }
        for post in [
            json!({"anti_aliasing":"fxaa"}),
            json!({"ssao":{"enabled":true,"radius":0.6,"intensity":1.2,"bias":0.03},"bloom":{"enabled":true,"threshold":1.0,"soft_knee":0.5,"intensity":0.2},"grading":{"tonemapper":"aces_fitted","saturation":1.1,"contrast":1.05,"temperature":0.1,"tint":0.0,"vignette":0.2},"anti_aliasing":"msaa4x"}),
            json!({"depth_of_field":{"enabled":true,"focus_distance":3.0,"focus_range":1.5,"blur":0.8},"auto_exposure":{"enabled":true,"min_stops":-3.0,"max_stops":1.0,"speed":4.0}}),
            json!({"auto_exposure":{"min_stops":1.5}}),
            Value::Null,
        ] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","post_process":post});
            assert!(valid("scene_display_set", &args), "{args}");
        }
        for bad_post in [
            json!({"anti_aliasing":"taa"}),
            json!({"ssao":{"radius":0.01}}),
            json!({"bloom":{"intensity":3.0}}),
            json!({"grading":{"tonemapper":"unknown"}}),
            json!({"depth_of_field":{"focus_distance":0.0}}),
            json!({"depth_of_field":{"blur":1.5}}),
            json!({"depth_of_field":{"aperture":2.8}}),
            json!({"auto_exposure":{"speed":0.0}}),
            json!({"auto_exposure":{"min_stops":2.0,"max_stops":1.0}}),
            json!({"auto_exposure":{"min_stops":3.0}}),
            json!({"extra":1}),
        ] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","post_process":bad_post});
            assert!(!valid("scene_display_set", &args), "{args}");
        }
    }
}
