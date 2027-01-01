//! What `terrain_settings` takes: the bounds the adapter checks and the
//! schema that names them.
use crate::{canonical_u64, exact_keys};
use serde_json::{json, Map, Value};

pub(crate) const DESCRIPTION: &str = "Change the terrain an object shows. Do one thing in each call. size, height, columns and rows change the terrain in one Undo step: the ground is stretched to a new size, keeps its height, and a height below its highest ground is refused. Samples keep its shape: columns - 1 and rows - 1 may both grow by one whole factor, up to 513 samples; for other counts error.message names those that work. add_neighbor writes a new .terrain that carries the edge on that side on, places an object there with the same material and collider, and returns its object_id. match_edges makes this terrain's edges meet the terrains that stand edge to edge with it, also in other open scenes, in height, slope and paint; only this terrain changes, in one Undo step. true takes every side, a side such as -X only that one: when neighbors differ at a corner, keep one terrain and match each next one on the sides that touch those already done. Neighbors need the same turn, scale, sample spacing and edge length; error.message says what differs, or the height it takes. Returns asset_id, source, asset_revision and changed, which is false when nothing had to be written.";

const SIDES: [&str; 4] = ["-X", "+X", "-Z", "+Z"];

fn extent(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|n| (0.01..=10_000.0).contains(&n))
}

pub(crate) fn valid(args: &Map<String, Value>) -> bool {
    let id = |key: &str, most: usize| {
        args[key]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= most)
    };
    let given = |key: &str| args.get(key).is_some();
    let samples = |key: &str| {
        args.get(key)
            .is_none_or(|value| value.as_u64().is_some_and(|n| (2..=513).contains(&n)))
    };
    let actions = [
        ["size", "height", "columns", "rows"].into_iter().any(given),
        given("add_neighbor"),
        given("match_edges"),
    ];
    exact_keys(
        args,
        &[
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "object_id",
        ],
        &[
            "size",
            "height",
            "columns",
            "rows",
            "add_neighbor",
            "match_edges",
        ],
    ) && id("expected_session_token", 256)
        && id("object_id", 128)
        && canonical_u64(&args["expected_revision"])
        && canonical_u64(&args["expected_asset_revision"])
        && actions.iter().filter(|asked| **asked).count() == 1
        && args.get("size").is_none_or(|size| {
            size.as_array()
                .is_some_and(|sides| sides.len() == 2 && sides.iter().all(extent))
        })
        && args.get("height").is_none_or(extent)
        && samples("columns")
        && samples("rows")
        && args
            .get("add_neighbor")
            .is_none_or(|side| side.as_str().is_some_and(|side| SIDES.contains(&side)))
        && args.get("match_edges").is_none_or(|meet| {
            *meet == true || meet.as_str().is_some_and(|side| SIDES.contains(&side))
        })
}

pub(crate) fn add_schema(properties: &mut Map<String, Value>, decimal: &Value) {
    let extent = json!({"type":"number","minimum":0.01,"maximum":10000});
    let samples = |axis: &str| json!({"type":"integer","minimum":2,"maximum":513,"description":format!("Samples along {axis}. Left out, it stays; change columns and rows together.")});
    let mut height = extent.clone();
    height["description"] =
        json!("The highest the ground can reach, in units. Left out, it stays.");
    properties.insert("expected_asset_revision".into(), decimal.clone());
    properties.insert("object_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"The object that shows the terrain."}));
    properties.insert("size".into(), json!({"type":"array","items":extent,"minItems":2,"maxItems":2,"description":"[x, z] footprint in units. Left out, it stays."}));
    properties.insert("height".into(), height);
    properties.insert("columns".into(), samples("X"));
    properties.insert("rows".into(), samples("Z"));
    properties.insert("add_neighbor".into(), json!({"enum":SIDES,"description":"The side of the terrain, in its own space, that gets a new one."}));
    properties.insert("match_edges".into(), json!({"enum":[true, "-X", "+X", "-Z", "+Z"],"description":"true for every side, or one side alone."}));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tool_catalog, tool_definitions, valid_arguments};

    fn good(more: Value) -> bool {
        let mut args = json!({
            "expected_session_token":"token", "expected_revision":"3",
            "expected_asset_revision":"7", "object_id":"ground",
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        valid_arguments("terrain_settings", &args)
    }

    #[test]
    fn terrain_settings_is_an_additional_command_that_does_one_thing() {
        assert!(!tool_catalog::advertised("terrain_settings"));
        for args in [
            json!({"size":[512,256],"height":80,"columns":513,"rows":257}),
            json!({"rows":2}),
            json!({"add_neighbor":"-Z"}),
            json!({"match_edges":true}),
            json!({"match_edges":"+Z"}),
        ] {
            assert!(good(args.clone()), "{args}");
        }
        for args in [
            json!({}),
            json!({"match_edges":false}),
            json!({"match_edges":"east"}),
            json!({"match_edges":true,"height":8}),
            json!({"match_edges":true,"add_neighbor":"+X"}),
            json!({"add_neighbor":"east"}),
            json!({"size":[512]}),
            json!({"size":[512,0]}),
            json!({"height":10001}),
            json!({"columns":514}),
            json!({"rows":1}),
            json!({"asset_id":"hills","rows":9}),
            json!({"object_id":"","rows":9}),
            json!({"expected_revision":3,"rows":9}),
        ] {
            assert!(!good(args.clone()), "{args}");
        }
    }

    #[test]
    fn the_schema_names_every_terrain_setting() {
        let all = tool_definitions();
        let tool = (all.iter())
            .find(|tool| tool["name"] == "terrain_settings")
            .unwrap();
        let schema = &tool["inputSchema"];
        for key in [
            "size",
            "height",
            "columns",
            "rows",
            "add_neighbor",
            "match_edges",
            "object_id",
        ] {
            assert!(schema["properties"][key].is_object(), "{key}");
        }
        let required = schema["required"].as_array().unwrap();
        assert!(required.contains(&json!("object_id")) && required.len() == 4);
    }
}
