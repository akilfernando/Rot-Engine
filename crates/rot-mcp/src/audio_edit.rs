//! The effect and snapshot actions of `project_audio_edit`, checked before
//! the editor reads them: reverb and echo with their tuning, a bus's
//! equaliser, compressor and Duck, and the mixer's snapshots. The ranges
//! are the project file's.
use super::{canonical_u64, exact_keys, object_schema};
use rot_scene::audio_mixer::{
    COMPRESSOR_ATTACK_RANGE, COMPRESSOR_MAKEUP_RANGE, COMPRESSOR_RATIO_RANGE,
    COMPRESSOR_RELEASE_RANGE, COMPRESSOR_THRESHOLD_RANGE, DUCK_AMOUNT_RANGE, DUCK_ATTACK_RANGE,
    DUCK_RELEASE_RANGE, DUCK_THRESHOLD_RANGE, ECHO_FEEDBACK_RANGE, ECHO_TIME_RANGE,
    EQ_FREQUENCY_RANGE, EQ_GAIN_RANGE, EQ_WIDTH_RANGE, REVERB_TUNING_RANGE,
};
use serde_json::{json, Map, Value};
use std::ops::RangeInclusive;

/// Reads the mixer a page at a time. Callable through `rot_tools`; not in
/// the advertised list.
pub(super) const INSPECT: &str = "project_audio_inspect";

pub(super) fn inspect_definition() -> Value {
    let offset = |list: &str, next: &str| {
        json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20,
            "description":format!("Read only the {list}, from the {next} of project_audio in scene_inspect or of the page before.")})
    };
    json!({
        "name":INSPECT,
        "inputSchema":object_schema(json!({
            "bus_offset":offset("buses", "next_bus_offset"),
            "snapshot_offset":offset("snapshots", "next_snapshot_offset"),
        }), vec![]),
        "annotations":{"readOnlyHint":true,"openWorldHint":false}
    })
}

pub(super) fn valid_inspect(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| {
        exact_keys(fields, &[], &["bus_offset", "snapshot_offset"])
            && fields.values().all(canonical_u64)
    })
}

type Field = (&'static str, RangeInclusive<f32>);

const AMOUNT: RangeInclusive<f32> = 0.0..=1.0;

fn reverb() -> [Field; 3] {
    [
        ("amount", AMOUNT),
        ("size", REVERB_TUNING_RANGE),
        ("damping", REVERB_TUNING_RANGE),
    ]
}

fn echo() -> [Field; 3] {
    [
        ("amount", AMOUNT),
        ("time_ms", ECHO_TIME_RANGE),
        ("feedback_db", ECHO_FEEDBACK_RANGE),
    ]
}

fn eq() -> [Field; 7] {
    [
        ("low_hz", EQ_FREQUENCY_RANGE),
        ("low_db", EQ_GAIN_RANGE),
        ("mid_hz", EQ_FREQUENCY_RANGE),
        ("mid_db", EQ_GAIN_RANGE),
        ("mid_octaves", EQ_WIDTH_RANGE),
        ("high_hz", EQ_FREQUENCY_RANGE),
        ("high_db", EQ_GAIN_RANGE),
    ]
}

fn compressor() -> [Field; 5] {
    [
        ("threshold_db", COMPRESSOR_THRESHOLD_RANGE),
        ("ratio", COMPRESSOR_RATIO_RANGE),
        ("attack_ms", COMPRESSOR_ATTACK_RANGE),
        ("release_ms", COMPRESSOR_RELEASE_RANGE),
        ("makeup_db", COMPRESSOR_MAKEUP_RANGE),
    ]
}

fn duck() -> [Field; 4] {
    [
        ("threshold_db", DUCK_THRESHOLD_RANGE),
        ("amount_db", DUCK_AMOUNT_RANGE),
        ("attack_ms", DUCK_ATTACK_RANGE),
        ("release_ms", DUCK_RELEASE_RANGE),
    ]
}

pub(super) fn is_effect(action: Option<&str>) -> bool {
    matches!(
        action,
        Some("set_reverb" | "set_echo" | "set_eq" | "set_compressor" | "set_duck")
    )
}

/// The snapshot actions, which name a snapshot instead of a bus.
pub(super) fn is_snapshot(action: Option<&str>) -> bool {
    matches!(
        action,
        Some("capture_snapshot" | "apply_snapshot" | "rename_snapshot" | "remove_snapshot")
    )
}

fn snapshot_name(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|name| !name.trim().is_empty() && name.len() <= 128)
}

/// Whether a snapshot action has exactly its fields: `name`, `new_name` to
/// rename, and an optional true or false `effects` to capture.
pub(super) fn valid_snapshot(action: Option<&str>, edit: &Map<String, Value>) -> bool {
    let rename = action == Some("rename_snapshot");
    let effects = edit
        .get("effects")
        .filter(|_| action == Some("capture_snapshot"));
    edit.len() == if rename || effects.is_some() { 3 } else { 2 }
        && effects.is_none_or(Value::is_boolean)
        && edit.get("name").is_some_and(snapshot_name)
        && (!rename || edit.get("new_name").is_some_and(snapshot_name))
}

/// A Duck's fields: `listen_to`, a bus ID, and the ranged numbers.
fn valid_duck(object: &Map<String, Value>) -> bool {
    let listen_ok = object.get("listen_to").is_none_or(|id| {
        id.as_str()
            .is_some_and(|id| rot_scene::validate_id(id).is_ok())
    });
    listen_ok
        && (object.keys().all(|key| key == "listen_to") || numbers(object, &duck(), &["listen_to"]))
}

/// Whether every given field is known and a number in its range, and at
/// least one is given.
fn numbers(object: &Map<String, Value>, fields: &[Field], skip: &[&str]) -> bool {
    let given = object
        .keys()
        .filter(|key| !skip.contains(&key.as_str()))
        .collect::<Vec<_>>();
    !given.is_empty()
        && given.iter().all(|key| {
            fields.iter().any(|(name, range)| {
                name == key
                    && object[key.as_str()]
                        .as_f64()
                        .is_some_and(|value| range.contains(&(value as f32)))
            })
        })
}

/// Whether an effect action's fields are complete and in range. `edit`
/// has already been checked for `action` and `bus_id`.
pub(super) fn valid(action: Option<&str>, edit: &Map<String, Value>) -> bool {
    let fixed = ["action", "bus_id"];
    match action {
        Some("set_reverb") => numbers(edit, &reverb(), &fixed),
        Some("set_echo") => numbers(edit, &echo(), &fixed),
        Some("set_duck") => {
            edit.len() == 3
                && match edit.get("duck") {
                    Some(Value::Null) => true,
                    Some(Value::Object(object)) => object.is_empty() || valid_duck(object),
                    _ => false,
                }
        }
        Some(action @ ("set_eq" | "set_compressor")) => {
            let (key, fields): (&str, &[Field]) = if action == "set_eq" {
                ("eq", &eq())
            } else {
                ("compressor", &compressor())
            };
            edit.len() == 3
                && match edit.get(key) {
                    Some(Value::Null) => true,
                    Some(Value::Object(object)) => {
                        object.is_empty() || numbers(object, fields, &[])
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

/// A limit as written in the file, such as 0.1 rather than its f32 bits.
fn plain(limit: f32) -> f64 {
    limit.to_string().parse().unwrap_or(f64::from(limit))
}

fn properties(fields: &[Field]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(name, range)| {
                (
                    (*name).to_owned(),
                    json!({"type":"number","minimum":plain(*range.start()),"maximum":plain(*range.end())}),
                )
            })
            .collect(),
    )
}

/// The schemas of the effect and snapshot actions, for `rot_tools`
/// describe.
pub(super) fn schemas(id: &Value) -> [Value; 9] {
    let object = |properties: Value| json!({"type":"object","properties":properties,"additionalProperties":false});
    let mut reverb_fields = properties(&reverb());
    reverb_fields["action"] = json!({"const":"set_reverb"});
    reverb_fields["bus_id"] = id.clone();
    let mut duck_fields = properties(&duck());
    duck_fields["listen_to"] = id.clone();
    let name = json!({"type":"string","minLength":1,"maxLength":128});
    let snapshot = |action: &str, rename: bool| {
        let mut fields = json!({"action":{"const":action},"name":name});
        let mut required = vec!["action", "name"];
        if rename {
            fields["new_name"] = name.clone();
            required.push("new_name");
        }
        if action == "capture_snapshot" {
            fields["effects"] = json!({"type":"boolean","description":"Also store each bus's filters, EQ, reverb, echo and compressor. Left out: a new snapshot holds volumes only and an existing one keeps its kind."});
        }
        json!({"type":"object","properties":fields,"required":required,"additionalProperties":false})
    };
    let mut echo_fields = properties(&echo());
    echo_fields["action"] = json!({"const":"set_echo"});
    echo_fields["bus_id"] = id.clone();
    [
        json!({"type":"object","properties":reverb_fields,"required":["action","bus_id"],"minProperties":3,"additionalProperties":false}),
        json!({"type":"object","properties":echo_fields,"required":["action","bus_id"],"minProperties":3,"additionalProperties":false}),
        json!({"type":"object","properties":{
            "action":{"const":"set_eq"},"bus_id":id,
            "eq":{"oneOf":[{"type":"null"},object(properties(&eq()))]}
        },"required":["action","bus_id","eq"],"additionalProperties":false}),
        json!({"type":"object","properties":{
            "action":{"const":"set_compressor"},"bus_id":id,
            "compressor":{"oneOf":[{"type":"null"},object(properties(&compressor()))]}
        },"required":["action","bus_id","compressor"],"additionalProperties":false}),
        json!({"type":"object","properties":{
            "action":{"const":"set_duck"},"bus_id":id,
            "duck":{"oneOf":[{"type":"null"},object(duck_fields)]}
        },"required":["action","bus_id","duck"],"additionalProperties":false}),
        snapshot("capture_snapshot", false),
        snapshot("apply_snapshot", false),
        snapshot("rename_snapshot", true),
        snapshot("remove_snapshot", false),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ready, tool_catalog};

    #[test]
    fn the_mixer_is_read_in_pages_through_the_catalog() {
        let mut server = ready();
        let described = tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":INSPECT}),
            &mut |_, _| unreachable!(),
        );
        assert_eq!(described["result"]["annotations"]["readOnlyHint"], true);
        assert!(!tool_catalog::advertised(INSPECT));
        let mut sent = Vec::new();
        for (arguments, allowed) in [
            (json!({}), true),
            (json!({"snapshot_offset":"12"}), true),
            (json!({"bus_offset":"0","snapshot_offset":"3"}), true),
            (json!({"snapshot_offset":-1}), false),
            (json!({"snapshot_offset":"012"}), false),
            (json!({"offset":"1"}), false),
        ] {
            let reply = tool_catalog::handle(
                &mut server,
                &json!({"action":"call","name":INSPECT,"arguments":arguments}),
                &mut |name, arguments| {
                    sent.push((name.to_owned(), arguments.clone()));
                    json!({"ok":true,"result":{}})
                },
            );
            assert_eq!(reply["ok"], allowed, "{arguments}: {reply}");
            if allowed {
                assert_eq!(sent.pop(), Some((INSPECT.to_owned(), arguments)));
            }
            assert!(sent.is_empty());
        }
    }
}
