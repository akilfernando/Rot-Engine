//! Additional tools for project-local Music Composer scores.
use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Map, Value};

const LIST: &str = "project_music_list";
const INSPECT: &str = "project_music_inspect";
const CREATE: &str = "project_music_create";
const EDIT: &str = "project_music_edit";
const RENDER: &str = "project_music_render_sound";
const EXPORT: &str = "project_music_export_midi";
const GUARDS: &[&str] = &["expected_session_token", "expected_revision", "score_id"];
const MAX_PAGE: u64 = 16;
const MAX_EDITS: usize = 16;
const MAX_INSERT: usize = 32;

pub(super) fn mutates(name: &str) -> bool {
    matches!(name, CREATE | EDIT | RENDER | EXPORT)
}

pub(super) fn supported(name: &str) -> bool {
    matches!(name, LIST | INSPECT) || mutates(name)
}

fn id_schema() -> Value {
    json!({"type":"string","minLength":1,"maxLength":80,"pattern":"^[A-Za-z0-9_-]+$"})
}

fn integer(min: u64, max: u64) -> Value {
    json!({"type":"integer","minimum":min,"maximum":max})
}

fn instrument_schema() -> Value {
    json!({"type":"string","enum":["pulse","saw"]})
}

fn edit_schema() -> Value {
    let edit = |action: &str, properties: Value, fields: &[&str]| {
        let mut properties = properties;
        properties["action"] = json!({"const":action});
        let mut fields = fields.to_vec();
        fields.insert(0, "action");
        object_schema(properties, fields)
    };
    let index = integer(0, u32::MAX.into());
    let name = json!({"type":"string","minLength":1,"maxLength":256});
    json!({"oneOf":[
        edit("set_tempo", json!({"tempo_bpm":{"type":"number","exclusiveMinimum":0}}), &["tempo_bpm"]),
        edit("set_instrument", json!({"instrument":instrument_schema()}), &["instrument"]),
        edit("add_pattern", json!({"pattern_id":id_schema(),"name":name}), &["pattern_id","name"]),
        edit("rename_pattern", json!({"pattern_id":id_schema(),"name":name}), &["pattern_id","name"]),
        edit("remove_pattern", json!({"pattern_id":id_schema()}), &["pattern_id"]),
        edit("set_note", json!({
            "pattern_id":id_schema(),
            "pitch":integer(0,127),"start":integer(0,15),"duration":integer(1,16),"velocity":integer(1,127)
        }), &["pattern_id","pitch","start","duration","velocity"]),
        edit("remove_note", json!({
            "pattern_id":id_schema(),"pitch":integer(0,127),"start":integer(0,15)
        }), &["pattern_id","pitch","start"]),
        edit("splice_arrangement", json!({
            "index":index,"remove":index,"patterns":{"type":"array","maxItems":MAX_INSERT,"items":id_schema()}
        }), &["index","remove","patterns"])
    ]})
}

pub(super) fn list() -> Vec<Value> {
    let page = json!({
        "offset":integer(0,u32::MAX.into()),
        "limit":integer(1,MAX_PAGE)
    });
    let list = object_schema(page.clone(), vec![]);
    let mut view = page;
    view["view"] = json!({"type":"string","enum":["patterns","arrangement","notes","sound","midi"],
        "description":"Defaults to patterns. Use pattern_id for notes or output_id for sound and midi."});
    view["score_id"] = id_schema();
    view["pattern_id"] = id_schema();
    view["output_id"] = id_schema();
    let inspect = object_schema(view, vec!["score_id"]);
    let base = json!({
        "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
        "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
        "score_id":id_schema()
    });
    let create = object_schema(base.clone(), GUARDS.to_vec());
    let mut version = base;
    version["expected_score_digest"] = json!({"type":"string","pattern":"^[0-9a-f]{64}$"});
    let mut required = GUARDS.to_vec();
    required.push("expected_score_digest");
    let mut edit = version.clone();
    edit["edits"] = json!({"type":"array","minItems":1,"maxItems":MAX_EDITS,"items":edit_schema()});
    let mut edit_required = required.clone();
    edit_required.push("edits");
    let edit = object_schema(edit, edit_required);
    version["output_id"] = id_schema();
    required.push("output_id");
    let output = object_schema(version, required);
    [
        (LIST, list),
        (INSPECT, inspect),
        (CREATE, create),
        (EDIT, edit),
        (RENDER, output.clone()),
        (EXPORT, output),
    ]
    .into_iter()
    .map(|(name, input)| {
        json!({"name":name,"inputSchema":input,
        "annotations":{"readOnlyHint":!mutates(name),"openWorldHint":false}})
    })
    .collect()
}

fn id(value: &Value) -> bool {
    value.as_str().is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 80
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    })
}

fn number(value: &Value, min: u64, max: u64) -> bool {
    value
        .as_u64()
        .is_some_and(|value| (min..=max).contains(&value))
}

fn digest(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

fn page(map: &Map<String, Value>) -> bool {
    map.get("offset")
        .is_none_or(|value| number(value, 0, u32::MAX.into()))
        && map
            .get("limit")
            .is_none_or(|value| number(value, 1, MAX_PAGE))
}

fn valid_edit(edit: &Value) -> bool {
    let Some(map) = edit.as_object() else {
        return false;
    };
    let fields: &[&str] = match edit["action"].as_str() {
        Some("set_tempo") => &["tempo_bpm"],
        Some("set_instrument") => &["instrument"],
        Some("add_pattern" | "rename_pattern") => &["pattern_id", "name"],
        Some("remove_pattern") => &["pattern_id"],
        Some("set_note") => &["pattern_id", "pitch", "start", "duration", "velocity"],
        Some("remove_note") => &["pattern_id", "pitch", "start"],
        Some("splice_arrangement") => &["index", "remove", "patterns"],
        _ => return false,
    };
    exact_keys(map, fields, &["action"])
        && map.get("pattern_id").is_none_or(id)
        && map.get("name").is_none_or(|value| {
            value
                .as_str()
                .is_some_and(|name| !name.trim().is_empty() && name.len() <= 256)
        })
        && map.get("tempo_bpm").is_none_or(|value| {
            value
                .as_f64()
                .is_some_and(|tempo| tempo.is_finite() && tempo > 0.0)
        })
        && map
            .get("instrument")
            .is_none_or(|value| matches!(value.as_str(), Some("pulse" | "saw")))
        && map
            .get("index")
            .is_none_or(|value| number(value, 0, u32::MAX.into()))
        && map
            .get("remove")
            .is_none_or(|value| number(value, 0, u32::MAX.into()))
        && map.get("patterns").is_none_or(|value| {
            value
                .as_array()
                .is_some_and(|ids| ids.len() <= MAX_INSERT && ids.iter().all(id))
        })
        && map.get("pitch").is_none_or(|value| number(value, 0, 127))
        && map.get("start").is_none_or(|value| number(value, 0, 15))
        && map.get("duration").is_none_or(|value| number(value, 1, 16))
        && map
            .get("velocity")
            .is_none_or(|value| number(value, 1, 127))
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    if name == LIST {
        return exact_keys(map, &[], &["offset", "limit"]) && page(map);
    }
    if name == INSPECT {
        if !id(&args["score_id"]) {
            return false;
        }
        return match map.get("view").map(Value::as_str) {
            None | Some(Some("patterns" | "arrangement")) => {
                exact_keys(map, &["score_id"], &["view", "offset", "limit"]) && page(map)
            }
            Some(Some("notes")) => {
                exact_keys(
                    map,
                    &["score_id", "view", "pattern_id"],
                    &["offset", "limit"],
                ) && id(&args["pattern_id"])
                    && page(map)
            }
            Some(Some("sound" | "midi")) => {
                exact_keys(map, &["score_id", "view", "output_id"], &[]) && id(&args["output_id"])
            }
            _ => false,
        };
    }
    if !mutates(name)
        || !id(&args["score_id"])
        || !canonical_u64(&args["expected_revision"])
        || !args["expected_session_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 256)
    {
        return false;
    }
    let mut required = GUARDS.to_vec();
    if name == CREATE {
        return exact_keys(map, &required, &[]);
    }
    if !digest(&args["expected_score_digest"]) {
        return false;
    }
    required.push("expected_score_digest");
    if name == EDIT {
        required.push("edits");
        exact_keys(map, &required, &[])
            && args["edits"].as_array().is_some_and(|edits| {
                (1..=MAX_EDITS).contains(&edits.len()) && edits.iter().all(valid_edit)
            })
    } else {
        required.push("output_id");
        exact_keys(map, &required, &[]) && id(&args["output_id"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_describes_music_and_only_forwards_explicit_guarded_requests() {
        let mut server = super::super::tests::ready();
        let mut forwarded = Vec::new();
        let mut bridge = |name: &str, args: &Value| {
            forwarded.push((name.to_owned(), args.clone()));
            json!({"ok":true,"result":{"session_token":"s","revision":"5"}})
        };
        let call = |name, arguments| json!({"action":"call","name":name,"arguments":arguments});
        let catalog =
            super::super::tool_catalog::handle(&mut server, &json!({"action":"list"}), &mut bridge);
        for name in [LIST, INSPECT, CREATE, EDIT, RENDER, EXPORT] {
            assert!(catalog["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == name));
        }
        let schema = super::super::tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":EDIT}),
            &mut bridge,
        );
        assert_eq!(
            schema["result"]["inputSchema"]["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "score_id",
                "expected_score_digest",
                "edits"
            ])
        );
        let good = json!({
            "expected_session_token":"s","expected_revision":"4","score_id":"Harbor",
            "expected_score_digest":"a".repeat(64),
            "edits":[{"action":"set_note","pattern_id":"a","pitch":69,"start":0,"duration":4,"velocity":96}]
        });
        for bad in [
            json!({"offset":1,"limit":17}),
            json!({"path":"Music/Harbor.rotsong"}),
        ] {
            assert_eq!(
                super::super::tool_catalog::handle(&mut server, &call(LIST, bad), &mut bridge)
                    ["error"]["code"],
                "invalid_arguments"
            );
        }
        let mut missing = good.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove("expected_session_token");
        for bad in [missing, json!({}), {
            let mut args = good.clone();
            args["edits"][0]["destination"] = json!("Assets/unrelated.wav");
            args
        }] {
            assert_eq!(
                super::super::tool_catalog::handle(&mut server, &call(EDIT, bad), &mut bridge)
                    ["error"]["code"],
                "invalid_arguments"
            );
        }
        assert!(valid(
            INSPECT,
            &json!({"score_id":"Harbor","view":"notes","pattern_id":"a","limit":16})
        ));
        assert!(!valid(
            INSPECT,
            &json!({"score_id":"Harbor","view":"midi","output_id":"../Escape"})
        ));
        assert_eq!(
            super::super::tool_catalog::handle(&mut server, &call(EDIT, good.clone()), &mut bridge)
                ["ok"],
            true
        );
        assert_eq!(forwarded, [(EDIT.to_owned(), good)]);
    }
}
