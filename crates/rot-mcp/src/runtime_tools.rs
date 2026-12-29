//! Asynchronous editor-owned playback tooling; no VM work in this adapter.
use serde_json::{json, Map, Value};

pub(super) const AUDIO_INSPECT: &str = "behavior_runtime_audio_inspect";

const TOOLS: &[(&str, &str, &[&str])] = &[
    ("behavior_runtime_state", "Read at most16 captured committed state fields from one binding. Pin inspect.frame_run_id, committed tick, source hash (nullable) and default-schema hash. Supply expected_commit_revision for captured runs, including historical reads. Explicitly labelled historical frames remain readable after errors or Stop. Changed-frame continuation rejects. Read-only snapshot access.", &["expected_run_id","expected_tick","binding_id","source_hash","schema_hash"]),
    ("behavior_runtime_variables", "Read one committed Game Variable by variable name. Pin the current frame_run_id, tick and commit_revision from behavior_runtime_inspect. Historical frames and pending operations reject.", &["expected_run_id","expected_tick","expected_commit_revision","variable"]),
    ("behavior_runtime_inspect", "Inspect cached runtime state, bounded object and group-local transform pages and scalar operation receipts. Input metadata describes the accepted map/ownership epoch; last_committed_input describes only a matching committed tick, never current physical keys. Historical input details are available only while the current retained frame matches that receipt. Never waits on scripts.", &[]),
    (AUDIO_INSPECT, "Read the base and effective reverb target for one mixer bus on the current committed Play tick.", &["bus_id","expected_run_id"]),
    ("behavior_runtime_reset", "Queue an authored snapshot Reset. Returns operation/run identity immediately; inspect completion. Unfinished source is preserved on failure.", &[]),
    ("behavior_runtime_play", "Queue fixed-step playback for the inspected run. Does not change authored data.", &["expected_run_id"]),
    ("behavior_runtime_pause", "Pause between atomic ticks.", &["expected_run_id"]),
    ("behavior_runtime_step", "Queue one complete atomic fixed tick while paused. Omit all input fields for a neutral tick, or supply all four input fields to pin one frame to the exact run/map/ownership epoch/committed tick. Supplied input never becomes held native input. Playing, pending operations and physical input ownership reject without implicit pause; inspect the operation receipt before further work and never replay an unknown outcome.", &["expected_run_id"]),
    ("behavior_runtime_stop", "Cancel the inspected run immediately and return authored display; inspect asynchronous cleanup.", &["expected_run_id"]),
    ("script_debugger_inspect", "Page through saved project breakpoints and watches and identify the current stop. Pin expected_run_id and expected_stop_id to read a page of that stop's call stack and locals, with each watch's value in the stopped frame. Offset selects the page of breakpoints or Lua value nodes. In a Visual Script, breakpoints, the stop and its frames name the action by its path in the file, such as events[0].actions[2]; watch v.name for a variable.", &[]),
    ("script_debugger_breakpoint", "Set, enable, disable or remove one project breakpoint shared with the Script Debugger panel, or replace its watch list. Use an asset ID and a positive line number, or for a Visual Script the path of an action, such as events[0].actions[2].then[0]. Set requires the accepted Lua source hash and enabled flag. Remove also works if the asset is missing. Operation watches takes up to 32 dotted paths such as self.target.name: a local, then entry names or numbers. A watch is never run as code.", &["operation"]),
    ("script_debugger_resume", "Resume the exact current Script Debugger stop: step over one Lua line, step into the next line that runs (inside a called function too), step out to the caller, or continue. In a Visual Script a step goes to the next action, after a wait too. Resuming consumes the stop identity. When the worker is busy, inspect before retrying.", &["mode","expected_run_id","expected_stop_id"]),
];
const INPUT_FIELDS: &[&str] = &[
    "input_frame",
    "expected_tick",
    "expected_map_identity",
    "expected_input_epoch",
];

/// The most watches the Script Debugger keeps.
const MAX_WATCHES: usize = 32;
/// A watch path: a local's name, then entry names or integer indexes.
const WATCH_PATTERN: &str =
    "^([0-9]+|[A-Za-z_][A-Za-z0-9_]*)(\\.([0-9]+|[A-Za-z_][A-Za-z0-9_]*))*$";

fn valid_watches(value: &Value) -> bool {
    value.as_array().is_some_and(|paths| {
        paths.len() <= MAX_WATCHES
            && paths.iter().enumerate().all(|(index, path)| {
                path.as_str().is_some_and(valid_watch) && !paths[..index].contains(path)
            })
    })
}

/// The editor's rule (`rot_behavior::debug::valid_watch`), kept here so the
/// adapter rejects a bad path before forwarding it.
fn valid_watch(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 128
        && path.split('.').all(|part| {
            let bytes = part.as_bytes();
            !bytes.is_empty()
                && (bytes.iter().all(u8::is_ascii_digit)
                    || (!bytes[0].is_ascii_digit()
                        && bytes
                            .iter()
                            .all(|c| c.is_ascii_alphanumeric() || *c == b'_')))
        })
}

pub fn supported(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.0 == name)
}
fn read_only(name: &str) -> bool {
    matches!(
        name,
        "behavior_runtime_inspect"
            | "behavior_runtime_state"
            | "behavior_runtime_variables"
            | AUDIO_INSPECT
            | "script_debugger_inspect"
    )
}
fn fields(name: &str) -> Option<Vec<&'static str>> {
    let mut required = TOOLS.iter().find(|tool| tool.0 == name)?.2.to_vec();
    if name != "behavior_runtime_inspect" {
        required.extend(["expected_session_token", "expected_revision"]);
    }
    Some(required)
}
fn optional(name: &str) -> &'static [&'static str] {
    match name {
        "behavior_runtime_inspect" => &["offset", "operation_id"],
        "behavior_runtime_state" => &["offset", "expected_commit_revision"],
        AUDIO_INSPECT => &["expected_tick"],
        "behavior_runtime_step" => INPUT_FIELDS,
        "script_debugger_inspect" => &["expected_run_id", "expected_stop_id", "offset"],
        "script_debugger_breakpoint" => &[
            "asset_id",
            "line",
            "action",
            "expected_source_hash",
            "enabled",
            "watches",
        ],
        _ => &[],
    }
}
fn input_frame_schema() -> Value {
    json!({"type":"object","maxProperties":rot_scene::input::MAX_ACTIONS,
        "propertyNames":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[$A-Za-z0-9_.-]+$"},
        "properties":{"$keys":{},"$pads":{},"$commands":{},"$device":{},"$touches":{"type":"object","description":"Fingers on a touch screen: {\"type\":\"touches\",\"touches\":[...]}, up to 10. Each has id 1 to 10, phase began, moved, ended or cancelled, x and y in Game view pixels, nx and ny from 0 to 1; dx, dy, ui and mouse are optional. A finger begins before it moves or ends."}},
        "additionalProperties":{"oneOf":[
            super::object_schema(json!({"type":{"const":"button"},"held":{"type":"boolean"},"pressed":{"type":"boolean"},"released":{"type":"boolean"}}), vec!["type","held","pressed","released"]),
            super::object_schema(json!({"type":{"const":"axis1d"},"value":{"type":"number","description":"Keyboard-only axes use -1, 0 or 1. Gamepad axes accept fractional values between -1 and 1. Mouse axes accept fractional deltas."}}), vec!["type","value"]),
            super::object_schema(json!({"type":{"const":"axis2d"},"x":{"type":"number"},"y":{"type":"number"}}), vec!["type","x","y"])
        ]},"description":"Sparse stable action-ID map, at most 256 entries. Omitted actions are neutral. Button edges may both be true for a short tap. The editor validates IDs and value kinds against the immutable accepted map before enqueue and again at tick admission."})
}
fn valid_raw_keys(value: &Value) -> bool {
    value.as_object().is_some_and(|keys| {
        keys.get("type").and_then(Value::as_str) == Some("keys")
            && super::exact_keys(keys, &["type"], &["held", "pressed", "released"])
            && ["held", "pressed", "released"].iter().all(|field| {
                keys.get(*field).is_none_or(|list| {
                    list.as_array().is_some_and(|list| {
                        list.iter().all(|key| {
                            key.as_str().is_some_and(|key| {
                                rot_scene::input::InputKey::from_id(key).is_some()
                            })
                        })
                    })
                })
            })
    })
}

/// The `$pads` entry: slots "1" to "4", each `{connected, actions}`.
/// The editor checks the action IDs and values against the map.
fn valid_pads(value: &Value) -> bool {
    matches!(
        serde_json::from_value::<rot_scene::input::ActionValue>(value.clone()),
        Ok(rot_scene::input::ActionValue::Pads(_))
    )
}

/// The `$commands` entry: typed lines for scripts' `host.commands`, run
/// at the start of the tick this step takes.
fn valid_commands(value: &Value) -> bool {
    use rot_scene::input::{command_line_problem, ActionValue, MAX_COMMAND_LINES};
    match serde_json::from_value::<ActionValue>(value.clone()) {
        Ok(ActionValue::Commands { lines }) => {
            lines.len() <= MAX_COMMAND_LINES
                && lines
                    .iter()
                    .all(|line| command_line_problem(line).is_none())
        }
        _ => false,
    }
}

/// The `$device` entry: which device `host.input_device` reads this tick.
fn valid_device(value: &Value) -> bool {
    matches!(
        serde_json::from_value::<rot_scene::input::ActionValue>(value.clone()),
        Ok(rot_scene::input::ActionValue::Device { .. })
    )
}

/// The `$touches` entry: the fingers `host.touches` reads this tick.
fn valid_touches(value: &Value) -> bool {
    use rot_scene::input::{ActionFrame, ActionMap, TOUCHES_ID};
    let mut frame = Map::new();
    frame.insert(TOUCHES_ID.into(), value.clone());
    serde_json::from_value::<ActionFrame>(Value::Object(frame))
        .is_ok_and(|frame| frame.validate_only_against(&ActionMap::new()).is_ok())
}

fn special(id: &str) -> bool {
    rot_scene::input::SPECIAL_ENTRIES.contains(&id)
}

fn valid_input_frame(value: &Value) -> bool {
    value.as_object().is_some_and(|frame| {
        let raw = frame.get(rot_scene::input::RAW_KEYS_ID);
        let pads = frame.get(rot_scene::input::PADS_ID);
        let commands = frame.get(rot_scene::input::COMMANDS_ID);
        let device = frame.get(rot_scene::input::DEVICE_ID);
        let touches = frame.get(rot_scene::input::TOUCHES_ID);
        frame.keys().filter(|id| !special(id)).count() <= rot_scene::input::MAX_ACTIONS
            && raw.is_none_or(valid_raw_keys)
            && pads.is_none_or(valid_pads)
            && commands.is_none_or(valid_commands)
            && device.is_none_or(valid_device)
            && touches.is_none_or(valid_touches)
            && frame
                .iter()
                .filter(|(id, _)| !special(id))
                .all(|(id, value)| {
                    !id.is_empty()
                        && id.len() <= 128
                        && id
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
                        && value.as_object().is_some_and(|value| {
                            match value.get("type").and_then(Value::as_str) {
                                Some("button") => {
                                    super::exact_keys(
                                        value,
                                        &["type", "held", "pressed", "released"],
                                        &[],
                                    ) && ["held", "pressed", "released"]
                                        .iter()
                                        .all(|field| value[*field].is_boolean())
                                }
                                Some("axis1d") => {
                                    super::exact_keys(value, &["type", "value"], &[])
                                        && value["value"].as_f64().is_some_and(f64::is_finite)
                                }
                                Some("axis2d") => {
                                    super::exact_keys(value, &["type", "x", "y"], &[])
                                        && ["x", "y"].iter().all(|axis| {
                                            value[*axis].as_f64().is_some_and(f64::is_finite)
                                        })
                                }
                                _ => false,
                            }
                        })
                })
    })
}

pub(super) fn step_hint(args: &Map<String, Value>) -> Option<String> {
    if !INPUT_FIELDS.iter().any(|field| args.contains_key(*field)) {
        return None;
    }
    let missing = INPUT_FIELDS
        .iter()
        .copied()
        .filter(|field| !args.contains_key(*field))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Some(format!(
            "Step with supplied input is missing {}. Read tick, input.map_identity and input.epoch from behavior_runtime_inspect before supplying an input_frame.",
            missing.join(", ")
        ));
    }
    let frame = &args["input_frame"];
    if valid_input_frame(frame) {
        return None;
    }
    if frame.get("$pads").is_some_and(|pads| !valid_pads(pads)) {
        return Some(concat!(
            r#"Gamepad slots use {"$pads":{"type":"pads","2":{"connected":true,"actions":{"jump":{"type":"button","held":true,"pressed":true,"released":false}}}}}."#,
            " Slots are 1 to 4. See topic:editor_context."
        ).into());
    }
    if frame
        .get("$commands")
        .is_some_and(|lines| !valid_commands(lines))
    {
        return Some(
            concat!(
                r#"Typed commands use {"$commands":{"type":"commands","lines":["help"]}}: "#,
                "up to 16 lines of at most 256 bytes. Replies show in the editor Console."
            )
            .into(),
        );
    }
    if frame
        .get("$device")
        .is_some_and(|device| !valid_device(device))
    {
        return Some(
            concat!(
                r#"The device in use is {"$device":{"type":"device","device":"gamepad"}}, "#,
                r#""touch", or "keyboard", which a frame without it means."#
            )
            .into(),
        );
    }
    if frame
        .get("$touches")
        .is_some_and(|touches| !valid_touches(touches))
    {
        return Some(
            concat!(
                r#"Fingers use {"$touches":{"type":"touches","touches":[{"id":1,"phase":"began","x":40,"y":60,"nx":0.1,"ny":0.2}]}}. "#,
                "IDs are 1 to 10, once each. Phases are began, moved, ended and cancelled."
            )
            .into(),
        );
    }
    if frame.get("$keys").is_some_and(|raw| !valid_raw_keys(raw)) {
        return Some(concat!(
            r#"Raw input uses {"$keys":{"type":"keys","pressed":["space"]}}."#,
            " To fire a named Button bound to Space, find its action ID with behavior_inspect kind actions and supply that action instead. See topic:editor_context."
        ).into());
    }
    Some(concat!(
        "input_frame maps action IDs from behavior_inspect kind actions to values. For a Button press use ",
        r#"{"jump":{"type":"button","held":true,"pressed":true,"released":false}}."#,
        " Use the scene's Button ID in place of jump. See topic:editor_context for Button and axis values."
    ).into())
}

fn shape(field: &str) -> Value {
    match field {
        "expected_commit_revision"
        | "expected_revision"
        | "operation_id"
        | "offset"
        | "expected_tick"
        | "expected_input_epoch"
        | "expected_stop_id" => {
            json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20})
        }
        "source_hash" | "schema_hash" | "expected_map_identity" | "expected_source_hash" => {
            json!({"type":"string","pattern":"^[0-9a-f]{64}$"})
        }
        "input_frame" => input_frame_schema(),
        "asset_id" | "bus_id" => {
            json!({"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$"})
        }
        "line" => json!({"type":"string","pattern":"^[1-9][0-9]*$","maxLength":10}),
        "action" => {
            json!({"type":"string","minLength":1,"maxLength":256,"pattern":r"^[a-z0-9_.\[\]]+$"})
        }
        "enabled" => json!({"type":"boolean"}),
        "operation" => json!({"enum":["set","remove","watches"]}),
        "mode" => json!({"enum":["step","step_into","step_out","continue"]}),
        "watches" => json!({"type":"array","maxItems":MAX_WATCHES,"uniqueItems":true,
            "items":{"type":"string","minLength":1,"maxLength":128,"pattern":WATCH_PATTERN}}),
        _ => {
            json!({"type":"string","minLength":1,"maxLength":if field=="expected_session_token" {256}else{128}})
        }
    }
}
pub fn list() -> Vec<Value> {
    TOOLS.iter().map(|(name,description,_)| {
        let required=fields(name).unwrap();
        let properties:Map<String,Value>=required.iter().copied().chain(optional(name).iter().copied()).map(|field|(field.into(),shape(field))).collect();
        let mut schema = super::object_schema(Value::Object(properties), required);
        if *name == "behavior_runtime_state" {
            schema["properties"]["source_hash"]["type"] = json!(["string","null"]);
        }
        if *name == "behavior_runtime_step" {
            let dependencies:Map<String,Value> = INPUT_FIELDS.iter().map(|field| ((*field).into(), json!(INPUT_FIELDS.iter().filter(|other| *other != field).collect::<Vec<_>>()))).collect();
            schema["dependentRequired"] = Value::Object(dependencies);
        }
        if *name == "script_debugger_inspect" {
            schema["dependentRequired"] = json!({"expected_run_id":["expected_stop_id"],"expected_stop_id":["expected_run_id"]});
        }
        if *name == "script_debugger_breakpoint" {
            schema["allOf"] = json!([{
                "if":{"properties":{"operation":{"const":"set"}}},
                "then":{"required":["enabled","expected_source_hash"]},
                "else":{"not":{"anyOf":[{"required":["enabled"]},{"required":["expected_source_hash"]}]}}
            },{
                "if":{"properties":{"operation":{"const":"watches"}}},
                "then":{"required":["watches"],"not":{"anyOf":[{"required":["asset_id"]},{"required":["line"]},{"required":["action"]}]}},
                "else":{"required":["asset_id"],"not":{"required":["watches"]},
                    "oneOf":[{"required":["line"]},{"required":["action"]}]}
            }]);
        }
        json!({"name":name,"description":description,"inputSchema":schema,"annotations":{"readOnlyHint":read_only(name),"openWorldHint":false}})
    }).collect()
}
pub fn valid(name: &str, args: &Value) -> bool {
    let Some(required) = fields(name) else {
        return false;
    };
    let Some(args) = args.as_object() else {
        return false;
    };
    if !required.iter().all(|field| args.contains_key(*field)) {
        return false;
    }
    if name == "behavior_runtime_step" {
        let present = INPUT_FIELDS
            .iter()
            .filter(|field| args.contains_key(**field))
            .count();
        if present != 0 && present != INPUT_FIELDS.len() {
            return false;
        }
    }
    if name == "script_debugger_inspect"
        && args.contains_key("expected_run_id") != args.contains_key("expected_stop_id")
    {
        return false;
    }
    if name == "script_debugger_breakpoint" {
        let set = args["operation"] == "set";
        if set != args.contains_key("expected_source_hash") || set != args.contains_key("enabled") {
            return false;
        }
        let watches = args["operation"] == "watches";
        if watches != args.contains_key("watches")
            || watches == args.contains_key("asset_id")
            || watches == (args.contains_key("line") || args.contains_key("action"))
            || args.contains_key("line") && args.contains_key("action")
        {
            return false;
        }
    }
    args.iter().all(|(field, value)| {
        if !required.contains(&field.as_str()) && !optional(name).contains(&field.as_str()) {
            return false;
        }
        match field.as_str() {
            "source_hash" if name == "behavior_runtime_state" && value.is_null() => true,
            "expected_commit_revision"
            | "expected_revision"
            | "offset"
            | "operation_id"
            | "expected_tick"
            | "expected_input_epoch"
            | "expected_stop_id" => super::canonical_u64(value),
            "line" => {
                super::canonical_u64(value)
                    && value
                        .as_str()
                        .and_then(|line| line.parse::<u32>().ok())
                        .is_some_and(|line| line > 0)
            }
            "action" => value.as_str().is_some_and(|path| {
                (1..=256).contains(&path.len())
                    && path.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || b"_.[]".contains(&byte)
                    })
            }),
            "enabled" => value.is_boolean(),
            "operation" => matches!(value.as_str(), Some("set" | "remove" | "watches")),
            "mode" => matches!(
                value.as_str(),
                Some("step" | "step_into" | "step_out" | "continue")
            ),
            "watches" => valid_watches(value),
            "asset_id" | "bus_id" => value
                .as_str()
                .is_some_and(|id| rot_scene::validate_id(id).is_ok()),
            "input_frame" => valid_input_frame(value),
            "source_hash" | "schema_hash" | "expected_map_identity" | "expected_source_hash" => {
                value.as_str().is_some_and(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
            }
            _ => value.as_str().is_some_and(|s| {
                !s.is_empty()
                    && s.len()
                        <= if field == "expected_session_token" {
                            256
                        } else {
                            128
                        }
            }),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_inspection_is_hidden_read_only_and_forwards_exact_pins() {
        use super::super::{tests::ready, tool_catalog, tool_description};

        let mut server = ready();
        server.observe_guards(&json!({"session_token":"other-scene","revision":"6"}));
        let request = |arguments| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":arguments}}))
            .unwrap()
        };
        let list = server
            .handle(&request(json!({"action":"list"})), |_, _| unreachable!())
            .unwrap();
        assert!(list["result"]["structuredContent"]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == AUDIO_INSPECT));
        assert!(!tool_catalog::advertised(AUDIO_INSPECT));
        assert!(tool_description("behavior_runtime_inspect").contains(AUDIO_INSPECT));

        let description = server
            .handle(
                &request(json!({"action":"describe","name":AUDIO_INSPECT})),
                |_, _| unreachable!(),
            )
            .unwrap();
        let described = &description["result"]["structuredContent"]["result"];
        assert_eq!(described["annotations"]["readOnlyHint"], true);
        assert_eq!(
            described["inputSchema"]["required"],
            json!([
                "bus_id",
                "expected_run_id",
                "expected_session_token",
                "expected_revision",
            ])
        );
        assert_eq!(
            described["inputSchema"]["properties"]["expected_tick"]["type"],
            "string"
        );

        let call = |arguments| {
            request(json!({"action":"call","name":AUDIO_INSPECT,"arguments":arguments}))
        };
        let base = json!({"bus_id":"sfx","expected_run_id":"1:2:3",
            "expected_session_token":"session","expected_revision":"3"});
        let mut tick = base.clone();
        tick["expected_tick"] = json!("9007199254740993");
        for missing in fields(AUDIO_INSPECT).unwrap() {
            let mut args = tick.clone();
            args.as_object_mut().unwrap().remove(missing);
            let response = server.handle(&call(args), |_, _| unreachable!()).unwrap();
            assert_eq!(
                response["result"]["structuredContent"]["error"]["code"],
                "invalid_arguments"
            );
        }
        for (field, value) in [
            ("bus_id", json!("Audio/SFX")),
            ("expected_run_id", json!("")),
            ("expected_tick", json!("01")),
            ("expected_tick", json!("18446744073709551616")),
            ("expected_commit_revision", json!("2")),
        ] {
            let mut args = tick.clone();
            args[field] = value;
            let response = server.handle(&call(args), |_, _| unreachable!()).unwrap();
            assert_eq!(
                response["result"]["structuredContent"]["error"]["code"],
                "invalid_arguments"
            );
        }

        let stale = json!({"ok":false,"error":{"code":"stale_run"}});
        let mix = json!({"ok":true,"result":{"run_id":"1:2:3","tick":"9007199254740993",
            "commit_revision":"4","output_status":"paused","listener_position":[0,1,0],
            "bus_id":"sfx","base_reverb":0.0,"target_reverb":0.7}});
        for (args, outcome) in [(base, stale), (tick, mix)] {
            let mut calls = 0;
            let response = server
                .handle(&call(args.clone()), |name, forwarded| {
                    calls += 1;
                    assert_eq!(name, AUDIO_INSPECT);
                    assert_eq!(forwarded, &args);
                    outcome.clone()
                })
                .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(response["result"]["structuredContent"], outcome);
        }
    }

    #[test]
    fn project_debugger_is_discoverable_and_forwards_guarded_control() {
        let mut server = super::super::tests::ready();
        let request = |args: Value| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":args}}))
            .unwrap()
        };
        let discover = server
            .handle(&request(json!({"action":"list"})), |_, _| {
                panic!("local discovery")
            })
            .unwrap();
        let definitions = &discover["result"]["structuredContent"]["result"]["tools"];
        assert!(definitions
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "script_debugger_breakpoint"));

        let args = json!({"operation":"set","asset_id":"turn","line":"5","enabled":true,
            "expected_source_hash":"ab".repeat(32),"expected_session_token":"session","expected_revision":"2"});
        let name = "script_debugger_breakpoint";
        assert!(valid(name, &args));
        let reject = json!({"ok":false,"error":{"code":"stale_source_hash","message":"Inspect the current Lua asset."}});
        let response = server
            .handle(
                &request(json!({"action":"call","name":name,"arguments":args})),
                |forwarded, arguments| {
                    assert_eq!(forwarded, name);
                    assert_eq!(arguments, &args);
                    reject.clone()
                },
            )
            .unwrap();
        assert_eq!(response["result"]["structuredContent"], reject);

        let mut invalid = args;
        for (field, value) in [
            ("line", json!("0")),
            ("line", json!(5)),
            ("operation", json!("remove")),
            ("asset_id", json!("Assets/turn.lua")),
        ] {
            let original = std::mem::replace(&mut invalid[field], value);
            assert!(!valid(name, &invalid), "{field}");
            invalid[field] = original;
        }
        assert!(!valid(
            "script_debugger_inspect",
            &json!({
                "expected_session_token":"session", "expected_revision":"2", "expected_stop_id":"3"
            })
        ));
    }

    // P5B-219: Step Into and Step Out reach the editor as resume modes, and the
    // watch list is replaced through the breakpoint tool, never as code.
    #[test]
    fn debugger_steps_into_and_out_and_sets_watches() {
        let mut server = super::super::tests::ready();
        let request = |args: Value| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"rot_tools","arguments":args}}))
            .unwrap()
        };
        let guards = json!({"expected_session_token":"session","expected_revision":"2"});
        let with = |extra: Value| {
            let mut args = guards.clone();
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            args
        };
        for mode in ["step", "step_into", "step_out", "continue"] {
            let args = with(json!({"mode":mode,"expected_run_id":"1:2:3","expected_stop_id":"4"}));
            assert!(valid("script_debugger_resume", &args), "{mode}");
            let accepted = json!({"ok":true,"result":{"accepted":true}});
            let response = server
                .handle(
                    &request(
                        json!({"action":"call","name":"script_debugger_resume","arguments":args}),
                    ),
                    |forwarded, arguments| {
                        assert_eq!(forwarded, "script_debugger_resume");
                        assert_eq!(arguments["mode"], mode);
                        accepted.clone()
                    },
                )
                .unwrap();
            assert_eq!(response["result"]["structuredContent"], accepted);
        }
        assert!(!valid(
            "script_debugger_resume",
            &with(json!({"mode":"step_over","expected_run_id":"1:2:3","expected_stop_id":"4"}))
        ));
        let name = "script_debugger_breakpoint";
        let watches =
            with(json!({"operation":"watches","watches":["speed","self.target.name","list.1"]}));
        assert!(valid(name, &watches));
        assert!(valid(
            name,
            &with(json!({"operation":"watches","watches":[]}))
        ));
        for bad in [
            json!({"operation":"watches"}),
            json!({"operation":"watches","watches":["speed + 1"]}),
            json!({"operation":"watches","watches":["f()"]}),
            json!({"operation":"watches","watches":["a","a"]}),
            json!({"operation":"watches","watches":vec!["a"; 33]}),
            json!({"operation":"watches","watches":["a"],"asset_id":"turn","line":"5"}),
            json!({"operation":"remove","watches":["a"],"asset_id":"turn","line":"5"}),
            json!({"operation":"remove"}),
            json!({"operation":"remove","asset_id":"gate","line":"5","action":"events[0].actions[0]"}),
            json!({"operation":"remove","asset_id":"gate","action":""}),
            json!({"operation":"remove","asset_id":"gate","action":"events[0]; os.exit()"}),
            json!({"operation":"watches","watches":["a"],"action":"events[0].actions[0]"}),
        ] {
            assert!(!valid(name, &with(bad.clone())), "{bad}");
        }
        // A Visual Script's breakpoint names an action in place of the line.
        let action = "events[0].actions[2].then[0]";
        assert!(valid(
            name,
            &with(
                json!({"operation":"set","asset_id":"gate","action":action,"enabled":true,
                "expected_source_hash":"ab".repeat(32)})
            )
        ));
        assert!(valid(
            name,
            &with(json!({"operation":"remove","asset_id":"gate","action":action}))
        ));
        let changed = json!({"ok":true,"result":{"changed":true}});
        let response = server
            .handle(
                &request(json!({"action":"call","name":name,"arguments":watches})),
                |forwarded, arguments| {
                    assert_eq!(forwarded, name);
                    assert_eq!(arguments["watches"][1], "self.target.name");
                    changed.clone()
                },
            )
            .unwrap();
        assert_eq!(response["result"]["structuredContent"], changed);
        let schema = list()
            .into_iter()
            .find(|tool| tool["name"] == "script_debugger_resume")
            .unwrap();
        assert_eq!(
            schema["inputSchema"]["properties"]["mode"]["enum"],
            json!(["step", "step_into", "step_out", "continue"])
        );
    }

    // Unique adapter boundary: input pins are all-or-none, frames are bounded
    // before forwarding, and neutral legacy Step is not silently rewritten.
    #[test]
    fn a_supplied_step_may_carry_raw_keys_by_key_id() {
        let mut args = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"4","expected_map_identity":"ab".repeat(32),
            "expected_input_epoch":"1"});
        for frame in [
            json!({"$keys":{"type":"keys","held":["w","left_shift"],"pressed":["space"]}}),
            json!({"$keys":{"type":"keys"},"move":{"type":"axis2d","x":0.5,"y":0}}),
        ] {
            args["input_frame"] = frame;
            assert!(valid("behavior_runtime_step", &args), "{args}");
        }
        for frame in [
            json!({"$keys":{"type":"keys","held":["not-a-key"]}}),
            json!({"$keys":{"type":"keys","down":["w"]}}),
            json!({"$keys":{"type":"button","held":false,"pressed":false,"released":false}}),
            json!({"$other":{"type":"keys"}}),
        ] {
            args["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &args), "{args}");
        }
    }

    #[test]
    fn a_supplied_step_may_carry_gamepad_slots() {
        let mut args = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"4","expected_map_identity":"ab".repeat(32),
            "expected_input_epoch":"1"});
        for frame in [
            json!({"$pads":{"type":"pads","2":{"connected":true,"actions":{
                "jump":{"type":"button","held":true,"pressed":true,"released":false},
                "move":{"type":"axis2d","x":0.5,"y":0}}}}}),
            json!({"$pads":{"type":"pads","1":{"connected":true}},"$keys":{"type":"keys"},
                "move":{"type":"axis2d","x":1,"y":0}}),
        ] {
            args["input_frame"] = frame;
            assert!(valid("behavior_runtime_step", &args), "{args}");
            assert_eq!(super::step_hint(args.as_object().unwrap()), None);
        }
        for frame in [
            json!({"$pads":{"type":"pads","5":{"connected":true}}}),
            json!({"$pads":{"type":"pads","1":{"connected":true,"held":true}}}),
            json!({"$pads":{"type":"keys"}}),
            json!({"$pads":[]}),
        ] {
            args["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &args), "{args}");
            assert!(super::step_hint(args.as_object().unwrap())
                .is_some_and(|hint| hint.contains("$pads")));
        }
    }

    #[test]
    fn a_supplied_step_may_name_the_device_in_use() {
        let mut args = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"4","expected_map_identity":"ab".repeat(32),
            "expected_input_epoch":"1"});
        for device in ["gamepad", "keyboard", "touch"] {
            args["input_frame"] = json!({"$device":{"type":"device","device":device}});
            assert!(valid("behavior_runtime_step", &args), "{args}");
        }
        for frame in [
            json!({"$device":{"type":"device","device":"pen"}}),
            json!({"$device":"gamepad"}),
        ] {
            args["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &args), "{args}");
            assert!(super::step_hint(args.as_object().unwrap())
                .is_some_and(|hint| hint.contains("$device")));
        }
    }

    #[test]
    fn a_supplied_step_may_carry_touches() {
        let mut args = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"4","expected_map_identity":"ab".repeat(32),
            "expected_input_epoch":"1"});
        let touch = |id: u32| json!({"id":id,"phase":"began","x":4,"y":6,"nx":0.1,"ny":0.2});
        let entry = |touches: Value| json!({"$touches":{"type":"touches","touches":touches}});
        for frame in [entry(json!([touch(1), touch(2)])), entry(json!([]))] {
            args["input_frame"] = frame;
            assert!(valid("behavior_runtime_step", &args), "{args}");
            assert_eq!(super::step_hint(args.as_object().unwrap()), None);
        }
        for frame in [
            entry(json!([touch(1), touch(1)])),
            entry(json!([touch(11)])),
            entry(json!([{"id":1,"phase":"held","x":4,"y":6,"nx":0.1,"ny":0.2}])),
            json!({"$touches":[touch(1)]}),
        ] {
            args["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &args), "{args}");
            assert!(super::step_hint(args.as_object().unwrap())
                .is_some_and(|hint| hint.contains("$touches")));
        }
    }

    #[test]
    fn a_supplied_step_may_carry_typed_commands() {
        let mut args = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"4","expected_map_identity":"ab".repeat(32),
            "expected_input_epoch":"1"});
        for frame in [
            json!({"$commands":{"type":"commands","lines":["help","speed 6"]}}),
            json!({"$commands":{"type":"commands","lines":[]},"$keys":{"type":"keys"}}),
        ] {
            args["input_frame"] = frame;
            assert!(valid("behavior_runtime_step", &args), "{args}");
            assert_eq!(super::step_hint(args.as_object().unwrap()), None);
        }
        for frame in [
            json!({"$commands":{"type":"commands","lines":["two\nlines"]}}),
            json!({"$commands":{"type":"commands","lines":["x".repeat(257)]}}),
            json!({"$commands":{"type":"commands","lines":vec!["a"; 17]}}),
            json!({"$commands":{"type":"commands","lines":"help"}}),
            json!({"$commands":{"type":"keys"}}),
        ] {
            args["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &args), "{args}");
            assert!(super::step_hint(args.as_object().unwrap())
                .is_some_and(|hint| hint.contains("$commands")));
        }
    }

    #[test]
    fn supplied_step_pins_and_sparse_frames_forward_without_rewriting() {
        let neutral = json!({"expected_session_token":"session","expected_revision":"3","expected_run_id":"1:2:3"});
        let mut supplied = neutral.clone();
        supplied["input_frame"] = json!({"fire":{"type":"button","held":false,"pressed":true,"released":true},"move":{"type":"axis1d","value":-1}});
        supplied["expected_tick"] = "9007199254740993".into();
        supplied["expected_map_identity"] = "ab".repeat(32).into();
        supplied["expected_input_epoch"] = "18446744073709551615".into();
        let mut server = super::super::tests::ready();
        supplied["input_frame"]["move"]["value"] = json!(-1.375);
        for args in [&neutral, &supplied] {
            assert!(valid("behavior_runtime_step", args));
            let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"behavior_runtime_step","arguments":args}});
            let domain =
                json!({"ok":false,"error":{"code":"runtime_playing","message":"Pause first"}});
            let response = server
                .handle(&serde_json::to_vec(&request).unwrap(), |name, forwarded| {
                    assert_eq!(name, "behavior_runtime_step");
                    assert_eq!(forwarded, args);
                    domain.clone()
                })
                .unwrap();
            assert_eq!(response["result"]["structuredContent"], domain);
        }
        for field in INPUT_FIELDS {
            let mut partial = supplied.clone();
            partial.as_object_mut().unwrap().remove(*field);
            assert!(!valid("behavior_runtime_step", &partial));
        }
        for frame in [
            Value::Null,
            json!({"fire":{"type":"button","held":true,"pressed":false,"released":false,"extra":null}}),
            json!({"move":{"type":"axis1d","value":"1.0"}}),
            json!({"move":{"type":"unknown","value":0}}),
            Value::Object(
                (0..=rot_scene::input::MAX_ACTIONS)
                    .map(|index| (format!("a-{index}"), json!({"type":"axis1d","value":0})))
                    .collect(),
            ),
        ] {
            let mut invalid = supplied.clone();
            invalid["input_frame"] = frame;
            assert!(!valid("behavior_runtime_step", &invalid));
        }
        for (field, value) in [
            ("expected_tick", json!(9007199254740993u64)),
            ("expected_input_epoch", json!("01")),
            ("expected_map_identity", json!("AB".repeat(32))),
        ] {
            let mut invalid = supplied.clone();
            invalid[field] = value;
            assert!(!valid("behavior_runtime_step", &invalid));
        }
        let tools = list();
        let step = tools
            .iter()
            .find(|tool| tool["name"] == "behavior_runtime_step")
            .unwrap();
        assert_eq!(
            step["inputSchema"]["dependentRequired"]
                .as_object()
                .unwrap()
                .len(),
            4
        );
        assert_eq!(
            step["inputSchema"]["properties"]["input_frame"]["maxProperties"],
            rot_scene::input::MAX_ACTIONS
        );
        let advertised = super::super::listed(false);
        let brief = advertised["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "behavior_runtime_step")
            .unwrap()["description"]
            .as_str()
            .unwrap();
        assert!(brief.contains("topic:editor_context"), "{brief}");
        let mut state = json!({"expected_session_token":"session","expected_revision":"3",
            "expected_run_id":"1:2:3","expected_tick":"9007199254740993",
            "binding_id":"application","source_hash":null,"schema_hash":"ab".repeat(32)});
        assert!(valid("behavior_runtime_state", &state));
        state["binding_id"] = Value::Null;
        assert!(!valid("behavior_runtime_state", &state));
        state["binding_id"] = json!("application");
        state["expected_tick"] = json!(9007199254740993u64);
        assert!(!valid("behavior_runtime_state", &state));
        for legacy in [
            "behavior_runtime_command",
            "behavior_breakpoints",
            "behavior_breakpoint_set",
            "behavior_debug_inspect",
            "behavior_debug_next",
            "behavior_debug_continue",
        ] {
            assert!(!supported(legacy));
            assert!(!valid(legacy, &json!({})));
        }
    }
}
