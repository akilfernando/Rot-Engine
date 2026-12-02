use super::{canonical_u64, exact_keys, object_schema};
use serde_json::{json, Value};

const INSPECT: &str = "visual_script_source_inspect";
const REPLACE: &str = "visual_script_source_replace";

// Leave space for the authenticated bridge envelope around the arguments.
const MAX_ARGUMENT_BYTES: usize = 56 * 1024;
const MAX_ASSET_ID_BYTES: usize = 128;

pub(super) fn supported(name: &str) -> bool {
    matches!(name, INSPECT | REPLACE)
}

pub(super) fn list() -> Vec<Value> {
    let asset_id = json!({"type":"string","minLength":1,"maxLength":MAX_ASSET_ID_BYTES});
    let digest = json!({"type":"string","pattern":"^[0-9a-f]{64}$"});
    let decimal = json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20});
    let offset = json!({"type":"integer","minimum":0,"description":"UTF-8 byte offset."});
    let mut inspect = object_schema(
        json!({"asset_id":asset_id,"offset":offset,"expected_source_digest":digest}),
        vec!["asset_id"],
    );
    inspect["dependentRequired"] =
        json!({"offset":["expected_source_digest"],"expected_source_digest":["offset"]});
    let mut replace = object_schema(
        json!({
            "asset_id":asset_id,
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":decimal,
            "expected_asset_revision":decimal,
            "expected_source_digest":digest,
            "start":offset,
            "end":offset,
            "text":{"type":"string","maxLength":MAX_ARGUMENT_BYTES,"description":"Original JSON for a whole replacement, or text to insert in [start, end). The complete file must compile. Encoded arguments must fit within 56 KiB."}
        }),
        vec![
            "asset_id",
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "expected_source_digest",
            "text",
        ],
    );
    replace["dependentRequired"] = json!({"start":["end"],"end":["start"]});
    vec![
        json!({"name":INSPECT,"inputSchema":inspect,"annotations":{"readOnlyHint":true,"openWorldHint":false}}),
        json!({"name":REPLACE,"inputSchema":replace,"annotations":{"readOnlyHint":false,"openWorldHint":false}}),
    ]
}

pub(super) fn valid(name: &str, args: &Value) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let bounded = |field: &str, limit| {
        args[field]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= limit)
    };
    let digest = || {
        args["expected_source_digest"].as_str().is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    };
    if !bounded("asset_id", MAX_ASSET_ID_BYTES) {
        return false;
    }
    if name == INSPECT {
        return exact_keys(map, &["asset_id"], &["offset", "expected_source_digest"])
            && match map.get("offset") {
                Some(offset) => offset.as_u64().is_some() && digest(),
                None => !map.contains_key("expected_source_digest"),
            };
    }
    exact_keys(
        map,
        &[
            "asset_id",
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "expected_source_digest",
            "text",
        ],
        &["start", "end"],
    ) && bounded("expected_session_token", 256)
        && canonical_u64(&args["expected_revision"])
        && canonical_u64(&args["expected_asset_revision"])
        && digest()
        && args["text"].is_string()
        && match (map.get("start"), map.get("end")) {
            (Some(start), Some(end)) => start
                .as_u64()
                .zip(end.as_u64())
                .is_some_and(|(a, b)| a <= b),
            (None, None) => true,
            _ => false,
        }
        && serde_json::to_vec(args).is_ok_and(|bytes| bytes.len() <= MAX_ARGUMENT_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_operations_discover_and_forward_only_pinned_bounded_requests() {
        let mut server = super::super::tests::ready();
        let call = |name, arguments| json!({"action":"call","name":name,"arguments":arguments});
        for (name, readonly) in [(INSPECT, true), (REPLACE, false)] {
            let describe = super::super::tool_catalog::handle(
                &mut server,
                &json!({"action":"describe","name":name}),
                &mut |_, _| unreachable!(),
            );
            assert_eq!(describe["result"]["annotations"]["readOnlyHint"], readonly);
            if !readonly {
                assert!(describe["result"]["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("expected_session_token")));
            }
        }
        let digest = "a".repeat(64);
        let read = json!({"asset_id":"logic","offset":4096,"expected_source_digest":digest});
        let write = json!({
            "asset_id":"logic","expected_session_token":"scene",
            "expected_revision":1,"expected_asset_revision":9,
            "expected_source_digest":digest,"start":4096,"end":4100,"text":"gate"
        });
        for (name, args) in [(INSPECT, read), (REPLACE, write.clone())] {
            let response = super::super::tool_catalog::handle(
                &mut server,
                &call(name, args),
                &mut |forwarded, args| {
                    assert_eq!(forwarded, name);
                    if name == REPLACE {
                        assert_eq!(args["expected_revision"], "1");
                        assert_eq!(args["expected_asset_revision"], "9");
                    }
                    json!({"ok":true,"result":{}})
                },
            );
            assert_eq!(response["ok"], true);
        }
        for (field, value) in [
            ("expected_session_token", Value::Null),
            ("expected_source_digest", json!("short")),
            ("start", json!(4101)),
            ("text", json!("\u{0000}".repeat(16_000))),
        ] {
            let mut args = write.clone();
            args[field] = value;
            let response = super::super::tool_catalog::handle(
                &mut server,
                &call(REPLACE, args),
                &mut |_, _| unreachable!(),
            );
            assert_eq!(response["error"]["code"], "invalid_arguments");
        }
        assert!(!valid(INSPECT, &json!({"asset_id":"logic","offset":1})));
    }
}
