//! Scene Display and background color; the editor owns transactions and authority.
use rot_scene::post_effects::{post_field, post_groups, PostField, PostKind, POST_FIELDS};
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

/// Light Shafts in the scene's own names and ranges.
fn light_shafts_schema() -> Value {
    let range = |(low, high): (f32, f32)| json!({"type":"number","minimum":decimal(low),"maximum":decimal(high)});
    let mut schema = super::object_schema(
        json!({
            "enabled":{"type":"boolean"},
            "strength":range(rot_scene::SHAFT_STRENGTH),
            "scattering":range(rot_scene::SHAFT_SCATTERING),
            "quality":{"enum":["low","medium","high"]}
        }),
        vec![],
    );
    schema["description"] = json!("The sun, and lights with light_shafts on, seen in the fog. Omitted, a fog keeps the scene's.");
    schema
}

fn valid_light_shafts(value: &Value) -> bool {
    serde_json::from_value::<rot_scene::LightShafts>(value.clone())
        .is_ok_and(|shafts| shafts.validate().is_ok())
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
                "sky_affect":{"type":"number","minimum":0.0,"maximum":1.0},
                "light_shafts":light_shafts_schema()
            }),
            vec!["color"]
        ),
        {"type":"null"}
    ]})
}

/// The bound as written in the scene's table: 0.05, not 0.05000000074505806.
fn decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

fn post_value_schema(field: &PostField) -> Value {
    match field.kind {
        PostKind::Number { min, max } => {
            json!({"type":"number","minimum":decimal(min),"maximum":decimal(max)})
        }
        PostKind::Toggle => json!({"type":"boolean"}),
        PostKind::Choice(names) => json!({"enum":names}),
        PostKind::Texture => json!({"type":["string","null"],"minLength":1,"maxLength":128,
            "pattern":"^[A-Za-z0-9_.-]+$",
            "description":"Asset ID of a strip of 256x16, 1024x32 or 4096x64 imported as Linear data, or null."}),
    }
}

/// Built from the scene's own table of post-processing names and ranges.
fn post_process_schema() -> Value {
    let mut properties = Map::new();
    for field in POST_FIELDS.iter().filter(|field| field.group.is_empty()) {
        properties.insert(field.name.into(), post_value_schema(field));
    }
    for group in post_groups() {
        let fields: Map<String, Value> = POST_FIELDS
            .iter()
            .filter(|field| field.group == group)
            .map(|field| (field.name.into(), post_value_schema(field)))
            .collect();
        properties.insert(
            group.into(),
            super::object_schema(Value::Object(fields), vec![]),
        );
    }
    json!({"anyOf":[
        super::object_schema(Value::Object(properties), vec![]),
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
            json!({"type":["string","null"],"maxLength":rot_scene::MAX_SCREEN_COLOR_BYTES,"description":"Scene WGSL source (8 KiB UTF-8 maximum), or null to clear: fn screen_color(rgb: vec3<f32>, uv: vec2<f32>[, time: f32]) -> vec3<f32> with only lets and one return. rgb is the tone-mapped pixel at uv (0..1, y down); time is seconds of game time (still in Edit unless Animate Materials is on). scene_color(uv) -> vec3<f32> returns the tone-mapped scene at another uv, held at the screen edge; at most 16 calls."})
        }
        "shadow_distance" => json!({"type":["number","null"],
            "minimum":rot_scene::SHADOW_DISTANCE_RANGE.start(),
            "maximum":rot_scene::SHADOW_DISTANCE_RANGE.end(),
            "description":"How far Sun shadows reach from the camera in metres, fading over the last tenth; null for the automatic reach."}),
        "wind" => json!({"anyOf":[
            {"type":"object","additionalProperties":false,"properties":{
                "direction":{"type":"number","minimum":-rot_scene::wind::MAX_DIRECTION,"maximum":rot_scene::wind::MAX_DIRECTION,
                    "description":"Degrees the wind blows toward: 0 is +X, 90 is +Z. Default 0."},
                "strength":{"type":"number","minimum":0,"maximum":rot_scene::wind::MAX_STRENGTH,
                    "description":"Metres of lean per metre of plant height at Wind Response 1. Default 0 (calm)."},
                "speed":{"type":"number","minimum":0,"maximum":rot_scene::wind::MAX_SPEED,
                    "description":"Sways per second. Default 1."}}},
            {"type":"null"}],
            "description":"Scene wind that sways Foliage with a Wind Response, or null for calm."}),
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
                    "shadow_distance",
                    "wind",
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
                {"required":["screen_color"]},
                {"required":["shadow_distance"]},
                {"required":["wind"]}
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
            "light_shafts",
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
        && fog.get("light_shafts").is_none_or(valid_light_shafts)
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

fn valid_post_value(field: &PostField, value: &Value) -> bool {
    match field.kind {
        PostKind::Number { min, max } => number(value, decimal(min), decimal(max)),
        PostKind::Toggle => value.is_boolean(),
        PostKind::Choice(names) => value.as_str().is_some_and(|name| names.contains(&name)),
        PostKind::Texture => {
            value.is_null()
                || value.as_str().is_some_and(|id| {
                    (1..=128).contains(&id.len())
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
                })
        }
    }
}

fn valid_post_process(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(post) = value.as_object() else {
        return false;
    };
    let values_ok = post.iter().all(|(key, value)| {
        if post_groups().any(|group| group == key) {
            value.as_object().is_some_and(|group| {
                group.iter().all(|(name, value)| {
                    post_field(&format!("{key}.{name}"))
                        .is_some_and(|field| valid_post_value(field, value))
                })
            })
        } else {
            POST_FIELDS
                .iter()
                .find(|field| field.group.is_empty() && field.name == key)
                .is_some_and(|field| valid_post_value(field, value))
        }
    });
    let exposure_ok = post
        .get("auto_exposure")
        .and_then(Value::as_object)
        .is_none_or(|m| {
            let stops = |key, default: f64| m.get(key).map_or(Some(default), Value::as_f64);
            stops("min_stops", -2.0)
                .zip(stops("max_stops", 2.0))
                .is_some_and(|(min, max)| min <= max)
        });
    values_ok && exposure_ok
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
        && !args.contains_key("shadow_distance")
        && !args.contains_key("wind")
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
            "shadow_distance",
            "wind",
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
        "shadow_distance" => {
            value.is_null()
                || value.as_f64().is_some_and(|metres| {
                    rot_scene::SHADOW_DISTANCE_RANGE.contains(&(metres as f32))
                })
        }
        "post_process" => valid_post_process(value),
        "wind" => {
            value.is_null()
                || serde_json::from_value::<rot_scene::wind::Wind>(value.clone())
                    .is_ok_and(|wind| wind.validate().is_ok())
        }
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
            json!({"mode":"linear","color":[0,0,0],"light_shafts":{"enabled":true}}),
            json!({"color":[0,0,0],"light_shafts":{"enabled":true,"strength":16,"scattering":0.9,"quality":"high"}}),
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
            json!({"color":[0,0,0],"light_shafts":{"strength":16.5}}),
            json!({"color":[0,0,0],"light_shafts":{"scattering":1}}),
            json!({"color":[0,0,0],"light_shafts":{"quality":"off"}}),
            json!({"color":[0,0,0],"light_shafts":true}),
        ] {
            let args =
                json!({"expected_session_token":"scene","expected_revision":"0","fog":bad_fog});
            assert!(!valid("scene_display_set", &args), "{args}");
        }
        for post in [
            json!({"anti_aliasing":"fxaa"}),
            json!({"anti_aliasing":"taa"}),
            json!({"ssao":{"enabled":true,"radius":0.6,"intensity":1.2,"bias":0.03},"bloom":{"enabled":true,"threshold":1.0,"soft_knee":0.5,"intensity":0.2},"grading":{"tonemapper":"aces_fitted","saturation":1.1,"contrast":1.05,"temperature":0.1,"tint":0.0,"vignette":0.2},"anti_aliasing":"msaa4x"}),
            json!({"depth_of_field":{"enabled":true,"focus_distance":3.0,"focus_range":1.5,"blur":0.8},"auto_exposure":{"enabled":true,"min_stops":-3.0,"max_stops":1.0,"speed":4.0}}),
            json!({"auto_exposure":{"min_stops":1.5}}),
            Value::Null,
        ] {
            let args = json!({"expected_session_token":"scene","expected_revision":"0","post_process":post});
            assert!(valid("scene_display_set", &args), "{args}");
        }
        for bad_post in [
            json!({"anti_aliasing":"tsr"}),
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

    #[test]
    fn post_effects_are_on_the_wire_with_the_scene_ranges() {
        let advertised = list();
        let post = &advertised[0]["inputSchema"]["properties"]["post_process"]["anyOf"][0];
        let properties = &post["properties"];
        assert_eq!(
            properties["anti_aliasing"],
            json!({"enum":["msaa4x","msaa2x","fxaa","taa","off"]})
        );
        assert_eq!(
            properties["film_grain"]["properties"]["size"],
            json!({"type":"number","minimum":0.5,"maximum":4.0})
        );
        assert_eq!(
            properties["chromatic_aberration"]["properties"]["strength"],
            json!({"type":"number","minimum":0.0,"maximum":1.0})
        );
        assert_eq!(
            properties["motion_blur"]["properties"],
            json!({"strength":{"type":"number","minimum":0.0,"maximum":1.0},
                "quality":{"enum":["low","medium","high"]}})
        );
        assert_eq!(
            properties["ssao"]["properties"]["radius"]["minimum"],
            json!(0.05)
        );
        assert_eq!(
            properties["color_lookup"]["properties"]["texture"]["type"],
            json!(["string", "null"])
        );
        let args = |post: Value| json!({"expected_session_token":"scene","expected_revision":"0","post_process":post});
        for good in [
            json!({"color_lookup":{"texture":"grade-lut","strength":0.5}}),
            json!({"color_lookup":{"texture":null}}),
            json!({"film_grain":{"strength":0.3,"size":2.0},"chromatic_aberration":{"strength":1}}),
            json!({"anti_aliasing":"fxaa","grading":{"saturation":0.5}}),
            json!({"motion_blur":{"strength":0.5,"quality":"low"}}),
            json!({"screen_reflections":{"enabled":true,"intensity":0.8,"distance":30,"roughness_limit":0.4,"thickness":0.5,"quality":"high"}}),
        ] {
            assert!(valid("scene_display_set", &args(good.clone())), "{good}");
        }
        for bad in [
            json!({"color_lookup":{"texture":"bad id"}}),
            json!({"color_lookup":{"strength":2}}),
            json!({"film_grain":{"size":8}}),
            json!({"film_grain":{"grain":1}}),
            json!({"chromatic_aberration":0.5}),
            json!({"motion_blur":{"strength":1.5}}),
            json!({"motion_blur":{"quality":"ultra"}}),
            json!({"motion_blur":{"max_length":0.1}}),
            json!({"screen_reflections":{"distance":0}}),
            json!({"screen_reflections":{"quality":"off"}}),
            json!({"screen_reflections":{"steps":8}}),
            json!({"lens":{}}),
            json!({"auto_exposure":{"min_stops":3,"max_stops":1}}),
        ] {
            assert!(!valid("scene_display_set", &args(bad.clone())), "{bad}");
        }
    }

    #[test]
    fn shadow_distance_wire_accepts_metres_in_range_or_null() {
        let args = |value: Value| json!({"expected_session_token":"scene", "expected_revision":"0", "shadow_distance":value});
        for good in [json!(1.0), json!(10), json!(1000.0), Value::Null] {
            assert!(valid("scene_display_set", &args(good.clone())), "{good}");
        }
        for bad in [json!(0.5), json!(1000.5), json!("10"), json!(true)] {
            assert!(!valid("scene_display_set", &args(bad.clone())), "{bad}");
        }
        let schema = &list()[0]["inputSchema"]["properties"]["shadow_distance"];
        assert_eq!(schema["maximum"], json!(1000.0));
    }
}
