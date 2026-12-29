//! What `terrain_sculpt` takes for noise, stamps, erosion and paint by slope
//! and height: the bounds the adapter checks and the schema that names them.
use serde_json::{json, Map, Value};

pub(crate) const KEYS: [&str; 5] = ["noise", "stamp", "erosion", "passes", "paint_rules"];

fn number(value: &Value, low: f64, high: f64) -> bool {
    value.as_f64().is_some_and(|n| n >= low && n <= high)
}

fn whole(value: &Value, low: u64, high: u64) -> bool {
    value.as_u64().is_some_and(|n| n >= low && n <= high)
}

/// An object with none but these keys, each of which passes its check.
fn object(value: &Value, check: impl Fn(&str, &Value) -> bool) -> bool {
    value
        .as_object()
        .is_some_and(|map| map.iter().all(|(key, value)| check(key, value)))
}

fn noise(value: &Value) -> bool {
    object(value, |key, value| match key {
        "seed" => whole(value, 0, u64::from(u32::MAX)),
        "size" => number(value, 0.01, 10_000.0),
        "detail" => whole(value, 1, 8),
        "roughness" => number(value, 0.0, 1.0),
        "ridges" => value.is_boolean(),
        "terraces" => value.as_u64() == Some(0) || whole(value, 2, 32),
        _ => false,
    })
}

fn stamp(value: &Value) -> bool {
    value.get("image").is_some()
        && object(value, |key, value| match key {
            "image" => value.as_str().is_some_and(|image| {
                matches!(image, "mountain" | "crater" | "ridge")
                    || image.starts_with("Assets/") && image.len() <= 256
            }),
            "turn" => number(value, -360.0, 360.0),
            "join" => matches!(
                value.as_str(),
                Some("add" | "subtract" | "highest" | "lowest")
            ),
            "falloff" => number(value, 0.0, 1.0),
            _ => false,
        })
}

fn erosion(value: &Value) -> bool {
    let off = |key: &str| value.get(key) == Some(&json!(false));
    !(off("water") && off("slides"))
        && object(value, |key, value| match key {
            "seed" => whole(value, 0, u64::from(u32::MAX)),
            "water" | "slides" => value.is_boolean(),
            "rest_angle" => number(value, 5.0, 80.0),
            _ => false,
        })
}

fn paint_rules(value: &Value) -> bool {
    ["ground", "steep", "steep_from", "high", "high_from"]
        .iter()
        .all(|key| value.get(key).is_some())
        && object(value, |key, value| match key {
            "ground" | "steep" | "high" => whole(value, 0, 3),
            "steep_from" => number(value, 5.0, 80.0),
            "high_from" => number(value, 0.0, 10_000.0),
            _ => false,
        })
}

/// Whether the call shapes the whole terrain: no place and no radius.
pub(crate) fn whole_terrain(args: &Map<String, Value>) -> bool {
    ["center", "stamps", "radius"]
        .iter()
        .all(|key| !args.contains_key(*key))
}

/// Whether the shape settings fit the mode and each other.
pub(crate) fn valid(args: &Map<String, Value>) -> bool {
    let mode = args.get("mode").and_then(Value::as_str);
    let whole_terrain = whole_terrain(args);
    let only = |key: &str, wanted: &str, check: fn(&Value) -> bool| {
        args.get(key)
            .is_none_or(|value| mode == Some(wanted) && check(value))
    };
    only("noise", "noise", noise)
        && only("stamp", "stamp", stamp)
        && only("erosion", "erode", erosion)
        && (mode != Some("stamp") || args.get("stamp").is_some())
        && args
            .get("passes")
            .is_none_or(|passes| mode == Some("erode") && whole_terrain && whole(passes, 1, 50))
        && args
            .get("paint_rules")
            .is_none_or(|rules| whole_terrain && paint_rules(rules))
        && match mode {
            Some("noise" | "erode") => true,
            Some("paint") if whole_terrain => {
                args.get("paint_rules").is_some()
                    && ["strength", "layer", "height"]
                        .iter()
                        .all(|key| !args.contains_key(*key))
            }
            _ => !whole_terrain,
        }
}

pub(crate) fn add_schema(properties: &mut Map<String, Value>) {
    let seed = json!({"type":"integer","minimum":0,"maximum":u32::MAX});
    let layer = json!({"type":"integer","minimum":0,"maximum":3});
    let share = json!({"type":"number","minimum":0,"maximum":1});
    properties.insert("noise".into(), json!({"type":"object","additionalProperties":false,"description":"For noise, all optional. size: units from one large hill to the next (default 32). detail: layers, each half as large (5). roughness: each layer's height beside the last (0.4). terraces: level steps, 0 or 2 to 32.","properties":{
        "seed":seed.clone(),"size":{"type":"number","minimum":0.01,"maximum":10000},"detail":{"type":"integer","minimum":1,"maximum":8},"roughness":share.clone(),"ridges":{"type":"boolean"},"terraces":{"type":"integer","minimum":0,"maximum":32}}}));
    properties.insert("stamp".into(), json!({"type":"object","additionalProperties":false,"required":["image"],"description":"For stamp. radius is half the picture's longer side and strength the height of white. highest and lowest measure from the ground at center. turn: degrees, as Rotation Y. falloff: the share that fades at the edges (0.25).","properties":{
        "image":{"type":"string","minLength":1,"maxLength":256,"description":"mountain, crater, ridge, or a PNG, JPEG or TGA under Assets/. White is high, black leaves the ground."},"turn":{"type":"number","minimum":-360,"maximum":360},"join":{"enum":["add","subtract","highest","lowest"]},"falloff":share}}));
    properties.insert("erosion".into(), json!({"type":"object","additionalProperties":false,"description":"For erode, all optional. water: drops cut valleys and leave soil below (true). slides: ground steeper than rest_angle slides (true, 40).","properties":{
        "seed":seed,"water":{"type":"boolean"},"slides":{"type":"boolean"},"rest_angle":{"type":"number","minimum":5,"maximum":80}}}));
    properties.insert("passes".into(), json!({"type":"integer","minimum":1,"maximum":50,"description":"For erode over the whole terrain. Default 10. A brush makes one pass for each stamp."}));
    properties.insert("paint_rules".into(), json!({"type":"object","additionalProperties":false,"required":["ground","steep","steep_from","high","high_from"],"description":"Whole terrain only: replace all paint after noise or erode, or alone with mode paint. Layers 0 to 3 for ground steeper than steep_from degrees, ground above high_from units, and the rest.","properties":{
        "ground":layer.clone(),"steep":layer.clone(),"steep_from":{"type":"number","minimum":5,"maximum":80},"high":layer,"high_from":{"type":"number","minimum":0,"maximum":10000}}}));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tool_definitions, valid_arguments};

    fn call(more: Value) -> Value {
        let mut args = json!({
            "expected_session_token":"token", "expected_revision":"3",
            "expected_asset_revision":"7", "asset_id":"hills",
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    }

    fn good(more: Value) -> bool {
        valid_arguments("terrain_sculpt", &call(more))
    }

    const RULES: &str = r#"{"ground":0,"steep":2,"steep_from":35,"high":3,"high_from":6}"#;

    #[test]
    fn terrain_shapes_take_a_brush_or_the_whole_terrain() {
        let rules: Value = serde_json::from_str(RULES).unwrap();
        for args in [
            json!({"mode":"noise","strength":4}),
            json!({"mode":"noise","strength":4,"paint_rules":rules}),
            json!({"mode":"noise","strength":4,"center":[0,0],"radius":8,"noise":{"seed":3,"size":12,"detail":4,"roughness":0.5,"ridges":true,"terraces":6}}),
            json!({"mode":"erode","strength":0.5}),
            json!({"mode":"erode","strength":0.5,"passes":50,"erosion":{"seed":1,"water":false,"slides":true,"rest_angle":30}}),
            json!({"mode":"erode","strength":1,"radius":4,"stamps":[[0,0],[2,0]]}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"crater"}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"Assets/Cliff.png","turn":-45,"join":"highest","falloff":0}}),
            json!({"mode":"paint","paint_rules":rules}),
        ] {
            assert!(good(args.clone()), "{args}");
        }
    }

    #[test]
    fn terrain_shape_settings_outside_their_bounds_are_refused() {
        let rules: Value = serde_json::from_str(RULES).unwrap();
        let mut steep = rules.clone();
        steep["steep_from"] = json!(90);
        let mut short = rules.clone();
        short.as_object_mut().unwrap().remove("high");
        for args in [
            json!({"mode":"noise"}),
            json!({"mode":"noise","strength":0}),
            json!({"mode":"noise","strength":4,"radius":8}),
            json!({"mode":"noise","strength":4,"center":[0,0]}),
            json!({"mode":"noise","strength":4,"layer":1}),
            json!({"mode":"noise","strength":4,"passes":2}),
            json!({"mode":"noise","strength":4,"noise":{"detail":9}}),
            json!({"mode":"noise","strength":4,"noise":{"terraces":1}}),
            json!({"mode":"noise","strength":4,"noise":{"size":0}}),
            json!({"mode":"noise","strength":4,"noise":{"seed":-1}}),
            json!({"mode":"noise","strength":4,"noise":{"octaves":3}}),
            json!({"mode":"noise","strength":4,"noise":[]}),
            json!({"mode":"noise","strength":4,"erosion":{}}),
            json!({"mode":"noise","strength":4,"center":[0,0],"radius":8,"paint_rules":rules}),
            json!({"mode":"erode","strength":1.5}),
            json!({"mode":"erode","strength":0.5,"passes":0}),
            json!({"mode":"erode","strength":0.5,"passes":51}),
            json!({"mode":"erode","strength":0.5,"passes":2.5}),
            json!({"mode":"erode","strength":0.5,"passes":2,"center":[0,0],"radius":8}),
            json!({"mode":"erode","strength":0.5,"erosion":{"water":false,"slides":false}}),
            json!({"mode":"erode","strength":0.5,"erosion":{"rest_angle":90}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8}),
            json!({"mode":"stamp","strength":4,"stamp":{"image":"crater"}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"canyon"}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"crater","join":"mix"}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"crater","turn":400}}),
            json!({"mode":"paint","strength":0.5}),
            json!({"mode":"paint","paint_rules":rules,"strength":0.5}),
            json!({"mode":"paint","paint_rules":steep}),
            json!({"mode":"paint","paint_rules":short}),
            json!({"mode":"raise","strength":2}),
            json!({"mode":"raise","strength":2,"paint_rules":rules}),
        ] {
            assert!(!good(args.clone()), "{args}");
        }
    }

    #[test]
    fn the_schema_names_every_shape_setting() {
        let all = tool_definitions();
        let tool = all
            .iter()
            .find(|tool| tool["name"] == "terrain_sculpt")
            .unwrap();
        let properties = &tool["inputSchema"]["properties"];
        for key in KEYS {
            assert!(properties[key]["description"].is_string(), "{key}");
        }
        for mode in ["noise", "stamp", "erode"] {
            let modes = properties["mode"]["enum"].as_array().unwrap();
            assert!(modes.contains(&json!(mode)), "{mode}");
        }
    }
}
