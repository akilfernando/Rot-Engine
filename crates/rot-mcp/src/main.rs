//! Narrow MCP 2025-06-18 stdio profile. See the crate README for limits.
mod agent_brief;
mod animation_clip_tools;
mod animation_tools;
mod asset_reveal_tools;
mod audio_edit;
mod behavior_tools;
mod build_request_tools;
mod capture_tools;
mod component_tools;
mod descriptions;
mod discovered;
mod export_tools;
mod folder_tools;
mod game_variable_tools;
mod hierarchy_tools;
mod hud_tools;
mod lighting_tools;
mod localization_tools;
mod lua_completion_tools;
mod material_function_tools;
mod material_tools;
mod music_tools;
mod nav_tools;
mod panel;
mod persistence_tools;
mod physics_material_tools;
mod play_check_tools;
mod player_view_tools;
mod project_scene_tools;
mod project_start;
mod reflection_tools;
mod runtime_tools;
mod shader_value_tools;
mod sorting_layer_tools;
mod sprite_atlas_tools;
mod sprite_rig_tools;
mod terrain_settings_tools;
mod terrain_shape_tools;
mod timeline_file_tools;
mod timeline_tools;
mod tool_catalog;
mod view_tools;
mod visual_script_tools;
use rot_support::{connection, discovery, strict_json, trust};
use serde_json::{json, Map, Value};
use std::io::{self, BufRead, Write};

const PROTOCOL: &str = "2025-06-18";
const EDITOR_PROFILER_INSPECT: &str = "editor_profiler_inspect";
/// The shared server instructions every client reads once. Keep them short.
const SHARED_INSTRUCTIONS: &str = concat!(
    "Rot Engine edits the open scene. The creator sees scene changes and shares Undo. ",
    "Use scene_inspect to find object IDs. Pin edits with expected_session_token and expected_revision from the read. ",
    "After a stale edit, reread the affected state. viewport_screenshot shows the result. ",
    "Use rot_tools action list with arguments.query (for example prefab uses or game camera) to find commands. Describe any command with rot_tools. Call advertised matches directly and additional commands through rot_tools. List without arguments for all extras and reference topics. ",
    "Through rot_tools, use project_localization_inspect and project_localization_edit for translations, scene_animation_set for clips, and scene_timeline_shot_inspect for camera blends. ",
    "For Add, describe topic:components with arguments.type (e.g. collider) for fields and a direct Add template. For other edits, describe scene_components_edit with arguments.operation (e.g. paint_tiles). ",
    "Describe topic:editor_context for shared state, topic:lua_api by arguments.section or arguments.offset, or topic:visual_script for graphs. "
);
const DISCOVERY_INSTRUCTIONS: &str =
    "If several editors are open, call project_list and project_connect first.";
const BOUND_INSTRUCTIONS: &str = "This session is already attached to the open editor document.";
const MAX_FRAME: usize = 64 * 1024;
const MAX_OUTPUT: usize = 256 * 1024;

#[derive(Default, PartialEq, Debug)]
enum Lifecycle {
    #[default]
    New,
    Initializing,
    Ready,
}

#[derive(Default)]
struct Server {
    lifecycle: Lifecycle,
    bound_to_editor: bool,
    /// clientInfo.name from initialize; names the AI app to the editor.
    client_name: Option<String>,
    /// Last known scene session token and revision, for edits that leave
    /// them out.
    scene_guards: Option<[Value; 2]>,
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}})
}

fn tool_result(result: Value) -> Value {
    let mut result = result;
    let mut content = Vec::new();
    // The bounded native viewport endpoint is the only image producer. Keep the
    // bytes out of the text/structured duplicate while preserving useful pins.
    if result["ok"] == true
        && result["result"]["status"] == "ready"
        && (result["result"].get("image_base64").is_some()
            || result["result"].get("capture_id").is_some())
    {
        if !valid_capture_image(&result["result"]) {
            return tool_result(domain_error(
                "invalid_capture_image",
                "Malformed or oversized capture PNG",
            ));
        }
        let data = result["result"]
            .as_object_mut()
            .unwrap()
            .remove("image_base64")
            .unwrap();
        content.push(json!({"type":"image","data":data,"mimeType":"image/png"}));
    }
    content.push(json!({"type":"text","text":result.to_string()}));
    json!({"content":content,"structuredContent":result,"isError":result["ok"]!=true})
}

fn valid_capture_image(value: &Value) -> bool {
    use base64::Engine as _;
    let Some(data) = value["image_base64"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 53_336)
    else {
        return false;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return false;
    };
    if bytes.len() > 40_000 || value["mime_type"] != "image/png" {
        return false;
    }
    let Ok(mut reader) = png::Decoder::new(std::io::Cursor::new(bytes)).read_info() else {
        return false;
    };
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > 512
        || info.height > 512
        || value["width"].as_u64() != Some(u64::from(info.width))
        || value["height"].as_u64() != Some(u64::from(info.height))
    {
        return false;
    }
    let Some(size) = reader.output_buffer_size().filter(|n| *n <= 512 * 512 * 8) else {
        return false;
    };
    reader.next_frame(&mut vec![0; size]).is_ok()
}

fn domain_error(code: &str, message: &str) -> Value {
    json!({"ok":false,"error":{"code":code,"message":message}})
}

/// Refuses arguments, naming the first wrong, missing or unexpected argument
/// the schema or the tool's own rules show, and an enum's accepted values,
/// so a client can correct its call without guessing.
fn invalid_arguments(name: &str, schema: &Value, arguments: &Value) -> Value {
    let hint = key_hint(schema, arguments, "arguments", 0).or_else(|| rule_hint(name, arguments));
    let message = match hint {
        Some(hint) => format!("Arguments must match the tool schema: {hint}"),
        None => "Arguments must match the tool schema.".into(),
    };
    domain_error("invalid_arguments", &message)
}

/// The JSON type names a schema uses, for one value.
fn json_type_fits(kind: &str, value: &Value) -> bool {
    match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => true,
    }
}

fn type_fits(schema: &Value, value: &Value) -> bool {
    match &schema["type"] {
        Value::String(kind) => json_type_fits(kind, value),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .any(|kind| json_type_fits(kind, value)),
        _ => true,
    }
}

fn type_words(kinds: &[&str]) -> String {
    kinds
        .iter()
        .map(|kind| match *kind {
            "null" => "null".to_owned(),
            "integer" | "array" | "object" => format!("an {kind}"),
            kind => format!("a {kind}"),
        })
        .collect::<Vec<_>>()
        .join(" or ")
}

/// An enum's accepted values, or where to read them when the list is long.
fn accepted(values: &[Value]) -> String {
    let names: Vec<String> = values
        .iter()
        .map(|value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned)
        })
        .collect();
    let list = names.join(", ");
    if list.len() <= 480 {
        list
    } else {
        format!("{} values; rot_tools describe lists them", names.len())
    }
}

fn number_words(schema: &Value) -> Option<String> {
    let bound = |key: &str| schema[key].as_f64();
    let mut parts = Vec::new();
    match (bound("minimum"), bound("maximum")) {
        (Some(low), Some(high)) => parts.push(format!("from {low} to {high}")),
        (Some(low), None) => parts.push(format!("at least {low}")),
        (None, Some(high)) => parts.push(format!("at most {high}")),
        (None, None) => {}
    }
    if let Some(low) = bound("exclusiveMinimum") {
        parts.push(format!("above {low}"));
    }
    if let Some(high) = bound("exclusiveMaximum") {
        parts.push(format!("below {high}"));
    }
    (!parts.is_empty()).then(|| parts.join(" and "))
}

fn count_words(low: Option<u64>, high: Option<u64>, unit: &str) -> String {
    match (low, high) {
        (Some(low), Some(high)) if low == high => format!("{low} {unit}"),
        (Some(low), Some(high)) => format!("{low} to {high} {unit}"),
        (Some(low), None) => format!("at least {low} {unit}"),
        (None, Some(high)) => format!("at most {high} {unit}"),
        (None, None) => String::new(),
    }
}

/// The property every variant fixes with a const or enum, such as
/// `operation` or `type`, that tells the variants apart.
fn discriminator(variants: &[Value]) -> Option<&str> {
    let first = variants.first()?["properties"].as_object()?;
    first.keys().map(String::as_str).find(|key| {
        variants.iter().all(|variant| {
            let field = &variant["properties"][*key];
            field.get("const").is_some() || field["enum"].is_array()
        })
    })
}

fn variant_takes(variant: &Value, key: &str, tag: &Value) -> bool {
    let field = &variant["properties"][key];
    field.get("const") == Some(tag)
        || field["enum"]
            .as_array()
            .is_some_and(|names| names.contains(tag))
}

/// The first argument the schema refuses, by path. Only names come from the
/// client, each shortened, so the reply stays small.
fn key_hint(schema: &Value, value: &Value, path: &str, depth: usize) -> Option<String> {
    if depth > 8 {
        return None;
    }
    if !type_fits(schema, value) {
        let kinds: Vec<&str> = match &schema["type"] {
            Value::String(kind) => vec![kind.as_str()],
            Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        return Some(format!("{path} must be {}.", type_words(&kinds)));
    }
    if let Some(variants) = schema["oneOf"].as_array().or(schema["anyOf"].as_array()) {
        if let (Some(object), Some(key)) = (value.as_object(), discriminator(variants)) {
            let Some(tag) = object.get(key) else {
                return Some(format!("{path} is missing `{key}`."));
            };
            return match variants
                .iter()
                .find(|variant| variant_takes(variant, key, tag))
            {
                Some(variant) => key_hint(variant, value, path, depth + 1),
                None => {
                    let mut names = Vec::new();
                    for variant in variants {
                        let field = &variant["properties"][key];
                        match field["enum"].as_array() {
                            Some(values) => names.extend(values.iter().cloned()),
                            None => names.push(field["const"].clone()),
                        }
                    }
                    Some(format!("{path}.{key} must be one of {}.", accepted(&names)))
                }
            };
        }
        let fitting: Vec<&Value> = variants
            .iter()
            .filter(|variant| type_fits(variant, value))
            .collect();
        match fitting.as_slice() {
            [only] => return key_hint(only, value, path, depth + 1),
            [] => {
                let kinds: Vec<&str> = variants
                    .iter()
                    .flat_map(|variant| match &variant["type"] {
                        Value::String(kind) => vec![kind.as_str()],
                        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                if !kinds.is_empty() {
                    return Some(format!("{path} must be {}.", type_words(&kinds)));
                }
            }
            _ => {}
        }
    }
    if let Some(values) = schema["enum"].as_array() {
        if !values.contains(value) {
            return Some(format!("{path} must be one of {}.", accepted(values)));
        }
    }
    if let Some(constant) = schema.get("const") {
        if constant != value {
            return Some(format!("{path} must be {constant}."));
        }
    }
    match value {
        Value::Number(number) => {
            let n = number.as_f64()?;
            let fits = schema["minimum"].as_f64().is_none_or(|low| n >= low)
                && schema["maximum"].as_f64().is_none_or(|high| n <= high)
                && schema["exclusiveMinimum"]
                    .as_f64()
                    .is_none_or(|low| n > low)
                && schema["exclusiveMaximum"]
                    .as_f64()
                    .is_none_or(|high| n < high);
            if !fits {
                return Some(format!("{path} must be {}.", number_words(schema)?));
            }
            None
        }
        Value::String(text) => {
            let length = text.chars().count() as u64;
            let low = schema["minLength"].as_u64();
            let high = schema["maxLength"].as_u64();
            if low.is_some_and(|low| length < low) || high.is_some_and(|high| length > high) {
                return Some(format!(
                    "{path} must be {}.",
                    count_words(low, high, "characters")
                ));
            }
            None
        }
        Value::Array(items) => {
            let low = schema["minItems"].as_u64();
            let high = schema["maxItems"].as_u64();
            let count = items.len() as u64;
            if low.is_some_and(|low| count < low) || high.is_some_and(|high| count > high) {
                return Some(format!(
                    "{path} must have {}.",
                    count_words(low, high, "items")
                ));
            }
            items.iter().take(64).enumerate().find_map(|(index, item)| {
                key_hint(
                    &schema["items"],
                    item,
                    &format!("{path}[{index}]"),
                    depth + 1,
                )
            })
        }
        Value::Object(object) => {
            let properties = schema["properties"].as_object();
            if schema["additionalProperties"] == false {
                if let Some(key) = object
                    .keys()
                    .find(|key| properties.is_none_or(|known| !known.contains_key(*key)))
                {
                    let key: String = key.chars().take(48).collect();
                    let takes: Vec<_> = properties
                        .into_iter()
                        .flat_map(|known| known.keys().map(String::as_str))
                        .collect();
                    return Some(format!(
                        "{path} has an unexpected key `{key}`; it takes {}.",
                        takes.join(", ")
                    ));
                }
            }
            let missing: Vec<String> = schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|key| !object.contains_key(*key))
                .map(|key| format!("`{key}`"))
                .collect();
            if !missing.is_empty() {
                return Some(format!("{path} is missing {}.", missing.join(", ")));
            }
            properties?.iter().find_map(|(key, schema)| {
                let child = object.get(key)?;
                key_hint(schema, child, &format!("{path}.{key}"), depth + 1)
            })
        }
        _ => None,
    }
}

/// What a refused call is missing or has extra under a tool rule that the
/// schema cannot show, such as which arguments each scene_prefab action takes.
fn rule_hint(name: &str, arguments: &Value) -> Option<String> {
    let object = arguments.as_object()?;
    match name {
        "scene_prefab" => prefab_hint(object),
        "scene_components_edit" => component_tools::hint(arguments),
        "behavior_runtime_step" => runtime_tools::step_hint(object),
        _ => None,
    }
}

/// The arguments only scene_prefab change, and apply with a prefab_id, take.
const PREFAB_LEVEL_ARGUMENTS: [&str; 6] = [
    "object_ids",
    "preview",
    "prefab_id",
    "field",
    "script_property",
    "removed_id",
];

/// The arguments scene_prefab apply takes with a prefab_id, by property.
fn prefab_level_fields(property: Option<&str>) -> Option<&'static [&'static str]> {
    Some(match property? {
        "position" | "rotation" | "scale" | "tags" | "layer" | "added_object" => {
            &["object_id", "property", "prefab_id"]
        }
        "removed_object" => &["object_id", "property", "removed_id", "prefab_id"],
        "tint" | "static" | "material" | "added" | "removed" => {
            &["object_id", "property", "component_id", "prefab_id"]
        }
        "field" => &[
            "object_id",
            "property",
            "component_id",
            "field",
            "prefab_id",
        ],
        "script" => &[
            "object_id",
            "property",
            "component_id",
            "script_property",
            "prefab_id",
        ],
        _ => return None,
    })
}

fn prefab_hint(args: &serde_json::Map<String, Value>) -> Option<String> {
    let action = args.get("action")?.as_str()?;
    let (required, optional): (&[&str], &[&str]) = match action {
        "open" => {
            return match (
                args.contains_key("asset_id"),
                args.contains_key("object_id"),
            ) {
                (false, false) => {
                    Some("arguments is missing `asset_id` or `object_id`; open takes one.".into())
                }
                (true, true) => {
                    Some("arguments has `asset_id` and `object_id`; open takes one.".into())
                }
                _ => None,
            };
        }
        "save_stage" => (&[], &[]),
        "variant" => (&["asset_id"], &["name"]),
        "close" => (&[], &["disposition"]),
        "save" => (&["object_id"], &["source"]),
        "place" => (&["asset_id", "object_id"], &["parent_id", "transform"]),
        "unpack" => (&["asset_id", "object_id", "expected_source_hash"], &[]),
        "change" => (&["asset_id", "object_ids"], &["preview"]),
        "apply" if args.contains_key("prefab_id") => {
            let required = prefab_level_fields(args.get("property").and_then(Value::as_str));
            (
                required.unwrap_or(&["object_id", "property", "prefab_id"]),
                &[],
            )
        }
        "apply" | "revert" => match args.get("property").and_then(Value::as_str) {
            Some("material") => (
                &[
                    "object_id",
                    "property",
                    "component_id",
                    "expected_source_hash",
                ],
                &[],
            ),
            Some("tint" | "static") => (&["object_id", "property", "component_id"], &[]),
            Some("removed_object") if action == "revert" => {
                (&["object_id", "property", "removed_id"], &[])
            }
            _ => (&["object_id", "property"], &[]),
        },
        _ => return None,
    };
    let takes = || {
        let all = [required, optional].concat();
        if all.is_empty() {
            format!("{action} takes only the scene guards")
        } else {
            format!("{action} takes {}", all.join(", "))
        }
    };
    if let Some(missing) = required.iter().find(|key| !args.contains_key(**key)) {
        return Some(format!("arguments is missing `{missing}`; {}.", takes()));
    }
    let common = [
        "expected_session_token",
        "expected_revision",
        "action",
        "connection",
    ];
    let extra = args.keys().find(|key| {
        let key = key.as_str();
        !common.contains(&key) && !required.contains(&key) && !optional.contains(&key)
    })?;
    let extra: String = extra.chars().take(48).collect();
    Some(format!(
        "arguments has an unexpected key `{extra}`; {}.",
        takes()
    ))
}

/// Retains at most limit bytes even if a peer sends an arbitrarily long line.
/// A truncated or oversized frame is fatal: it must never become another request.
fn read_frame(reader: &mut impl BufRead, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "truncated frame",
                ))
            };
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(available.len(), |index| index + 1);
        if frame.len() + count > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds byte limit",
            ));
        }
        frame.extend_from_slice(&available[..count]);
        reader.consume(count);
        if newline.is_some() {
            frame.pop();
            return Ok(Some(frame));
        }
    }
}

fn canonical_u64(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    !text.is_empty()
        && (text == "0" || !text.starts_with('0'))
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.parse::<u64>().is_ok()
}

fn exact_keys(object: &Map<String, Value>, required: &[&str], optional: &[&str]) -> bool {
    required.iter().all(|key| object.contains_key(*key))
        && object
            .keys()
            .all(|key| required.contains(&key.as_str()) || optional.contains(&key.as_str()))
}

fn valid_arguments(name: &str, arguments: &Value) -> bool {
    if name == project_start::NAME {
        return project_start::valid(arguments);
    }
    if name == rot_support::agent_brief::PROGRESS {
        return rot_support::agent_brief::Progress::parse(arguments).is_some();
    }
    if name == rot_support::agent_brief::REQUEST {
        return rot_support::agent_brief::Proposal::parse(arguments).is_some();
    }
    if asset_reveal_tools::supported(name) {
        return asset_reveal_tools::valid(name, arguments);
    }
    if let Some(binding) = arguments.get("connection") {
        if !binding
            .as_object()
            .is_some_and(|m| exact_keys(m, &["project_id", "epoch"], &[]))
            || !binding["project_id"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
            || !binding["epoch"]
                .as_str()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return false;
        }
        let mut args = arguments.clone();
        args.as_object_mut().unwrap().remove("connection");
        return if name == "project_disconnect" {
            args.as_object().unwrap().is_empty()
        } else if matches!(name, "project_connect" | "project_list") {
            false
        } else {
            valid_arguments(name, &args)
        };
    }
    if build_request_tools::supported(name) {
        return build_request_tools::valid(name, arguments);
    }
    if matches!(name, "project_list" | "project_disconnect") {
        return arguments.as_object().is_some_and(|o| o.is_empty());
    }
    if name == EDITOR_PROFILER_INSPECT {
        return arguments
            .as_object()
            .is_some_and(|o| exact_keys(o, &[], &["memory_rows"]))
            && arguments
                .get("memory_rows")
                .is_none_or(|rows| rows.as_u64().is_some_and(|rows| (1..=100).contains(&rows)));
    }
    if name == "project_connect" {
        return arguments
            .as_object()
            .is_some_and(|o| exact_keys(o, &["project"], &[]))
            && arguments["project"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 1024);
    }
    if name == project_scene_tools::LIST {
        return project_scene_tools::valid(arguments);
    }
    if project_scene_tools::is_review_request(name) {
        return project_scene_tools::valid_review_request(name, arguments);
    }
    if visual_script_tools::supported(name) {
        return visual_script_tools::valid(name, arguments);
    }
    if name == "project_player_edit" {
        let Some(map) = arguments.as_object() else {
            return false;
        };
        let Some(profile) = arguments["profile"].as_object() else {
            return false;
        };
        let bounded_string = |field: &str, max| {
            profile.get(field).is_none_or(|value| {
                value
                    .as_str()
                    .is_some_and(|text| !text.is_empty() && text.len() <= max)
            })
        };
        return exact_keys(
            map,
            &[
                "expected_session_token",
                "expected_revision",
                "expected_player_fingerprint",
                "profile",
            ],
            &[],
        ) && arguments["expected_session_token"]
            .as_str()
            .is_some_and(|value| !value.is_empty() && value.len() <= 256)
            && canonical_u64(&arguments["expected_revision"])
            && arguments["expected_player_fingerprint"]
                .as_str()
                .is_some_and(|value| {
                    value.len() == 64
                        && value
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                })
            && exact_keys(
                profile,
                &[],
                &[
                    "title",
                    "product_version",
                    "icon",
                    "mode",
                    "initial_size",
                    "quality",
                    "render_scale",
                    "quality_levels",
                    "localization",
                    "pixel_size",
                    "saves",
                ],
            )
            && profile.get("saves").is_none_or(|value| {
                serde_json::from_value::<rot_support::save_data::SaveSettings>(value.clone())
                    .is_ok_and(|saves| saves.validate().is_ok())
            })
            && profile.get("localization").is_none_or(|value| {
                serde_json::from_value::<rot_scene::localization::LocalizationSettings>(
                    value.clone(),
                )
                .is_ok_and(|settings| settings.validate().is_ok())
            })
            && bounded_string("title", 128)
            && bounded_string("product_version", 64)
            && bounded_string("icon", 256)
            && profile.get("mode").is_none_or(|value| {
                matches!(value.as_str(), Some("windowed" | "borderless_fullscreen"))
            })
            && profile.get("quality").is_none_or(|value| {
                matches!(value.as_str(), Some("default" | "low" | "medium" | "high"))
            })
            && profile.get("render_scale").is_none_or(|value| {
                value
                    .as_f64()
                    .is_some_and(|scale| rot_scene::quality::RenderScale::new(scale).is_ok())
            })
            && profile.get("quality_levels").is_none_or(|value| {
                serde_json::from_value::<rot_scene::quality::QualityLevels>(value.clone()).is_ok()
            })
            && profile.get("initial_size").is_none_or(|size| {
                size.as_object()
                    .is_some_and(|shape| exact_keys(shape, &["width", "height"], &[]))
                    && size["width"]
                        .as_u64()
                        .is_some_and(|width| (800..=3840).contains(&width))
                    && size["height"]
                        .as_u64()
                        .is_some_and(|height| (540..=2160).contains(&height))
            })
            && profile.get("pixel_size").is_none_or(|size| {
                size.as_object()
                    .is_some_and(|shape| exact_keys(shape, &["width", "height"], &[]))
                    && size["width"]
                        .as_u64()
                        .is_some_and(|width| (16..=3840).contains(&width))
                    && size["height"]
                        .as_u64()
                        .is_some_and(|height| (16..=2160).contains(&height))
            });
    }
    if name == "project_audio_edit" {
        let Some(map) = arguments.as_object() else {
            return false;
        };
        let edit = &arguments["edit"];
        let Some(fields) = edit.as_object() else {
            return false;
        };
        let action = edit["action"].as_str();
        let guards = exact_keys(
            map,
            &[
                "expected_session_token",
                "expected_revision",
                "expected_audio_fingerprint",
                "edit",
            ],
            &[],
        ) && arguments["expected_session_token"]
            .as_str()
            .is_some_and(|value| !value.is_empty() && value.len() <= 256)
            && canonical_u64(&arguments["expected_revision"])
            && arguments["expected_audio_fingerprint"]
                .as_str()
                .is_some_and(|value| {
                    value.len() == 64
                        && value
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
                });
        if audio_edit::is_snapshot(action) {
            return guards && audio_edit::valid_snapshot(action, fields);
        }
        let field = match action {
            Some("add" | "rename") => &["action", "bus_id", "name"][..],
            Some("remove") => &["action", "bus_id"],
            Some("set_volume") => &["action", "bus_id", "volume"],
            Some("set_low_pass" | "set_high_pass") => &["action", "bus_id", "cutoff_hz"],
            Some(_) if audio_edit::is_effect(action) => &["action", "bus_id"],
            _ => return false,
        };
        let effect = audio_edit::is_effect(action);
        return guards
            && (effect || exact_keys(fields, field, &[]))
            && (!effect || audio_edit::valid(action, fields))
            && edit["bus_id"]
                .as_str()
                .is_some_and(|id| rot_scene::validate_id(id).is_ok())
            && (!matches!(action, Some("add" | "rename"))
                || edit["name"]
                    .as_str()
                    .is_some_and(|name| !name.trim().is_empty()))
            && (action != Some("set_volume")
                || edit["volume"]
                    .as_f64()
                    .is_some_and(|volume| (0.0..=1.0).contains(&volume)))
            && (!matches!(action, Some("set_low_pass" | "set_high_pass"))
                || edit["cutoff_hz"].is_null()
                || edit["cutoff_hz"]
                    .as_f64()
                    .is_some_and(|hz| (20.0..=20_000.0).contains(&hz)));
    }
    if component_tools::supported(name) {
        return component_tools::valid(name, arguments);
    }
    if player_view_tools::supported(name) {
        return player_view_tools::valid(name, arguments);
    }
    if shader_value_tools::supported(name) {
        return shader_value_tools::valid(arguments);
    }
    if game_variable_tools::supported(name) {
        return game_variable_tools::valid(arguments);
    }
    if sorting_layer_tools::supported(name) {
        return sorting_layer_tools::valid(arguments);
    }
    if name == audio_edit::INSPECT {
        return audio_edit::valid_inspect(arguments);
    }
    if localization_tools::supported(name) {
        return localization_tools::valid(name, arguments);
    }
    if animation_clip_tools::supported(name) {
        return animation_clip_tools::valid(name, arguments);
    }
    if timeline_file_tools::supported(name) {
        return timeline_file_tools::valid(name, arguments);
    }
    if material_function_tools::supported(name) {
        return material_function_tools::valid(name, arguments);
    }
    if physics_material_tools::supported(name) {
        return physics_material_tools::valid(name, arguments);
    }
    if sprite_atlas_tools::supported(name) {
        return sprite_atlas_tools::valid(name, arguments);
    }
    if sprite_rig_tools::supported(name) {
        return sprite_rig_tools::valid(name, arguments);
    }
    if music_tools::supported(name) {
        return music_tools::valid(name, arguments);
    }
    if name == reflection_tools::BAKE {
        return reflection_tools::valid(arguments);
    }
    if name == reflection_tools::LIGHT_BAKE {
        return reflection_tools::light_valid(arguments);
    }
    if name == reflection_tools::LIGHTING_BAKE {
        return reflection_tools::lighting_valid(arguments);
    }
    if animation_tools::supported(name) {
        return animation_tools::valid(name, arguments);
    }
    if name == timeline_tools::SHOT_INSPECT {
        return timeline_tools::valid(arguments);
    }
    if name == nav_tools::PATH {
        return nav_tools::valid(arguments);
    }
    if name == lua_completion_tools::WRITE {
        return lua_completion_tools::valid(arguments);
    }
    if hud_tools::supported(name) {
        return hud_tools::valid(name, arguments);
    }
    if lighting_tools::supported(name) {
        return lighting_tools::valid(name, arguments);
    }
    if material_tools::supported(name) {
        return material_tools::valid(name, arguments);
    }
    if hierarchy_tools::supported(name) {
        return hierarchy_tools::valid(name, arguments);
    }
    if view_tools::supported(name) {
        return view_tools::valid(name, arguments);
    }
    if capture_tools::supported(name) {
        return capture_tools::valid(name, arguments);
    }
    if play_check_tools::supported(name) {
        return play_check_tools::valid(name, arguments);
    }
    if export_tools::supported(name) {
        return export_tools::valid(name, arguments);
    }
    if persistence_tools::supported(name) {
        return persistence_tools::valid(name, arguments);
    }
    if runtime_tools::supported(name) {
        return runtime_tools::valid(name, arguments);
    }
    if behavior_tools::supported(name) {
        return behavior_tools::valid(name, arguments);
    }
    let Some(args) = arguments.as_object() else {
        return false;
    };
    if matches!(name, "scene_transform_many" | "scene_delete_many") {
        let field = if name == "scene_transform_many" {
            "transforms"
        } else {
            "object_ids"
        };
        if !exact_keys(
            args,
            &["expected_session_token", "expected_revision", field],
            &[],
        ) || !args["expected_session_token"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            || !canonical_u64(&args["expected_revision"])
        {
            return false;
        }
        let Some(items) = args[field].as_array() else {
            return false;
        };
        if items.is_empty() || items.len() > 256 {
            return false;
        }
        let id = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 128);
        return items.iter().all(|item| match name {
            "scene_delete_many" => id(item),
            _ => item.as_object().is_some_and(|o| {
                exact_keys(o, &["object_id", "transform"], &[])
                    && id(&item["object_id"])
                    && item["transform"].as_object().is_some_and(|t| {
                        exact_keys(t, &["translation", "rotation", "scale"], &[])
                            && t.values().all(|v| {
                                v.as_array()
                                    .is_some_and(|a| a.len() == 3 && a.iter().all(Value::is_number))
                            })
                    })
            }),
        });
    }
    if name == "scene_duplicate" {
        return exact_keys(
            args,
            &["expected_session_token", "expected_revision", "object_ids"],
            &[],
        ) && canonical_u64(&args["expected_revision"])
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|token| !token.is_empty() && token.len() <= 256)
            && args["object_ids"].as_array().is_some_and(|ids| {
                let mut seen = std::collections::HashSet::new();
                (1..=256).contains(&ids.len())
                    && ids.iter().all(|value| {
                        value
                            .as_str()
                            .is_some_and(|id| rot_scene::validate_id(id).is_ok() && seen.insert(id))
                    })
            });
    }
    if matches!(name, "scene_create" | "scene_rename" | "scene_delete") {
        let mut keys = vec!["expected_session_token", "expected_revision", "object_id"];
        if name != "scene_delete" {
            keys.push("name");
        }
        return exact_keys(
            args,
            &keys,
            if name == "scene_create" {
                &["primitive", "parent_id", "transform"]
            } else {
                &[]
            },
        ) && (name != "scene_create" || hierarchy_tools::valid_creation_options(args))
            && args.get("primitive").is_none_or(|value| {
                value.is_null()
                    || value
                        .as_str()
                        .and_then(rot_scene::Primitive::parse)
                        .is_some()
            })
            && canonical_u64(&args["expected_revision"])
            && keys.iter().filter(|k| **k != "expected_revision").all(|k| {
                args[*k].as_str().is_some_and(|s| {
                    !s.is_empty()
                        && s.len()
                            <= if *k == "expected_session_token" {
                                256
                            } else {
                                128
                            }
                })
            });
    }
    if name == "scene_primitive" {
        return exact_keys(
            args,
            &[
                "expected_session_token",
                "expected_revision",
                "object_id",
                "primitive",
            ],
            &[],
        ) && args["expected_session_token"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            && canonical_u64(&args["expected_revision"])
            && args["object_id"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
            && (args["primitive"].is_null()
                || args["primitive"]
                    .as_str()
                    .and_then(rot_scene::Primitive::parse)
                    .is_some());
    }
    if name == "asset_inspect" {
        if args.contains_key("usage_asset_id") {
            let guards = [
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
            ];
            let count = guards.iter().filter(|key| args.contains_key(**key)).count();
            return exact_keys(
                args,
                &["usage_asset_id"],
                &[
                    "offset",
                    "expected_session_token",
                    "expected_revision",
                    "expected_asset_revision",
                ],
            ) && args["usage_asset_id"]
                .as_str()
                .is_some_and(|id| rot_scene::validate_id(id).is_ok())
                && args.get("offset").is_none_or(canonical_u64)
                && ((count == 0 && args.get("offset").is_none_or(|offset| offset == "0"))
                    || (count == 3
                        && args["expected_session_token"]
                            .as_str()
                            .is_some_and(|token| !token.is_empty() && token.len() <= 256)
                        && canonical_u64(&args["expected_revision"])
                        && canonical_u64(&args["expected_asset_revision"])));
        }
        return exact_keys(
            args,
            &[],
            &[
                "offset",
                "model_offset",
                "prefab_offset",
                "material_offset",
                "issue_offset",
            ],
        ) && args.get("offset").is_none_or(canonical_u64)
            && args.get("model_offset").is_none_or(canonical_u64)
            && args.get("prefab_offset").is_none_or(canonical_u64)
            && args.get("material_offset").is_none_or(canonical_u64)
            && args.get("issue_offset").is_none_or(canonical_u64);
    }
    if name == "asset_entry_inspect" {
        return exact_keys(args, &["asset_id"], &["kind"])
            && args.get("kind").is_none_or(|kind| {
                matches!(kind.as_str(), Some("material" | "model" | "model_clip"))
            })
            && args["asset_id"]
                .as_str()
                .is_some_and(|id| rot_scene::validate_id(id).is_ok());
    }
    if name == "terrain_create" {
        let extent = |value: &Value| {
            value
                .as_f64()
                .is_some_and(|n| (0.01..=10_000.0).contains(&n))
        };
        let samples = |key: &str| {
            args.get(key)
                .is_none_or(|value| value.as_u64().is_some_and(|n| (2..=513).contains(&n)))
        };
        return exact_keys(
            args,
            &[
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
            ],
            &["image", "size", "height", "columns", "rows"],
        ) && args["expected_session_token"]
            .as_str()
            .is_some_and(|value| !value.is_empty() && value.len() <= 256)
            && canonical_u64(&args["expected_revision"])
            && canonical_u64(&args["expected_asset_revision"])
            && args.get("image").is_none_or(|image| {
                image
                    .as_str()
                    .is_some_and(|image| !image.is_empty() && image.len() <= 256)
            })
            && args.get("size").is_none_or(|size| {
                size.as_array()
                    .is_some_and(|sides| sides.len() == 2 && sides.iter().all(extent))
            })
            && args.get("height").is_none_or(extent)
            && samples("columns")
            && samples("rows");
    }
    let asset_id = |args: &Map<String, Value>| {
        args.get("asset_id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty() && id.len() <= 128)
    };
    if name == "asset_texture_settings" {
        let label_list = |key: &str| {
            args.get(key).is_none_or(|labels| {
                labels.as_array().is_some_and(|labels| {
                    labels.len() <= 8
                        && labels.iter().all(|label| {
                            label
                                .as_str()
                                .is_some_and(|label| !label.trim().is_empty() && label.len() <= 64)
                        })
                })
            })
        };
        let choice = |key: &str, values: &[&str]| {
            args.get(key)
                .is_none_or(|value| value.as_str().is_some_and(|value| values.contains(&value)))
        };
        let several = args.get("asset_ids").is_some_and(|ids| {
            ids.as_array().is_some_and(|ids| {
                (1..=200).contains(&ids.len())
                    && ids.iter().all(|id| {
                        id.as_str()
                            .is_some_and(|id| !id.is_empty() && id.len() <= 128)
                    })
            })
        });
        return (if args.contains_key("asset_ids") {
            several && !args.contains_key("asset_id")
        } else {
            asset_id(args)
        }) && ["labels", "add_labels", "remove_labels"]
            .iter()
            .all(|key| label_list(key))
            && !(args.contains_key("labels")
                && (args.contains_key("add_labels") || args.contains_key("remove_labels")))
            && choice(
                "sound_load_type",
                &["automatic", "decompress_on_load", "streaming"],
            )
            && args.get("address").is_none_or(|address| {
                !args.contains_key("asset_ids")
                    && address.as_str().is_some_and(|text| text.len() <= 128)
            })
            && choice("sound_compression", &["preserve_source", "flac"])
            && choice("sound_quality", &["economy", "balanced", "high"])
            && args.get("sound_tempo").is_none_or(|tempo| {
                tempo.is_null() || tempo.as_f64().is_some_and(|v| (20.0..=400.0).contains(&v))
            })
            && args
                .get("sound_beats_in_bar")
                .is_none_or(|beats| beats.as_u64().is_some_and(|v| (1..=16).contains(&v)))
            && args
                .get("sound_first_beat")
                .is_none_or(|first| first.as_f64().is_some_and(|v| (0.0..=60.0).contains(&v)))
            && exact_keys(
                args,
                &[
                    "expected_session_token",
                    "expected_revision",
                    "expected_asset_revision",
                ],
                &[
                    "asset_id",
                    "asset_ids",
                    "max_size",
                    "compression",
                    "filter",
                    "edges",
                    "sound_load_type",
                    "sound_compression",
                    "sound_quality",
                    "sound_tempo",
                    "sound_beats_in_bar",
                    "sound_first_beat",
                    "labels",
                    "add_labels",
                    "remove_labels",
                    "address",
                ],
            )
            && args.get("max_size").is_none_or(|size| {
                size.as_u64()
                    .is_some_and(|size| size.is_power_of_two() && (32..=8192).contains(&size))
            })
            && args.get("compression").is_none_or(|compression| {
                matches!(compression.as_str(), Some("automatic" | "none"))
            })
            && args
                .get("filter")
                .is_none_or(|filter| matches!(filter.as_str(), Some("smooth" | "pixel")))
            && args
                .get("edges")
                .is_none_or(|edges| matches!(edges.as_str(), Some("repeat" | "clamp")));
    }
    if name == "asset_import_scale" {
        return asset_id(args)
            && exact_keys(
                args,
                &["expected_session_token", "expected_revision", "asset_id"],
                &["import_scale", "lods", "retarget_from", "humanoid"],
            )
            && (args.contains_key("import_scale")
                || args.contains_key("lods")
                || args.contains_key("retarget_from")
                || args.contains_key("humanoid"))
            && args.get("humanoid").is_none_or(|humanoid| {
                humanoid.is_null()
                    || humanoid.as_object().is_some_and(|bones| {
                        bones.len() <= 64
                            && bones.iter().all(|(bone, node)| {
                                !bone.is_empty()
                                    && bone.len() <= 64
                                    && (node.is_null()
                                        || node.as_str().is_some_and(|node| node.len() <= 1024))
                            })
                    })
            })
            && args.get("retarget_from").is_none_or(|from| {
                from.as_array().is_some_and(|from| {
                    from.len() <= 8
                        && from.iter().all(|id| {
                            id.as_str()
                                .is_some_and(|id| !id.is_empty() && id.len() <= 128)
                        })
                })
            })
            && args.get("import_scale").is_none_or(|scale| {
                scale
                    .as_f64()
                    .is_some_and(|scale| (0.0001..=10_000.0).contains(&scale))
            })
            && args.get("lods").is_none_or(|lods| {
                lods.as_array().is_some_and(|lods| {
                    lods.len() <= 3
                        && lods.iter().all(|ratio| {
                            ratio
                                .as_f64()
                                .is_some_and(|ratio| ratio > 0.0 && ratio < 1.0)
                        })
                })
            });
    }
    if name == "asset_find_uses" {
        return exact_keys(args, &["asset_id"], &[]) && asset_id(args);
    }
    if name == "terrain_settings" {
        return terrain_settings_tools::valid(args);
    }
    if name == "terrain_sculpt" {
        let number = |key: &str, low: f64, high: f64| {
            args.get(key)
                .and_then(Value::as_f64)
                .is_some_and(|n| n >= low && n <= high)
        };
        let point = |point: &Value| {
            point.as_array().is_some_and(|point| {
                point.len() == 2
                    && point
                        .iter()
                        .all(|value| value.as_f64().is_some_and(|n| n.abs() <= 10_000.0))
            })
        };
        let whole = terrain_shape_tools::whole_terrain(args);
        let mode = args.get("mode").and_then(Value::as_str);
        let blend = matches!(mode, Some("smooth" | "flatten" | "paint" | "erode"));
        return exact_keys(
            args,
            &[
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "asset_id",
                "mode",
            ],
            &[
                ["center", "stamps", "radius", "strength", "height", "layer"].as_slice(),
                &terrain_shape_tools::KEYS,
            ]
            .concat(),
        ) && terrain_shape_tools::valid(args)
            && args["expected_session_token"]
                .as_str()
                .is_some_and(|value| !value.is_empty() && value.len() <= 256)
            && canonical_u64(&args["expected_revision"])
            && canonical_u64(&args["expected_asset_revision"])
            && args["asset_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && id.len() <= 128)
            && matches!(
                mode,
                Some(
                    "raise"
                        | "lower"
                        | "smooth"
                        | "flatten"
                        | "paint"
                        | "hole"
                        | "fill_hole"
                        | "noise"
                        | "stamp"
                        | "erode"
                )
            )
            && args.get("layer").is_none_or(|layer| {
                mode == Some("paint") && layer.as_u64().is_some_and(|layer| layer <= 3)
            })
            && match (args.get("center"), args.get("stamps")) {
                (Some(center), None) => point(center),
                (None, Some(stamps)) => stamps.as_array().is_some_and(|stamps| {
                    (1..=256).contains(&stamps.len()) && stamps.iter().all(point)
                }),
                _ => whole,
            }
            && (whole || number("radius", 0.01, 10_000.0))
            && match args.get("strength") {
                Some(strength) => strength
                    .as_f64()
                    .is_some_and(|n| n > 0.0 && n <= if blend { 1.0 } else { 10_000.0 }),
                None => whole && mode == Some("paint"),
            }
            && match args.get("height") {
                Some(_) => number("height", 0.0, 10_000.0),
                None => mode != Some("flatten"),
            };
    }
    if name == "scene_prefab" {
        let Some(action) = args.get("action").and_then(Value::as_str) else {
            return false;
        };
        let common = ["expected_session_token", "expected_revision", "action"];
        let keys = |extra: &[&str], optional: &[&str]| {
            let required = [common.as_slice(), extra].concat();
            exact_keys(args, &required, optional)
                && args["expected_session_token"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty() && value.len() <= 256)
                && canonical_u64(&args["expected_revision"])
        };
        let bounded = |field: &str, limit| {
            args[field]
                .as_str()
                .is_some_and(|value| !value.is_empty() && value.len() <= limit)
        };
        let has_source_hash = || {
            args["expected_source_hash"].as_str().is_some_and(|hash| {
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        };
        return match action {
            "open" => {
                (keys(&["asset_id"], &[]) && bounded("asset_id", 128))
                    || (keys(&["object_id"], &[]) && bounded("object_id", 128))
            }
            "save_stage" => keys(&[], &[]),
            "variant" => {
                keys(&["asset_id"], &["name"])
                    && bounded("asset_id", 128)
                    && (!args.contains_key("name") || bounded("name", 120))
            }
            "close" => {
                keys(&[], &["disposition"])
                    && args
                        .get("disposition")
                        .is_none_or(|value| matches!(value.as_str(), Some("save" | "discard")))
            }
            "save" => {
                keys(&["object_id"], &["source"])
                    && bounded("object_id", 128)
                    && (!args.contains_key("source") || bounded("source", 256))
            }
            "place" => {
                keys(&["object_id", "asset_id"], &["parent_id", "transform"])
                    && bounded("object_id", 128)
                    && bounded("asset_id", 128)
                    && hierarchy_tools::valid_creation_options(args)
            }
            "unpack" => {
                keys(&["object_id", "asset_id", "expected_source_hash"], &[])
                    && bounded("object_id", 128)
                    && bounded("asset_id", 128)
                    && has_source_hash()
            }
            "change" => {
                keys(&["object_ids", "asset_id"], &["preview"])
                    && bounded("asset_id", 128)
                    && args.get("preview").is_none_or(Value::is_boolean)
                    && args["object_ids"].as_array().is_some_and(|ids| {
                        (1..=256).contains(&ids.len())
                            && ids.iter().all(|id| {
                                id.as_str()
                                    .is_some_and(|id| !id.is_empty() && id.len() <= 128)
                            })
                    })
            }
            "apply" if args.contains_key("prefab_id") => {
                prefab_level_fields(args["property"].as_str()).is_some_and(|fields| {
                    keys(fields, &[]) && fields.iter().all(|field| bounded(field, 256))
                })
            }
            "apply" | "revert" => {
                if !bounded("object_id", 128) {
                    return false;
                }
                if args["property"] == "material" {
                    keys(
                        &[
                            "object_id",
                            "property",
                            "component_id",
                            "expected_source_hash",
                        ],
                        &[],
                    ) && bounded("component_id", 128)
                        && has_source_hash()
                } else if args["property"] == "tint" || args["property"] == "static" {
                    keys(&["object_id", "property", "component_id"], &[])
                        && bounded("component_id", 128)
                } else if action == "revert" && args["property"] == "removed_object" {
                    keys(&["object_id", "property", "removed_id"], &[])
                        && bounded("removed_id", 128)
                } else {
                    keys(&["object_id", "property"], &[])
                        && match args["property"].as_str() {
                            Some("position" | "rotation" | "scale") => true,
                            Some("added_object") => action == "revert",
                            _ => false,
                        }
                }
            }
            _ => false,
        };
    }
    if matches!(
        name,
        "asset_import" | "asset_refresh" | "scene_mesh" | "scene_model_place"
    ) {
        let revision = "expected_asset_revision";
        let mut keys = vec!["expected_session_token", "expected_revision", revision];
        match name {
            "asset_import" => keys.extend(["asset_id", "source"]),
            "asset_refresh" | "scene_model_place" => keys.push("asset_id"),
            "scene_mesh" => keys.extend(["object_id", "asset_id"]),
            _ => {}
        }
        let bounded_string = |value: &Value, limit| {
            value
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= limit)
        };
        if !exact_keys(
            args,
            &keys,
            if name == "scene_model_place" {
                &["name"]
            } else if name == "asset_import" {
                &[
                    "normal_policy",
                    "texture_role",
                    "sound_load_type",
                    "sound_compression",
                    "sound_quality",
                ]
            } else if name == "asset_refresh" {
                &["sound_load_type", "sound_compression", "sound_quality"]
            } else {
                &[]
            },
        ) || !bounded_string(&args["expected_session_token"], 256)
            || !canonical_u64(&args["expected_revision"])
            || !canonical_u64(&args[revision])
        {
            return false;
        }
        match name {
            "scene_model_place" => {
                bounded_string(&args["asset_id"], 128)
                    && args
                        .get("name")
                        .is_none_or(|value| bounded_string(value, 128))
            }
            "scene_mesh" => {
                bounded_string(&args["object_id"], 128)
                    && (args["asset_id"].is_null() || bounded_string(&args["asset_id"], 128))
            }
            _ => {
                let audio = ["sound_load_type", "sound_compression", "sound_quality"]
                    .into_iter()
                    .any(|key| args.contains_key(key));
                let mesh = args.contains_key("normal_policy");
                let texture = args.contains_key("texture_role");
                bounded_string(&args["asset_id"], 128)
                    && (name != "asset_import" || bounded_string(&args["source"], 256))
                    && args.get("normal_policy").is_none_or(|value| {
                        value.as_str().is_some_and(|policy| {
                            matches!(policy, "flat" | "authored_when_complete")
                        }) && args["source"]
                            .as_str()
                            .is_some_and(|source| source.ends_with(".obj"))
                    })
                    && args.get("texture_role").is_none_or(|value| {
                        value.as_str().is_some_and(|role| {
                            matches!(
                                role,
                                "base_color_srgb"
                                    | "roughness_linear"
                                    | "metallic_linear"
                                    | "normal_linear"
                                    | "emissive_srgb"
                                    | "occlusion_linear"
                                    | "data_linear"
                            )
                        }) && args["source"].as_str().is_some_and(|source| {
                            let extension = std::path::Path::new(source)
                                .extension()
                                .and_then(|extension| extension.to_str())
                                .map(str::to_ascii_lowercase);
                            matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "tga"))
                                || (extension.as_deref() == Some("hdr")
                                    && matches!(
                                        value.as_str(),
                                        Some("base_color_srgb" | "emissive_srgb")
                                    ))
                        })
                    })
                    && args.get("sound_load_type").is_none_or(|value| {
                        matches!(
                            value.as_str(),
                            Some("automatic" | "decompress_on_load" | "streaming")
                        )
                    })
                    && args.get("sound_compression").is_none_or(|value| {
                        matches!(value.as_str(), Some("preserve_source" | "flac"))
                    })
                    && args.get("sound_quality").is_none_or(|value| {
                        matches!(value.as_str(), Some("economy" | "balanced" | "high"))
                            && args
                                .get("sound_compression")
                                .is_none_or(|format| format == "flac")
                            && (name == "asset_refresh" || args["sound_compression"] == "flac")
                    })
                    && (!audio
                        || name == "asset_refresh"
                        || args["source"].as_str().is_some_and(|source| {
                            [".wav", ".ogg", ".mp3", ".flac"]
                                .iter()
                                .any(|suffix| source.ends_with(suffix))
                        }))
                    && [audio, mesh, texture]
                        .into_iter()
                        .filter(|set| *set)
                        .count()
                        <= 1
            }
        }
    } else {
        if name == "scene_inspect" {
            if let Some(screen_color) = args.get("screen_color") {
                return args.len() == 1 && screen_color == true;
            }
            if args.contains_key("search") {
                let offset = args.get("offset");
                let pinned = args.contains_key("expected_revision")
                    || args.contains_key("expected_session_token");
                return exact_keys(
                    args,
                    &["search"],
                    &["offset", "expected_session_token", "expected_revision"],
                ) && args["search"].as_str().is_some_and(|query| {
                    !query.trim().is_empty()
                        && query.trim().len() <= 128
                        && !query.trim().chars().any(char::is_control)
                }) && offset.is_none_or(canonical_u64)
                    && if pinned || offset.is_some_and(|offset| offset != "0") {
                        args.get("expected_revision").is_some_and(canonical_u64)
                            && args
                                .get("expected_session_token")
                                .and_then(Value::as_str)
                                .is_some_and(|token| !token.is_empty() && token.len() <= 256)
                    } else {
                        true
                    };
            }
            return exact_keys(args, &[], &["offset"])
                && args.get("offset").is_none_or(canonical_u64);
        }
        let extra = match name {
            "scene_transform" => "object_id",
            "scene_undo" | "scene_redo" => "",
            _ => return false,
        };
        let mut keys = vec!["expected_session_token", "expected_revision"];
        if !extra.is_empty() {
            keys.push(extra);
        }
        if name == "scene_transform" {
            keys.push("transform");
        }
        if !exact_keys(args, &keys, &[])
            || !args["expected_session_token"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 256)
            || !canonical_u64(&args["expected_revision"])
        {
            return false;
        }
        match name {
            "scene_transform" => {
                args["object_id"].is_string()
                    && args["transform"].as_object().is_some_and(|transform| {
                        exact_keys(transform, &["translation", "rotation", "scale"], &[])
                            && transform.values().all(|value| {
                                value.as_array().is_some_and(|values| {
                                    values.len() == 3 && values.iter().all(Value::is_number)
                                })
                            })
                    })
            }
            _ => true,
        }
    }
}

fn object_schema(properties: Value, required: Vec<&str>) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn tools() -> Value {
    let decimal = json!({"type":"string", "pattern":"^(0|[1-9][0-9]*)$", "maxLength":20,
        "description":"Canonical decimal u64; maximum 18446744073709551615."});
    let mut tools = vec![
        json!({"name":"project_list","description":"List the Rot Engine editors that are open, with their project folder and scene (or the registered projects, when a registry is configured).","inputSchema":object_schema(json!({}),vec![])}),
        json!({"name":"project_connect","description":"Choose which open editor to work with, by project name, project folder, scene file or ID from project_list. A folder or scene file that is not open is opened in Rot Engine. Required after a disconnect or document change, or when no unique editor is open. With a registry configured, connect the exact registered project and include the returned connection in later calls.","inputSchema":object_schema(json!({"project":{"type":"string","minLength":1,"maxLength":1024}}),vec!["project"])}),
    ];
    for (name, description) in [
        ("asset_inspect", "Inspect pages of project assets, GLB models, prefabs, materials, and import issues. Follow *_next_offset fields using the matching offsets."),
        ("asset_import", "Import a project-relative OBJ, PNG, JPEG, TGA, HDR, WAV, OGG, MP3, FLAC, Lua or GLB. OBJ defaults to flat normals; textures default to Base Color. Import a new ID for another role. Import persists the asset; use scene_model_place for GLB placement."),
        ("asset_refresh", "Reimport one asset, retaining last-good content on failure. For sound, set Load Type, Compression or Precision together in one Undo. GLB refresh preserves named structure, transforms, materials and placed scene copies."),
        ("scene_model_place", "Place a registered static GLB model as ordinary editable scene hierarchy/material copies under a creator-owned root. Requires inspected session, scene and asset revisions plus clean human drafts. Optional name labels the root. One atomic unsaved Undo entry; does not reimport or save. Reimport updates shared resources, not local scene values."),
        ("scene_prefab", "Open, save or close Prefab Mode. Create, place, change, apply, revert or unpack a prefab from the scene, or make a Prefab Variant. save keeps the object's own scale in the prefab. For place, omit transform to put the copy at its parent's origin with the scale the prefab was saved with. A given transform is used as it is and needs translation, rotation and scale."),
        ("scene_mesh", "Assign a registered mesh ID or null for procedural cube to one scene object; revisioned shared authored undo. A changed mesh beneath a textured material requires complete UVs; clear the material first to repair. Preview snapshot unchanged."),
        ("terrain_create", "Make a .terrain height file and import it as a mesh. With image, the file goes beside that project image and bright pixels are high ground; without one it is a flat Assets/Terrain.terrain (then Terrain 2, ...) of 129 by 129 samples, its ground a quarter of the way up so lower has room. Returns asset_id, source and asset_revision once the import has finished. Place it with scene_mesh and add a mesh collider to make it solid. Refuses to overwrite an existing .terrain. Not an Undo step; the file stays until deleted."),
        ("terrain_sculpt", "Apply a round brush stamp, or a stroke of stamps, to a terrain made by terrain_create: raise or lower the ground by strength units at the centre, or smooth or flatten it by strength 0 to 1, fading to nothing at the radius. mode paint moves the ground toward texture layer (0 is the material's Base Color map, 1 to 3 its terrain_layers) by strength 0 to 1. mode hole cuts the whole grid squares under the brush out of the ground, so bodies, rays and agents pass through; fill_hole puts them back; neither uses strength, which must still be above 0. mode noise lays hills up to strength units high, mode stamp presses a grey picture into the ground, and mode erode wears the ground with water and slides. Leave center, stamps and radius out to shape the whole terrain with noise or erode, or to paint it by slope and height with paint_rules. The same settings and seed give the same ground. center is [x, z] in the terrain's own space, with [0, 0] its middle; stamps instead lists 1 to 256 centres applied in order as one stroke. The .terrain file is rewritten and reimported, so every object showing the mesh follows. Each call is one step in the shared Undo history, named Sculpt Terrain, Paint Terrain or Shape Terrain; scene_undo puts the file back and refuses if it changed on disk since. Returns asset_id, source, asset_revision and the new revision."),
        ("terrain_settings", terrain_settings_tools::DESCRIPTION),
        ("asset_texture_settings", "Set a texture's own import settings, read back by asset_inspect: max_size (32 to 8192, a power of two; 8192 means no limit) drops whole mip levels until the longest edge fits; compression automatic (a build block-compresses by role) or none (a build ships the source; for pixel art and gradients); filter smooth or pixel; edges repeat or clamp. Omitted keys keep their values. Materials, sprites, UI images and particles that keep their default filter and edges follow the texture; a material's own Nearest or Clamp still wins. Only the texture is re-imported. One step in the shared Undo history. asset_inspect reports the result as build_format and build_gpu_bytes. Give asset_ids instead of asset_id to change up to 200 assets in one Undo step: every file is written or none is. On sounds, sound_load_type, sound_compression and sound_quality work as in asset_refresh. sound_tempo gives a sound its beats a minute for the beat clock (null: none), sound_beats_in_bar the beats in a bar (4 at first) and sound_first_beat the seconds into it of its first beat. labels replaces the labels of any kind of asset ([] removes them); add_labels and remove_labels change single ones. An asset has at most 8 labels of 32 bytes, compared without case; asset_inspect lists them. address names one prefab, mesh, texture, material, sound or Animation Clip for host.assets.load; a build includes every asset with one. With asset_ids, sound settings, labels or address the reply is changed (the number of assets) and asset_revision."),
        ("asset_import_scale", "Set an OBJ's or a GLB, glTF or FBX model's Import Scale, 0.0001 to 10000 (1 is the default). Positions, node offsets, bind poses and animated translations are multiplied by it, so a skinned clip keeps its shape. Refused while the open scene uses the model's meshes. The scale is written to the sidecar and the watcher re-imports the asset. One step in the shared Undo history. For a model, lods lists up to three descending triangle ratios (0.5 keeps half) for generated LOD meshes; [] removes them. asset_inspect lists each mesh's lod_mesh_ids; put them in a Mesh Renderer's lod_levels. retarget_from, on its own, lists up to 8 model IDs whose clips this model gets copies of, retargeted to its humanoid bones and named like \"Run (Runner)\"; [] removes them. humanoid, on its own, maps bones to nodes: {left_hand: node path or unique name, left_index_proximal: \"\" for no node, neck: null for automatic}; {} only reads; null resets every bone to automatic. It returns the whole map, the edited bones and the required bones missing. asset_inspect shows each model's humanoid_missing bones, retarget_from, retarget_problems and each copy's from."),
        ("asset_find_uses", "Find exact asset IDs and paths in the open scene, saved sibling scenes, prefabs, materials and project settings. The open_scene count includes unsaved edits and excludes its saved copy from files. For prefabs, instances list object_id, name, path and any inside_prefab. Check partial and unreadable before interpreting zero matches. Missing, changed or invalid files and bounded searches (4096 files, 256 MiB) can leave gaps."),
        ("project_audio_edit", "Add, rename or remove an audio bus, or set its volume, low-pass or high-pass cutoff (hertz, or null for none), reverb (amount, size, damping), echo (amount, time_ms, feedback_db), EQ, compressor or duck (an object of fields, or null for none; a new duck needs listen_to, the bus to duck under), in shared Undo. Or capture, apply, rename or remove a named snapshot of every bus's volume and, with effects true, its effects. Fields left out are kept. Master takes only an EQ and a compressor. Read project_audio from the first scene_inspect page for the bus IDs and fingerprint, and project_audio_inspect for the rows after its next_bus_offset and next_snapshot_offset. The reply is project_audio as it is after the edit, with the new fingerprint, and the changed bus as bus if it is past the first rows."),
        ("project_player_edit", "Replace the project Player profile in one shared Undo entry. Read project_player from the first scene_inspect page. Omit a field to use its default."),
        ("scene_inspect", "Page scene objects and edit guards. Set screen_color true for the source."),
        ("scene_create", "Create one procedural cube (default/null primitive), sphere, capsule, triangular prism, cylinder or plane with a new immutable object ID and display name. Revisioned, unsaved and shares human undo; preview unchanged."),
        ("scene_primitive", "Set one object's built-in shape: sphere, capsule, triangular_prism, cylinder, plane or null for cube. Clears a mesh asset in the same Undo entry. Session/revision and pending-human-draft guards apply; preview unchanged."),
        ("scene_rename", "Change an object's display name without changing its stable ID. Shares authored undo; preview unchanged."),
        ("scene_duplicate", "Duplicate selected subtrees as siblings in one Undo entry. Assigns fresh IDs and returns mappings."),
        ("scene_delete", "Delete one object, retaining its data and position in bounded authored undo. Preview unchanged."),
        ("scene_transform_many", "Atomically replace transforms for up to 256 objects with one revision and Undo entry. Bounded diff page; inspect after truncated responses."),
        ("scene_delete_many", "Atomically delete up to 256 objects and preserve them in one Undo entry. Bounded diff page; inspect after truncated responses."),
        ("scene_transform", "Replace one object's authored translation, Euler rotation in radians and scale. Requires the inspected identity/revision and clean human drafts. Unsaved; shares human undo; leaves preview unchanged."),
        ("scene_undo", "Undo one authored scene change in shared human/agent history, using the inspected identity/revision. Leaves preview unchanged."),
        ("scene_redo", "Redo one authored scene change in shared human/agent history, using the inspected identity/revision. Leaves preview unchanged."),
    ] {
        let mut properties = Map::new();
        let mut required = Vec::new();
        if name != "scene_inspect" && name != "asset_inspect" && name != "asset_find_uses" {
            properties.insert("expected_session_token".into(), json!({"type":"string","minLength":1,"maxLength":256}));
            properties.insert("expected_revision".into(), decimal.clone());
            required.extend(["expected_session_token", "expected_revision"]);
        }
        if name == "project_player_edit" {
            properties.insert("expected_player_fingerprint".into(), json!({"type":"string","pattern":"^[0-9a-f]{64}$"}));
            let level = object_schema(json!({
                "anti_aliasing":{"enum":[1,2,4]},
                "render_scale":{"type":"number","minimum":0.5,"maximum":1},
                "shadow_resolution":{"enum":[256,512,1024,2048]},
                "lod_bias":{"type":"number","minimum":0.25,"maximum":4},
                "light_shafts":{"enum":["off","low","medium","high"]},
                "screen_reflections":{"enum":["off","low","medium","high"]}
            }), vec![]);
            let mut quality_levels = object_schema(
                json!({"low":level.clone(),"medium":level.clone(),"high":level}),
                vec![],
            );
            quality_levels["description"] =
                json!("Edits to each level; omitted values keep the level's defaults.");
            let mut pixel_size = object_schema(
                json!({
                    "width":{"type":"integer","minimum":16,"maximum":3840},
                    "height":{"type":"integer","minimum":16,"maximum":2160}
                }),
                vec!["width", "height"],
            );
            pixel_size["description"] =
                json!("Draw the game at exactly this size, shown in whole-number steps.");
            let saves = object_schema(json!({
                "version":{"type":"integer","minimum":1,"maximum":rot_support::save_data::MAX_SAVE_VERSION,
                    "description":"The Save Version each save records. Raise it when saves change shape; a host.save.on_upgrade function updates older ones."},
                "notice_edits":{"type":"boolean","description":"Write a check value with each save, so host.save.edited and on_save_edited tell scripts of a save changed by hand. It notices casual edits and is not security."},
                "key":{"type":"string","maxLength":rot_support::save_data::MAX_SAVE_KEY_BYTES,"description":"Text mixed into the check value. It ships in the game; changing it makes older saves count as edited."}
            }), vec![]);
            properties.insert("profile".into(), object_schema(json!({
                "title":{"type":"string","minLength":1,"maxLength":128},
                "product_version":{"type":"string","minLength":1,"maxLength":64},
                "icon":{"type":"string","minLength":1,"maxLength":256,"description":"Project-relative PNG under Assets, up to 512 × 512."},
                "mode":{"enum":["windowed","borderless_fullscreen"]},
                "quality":{"enum":["default","low","medium","high"]},
                "render_scale":{"type":"number","minimum":0.5,"maximum":1,"description":"Fraction of the window the 3D scene renders at. Omit for 1."},
                "quality_levels":quality_levels,
                "localization":localization_tools::player_profile_schema(),
                "initial_size":object_schema(json!({
                    "width":{"type":"integer","minimum":800,"maximum":3840},
                    "height":{"type":"integer","minimum":540,"maximum":2160}
                }), vec!["width","height"]),
                "pixel_size":pixel_size,
                "saves":saves
            }), vec![]));
            required.extend(["expected_player_fingerprint", "profile"]);
        }
        if name == "project_audio_edit" {
            let id = json!({"type":"string","minLength":1,"maxLength":128});
            let name_field = json!({"type":"string","minLength":1});
            properties.insert("expected_audio_fingerprint".into(), json!({"type":"string","pattern":"^[0-9a-f]{64}$"}));
            let edits: Vec<Value> = [
                object_schema(json!({"action":{"enum":["add","rename"]},"bus_id":id,"name":name_field}),vec!["action","bus_id","name"]),
                object_schema(json!({"action":{"const":"remove"},"bus_id":id}),vec!["action","bus_id"]),
                object_schema(json!({"action":{"const":"set_volume"},"bus_id":id,"volume":{"type":"number","minimum":0,"maximum":1}}),vec!["action","bus_id","volume"]),
                object_schema(json!({"action":{"const":"set_low_pass"},"bus_id":id,"cutoff_hz":{"type":["number","null"],"minimum":20,"maximum":20000}}),vec!["action","bus_id","cutoff_hz"]),
                object_schema(json!({"action":{"const":"set_high_pass"},"bus_id":id,"cutoff_hz":{"type":["number","null"],"minimum":20,"maximum":20000}}),vec!["action","bus_id","cutoff_hz"])
            ].into_iter().chain(audio_edit::schemas(&id)).collect();
            properties.insert("edit".into(), json!({"oneOf":edits}));
            required.extend(["expected_audio_fingerprint","edit"]);
        }
        if name == "scene_inspect" || name == "asset_inspect" {
            properties.insert("offset".into(), decimal.clone());
        }
        if name == "scene_inspect" {
            properties.insert("screen_color".into(), json!({"const":true}));
            properties.insert("search".into(), json!({"type":"string","description":"v23 name or ID substring, case-insensitive; t:<type> and tag:<tag> filter."}));
            properties.insert("expected_session_token".into(), json!({"type":"string"}));
            properties.insert("expected_revision".into(), decimal.clone());
        }
        if matches!(name,"asset_import"|"asset_refresh"|"scene_mesh"|"scene_model_place") {
            properties.insert("expected_asset_revision".into(),decimal.clone());required.push("expected_asset_revision");
            properties.insert("asset_id".into(),if name=="scene_mesh" {json!({"type":["string","null"],"minLength":1,"maxLength":128})}else{json!({"type":"string","minLength":1,"maxLength":128})});required.push("asset_id");
            if name=="asset_import" {properties.insert("source".into(),json!({"type":"string","minLength":1,"maxLength":256,"description":"Relative project path; no traversal, absolute paths or escaping symlinks."}));required.push("source");}
            if name=="scene_mesh" {properties.insert("object_id".into(),json!({"type":"string","minLength":1,"maxLength":128}));required.push("object_id");}
        }
        if name == "terrain_create" {
            let extent = json!({"type":"number","minimum":0.01,"maximum":10000});
            let samples = json!({"type":"integer","minimum":2,"maximum":513,"description":"Default: the image's pixels, at most 513, or 129 without an image."});
            properties.insert("expected_asset_revision".into(), decimal.clone());
            properties.insert("image".into(), json!({"type":"string","minLength":1,"maxLength":256,"description":"PNG, JPEG or TGA under Assets/. Colour images use red. Leave out for a flat terrain."}));
            properties.insert("size".into(), json!({"type":"array","items":extent,"minItems":2,"maxItems":2,"description":"[x, z] footprint in units. Default [64, 64]."}));
            let mut height = extent.clone();
            height["description"] = json!("Height of a white pixel. Default 8.");
            properties.insert("height".into(), height);
            properties.insert("columns".into(), samples.clone());
            properties.insert("rows".into(), samples);
            required.push("expected_asset_revision");
        }
        if name == "terrain_settings" {
            terrain_settings_tools::add_schema(&mut properties, &decimal);
            required.extend(["expected_asset_revision", "object_id"]);
        }
        if name == "terrain_sculpt" {
            properties.insert("expected_asset_revision".into(), decimal.clone());
            properties.insert("asset_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"The mesh asset terrain_create returned."}));
            properties.insert("mode".into(), json!({"enum":["raise","lower","smooth","flatten","paint","hole","fill_hole","noise","stamp","erode"]}));
            terrain_shape_tools::add_schema(&mut properties);
            properties.insert("layer".into(), json!({"type":"integer","minimum":0,"maximum":3,"description":"For paint: 0 is the material's Base Color map, 1 to 3 its terrain_layers. Default 0."}));
            let point = json!({"type":"array","items":{"type":"number","minimum":-10000,"maximum":10000},"minItems":2,"maxItems":2});
            let mut center = point.clone();
            center["description"] = json!("[x, z] in the terrain's own space; [0, 0] is its middle. Give center or stamps.");
            properties.insert("center".into(), center);
            properties.insert("stamps".into(), json!({"type":"array","items":point,"minItems":1,"maxItems":256,"description":"A stroke: [x, z] centres stamped in order with the same brush, written once and undone as one Undo Stamp. Replaces center."}));
            properties.insert("radius".into(), json!({"type":"number","minimum":0.01,"maximum":10000,"description":"Units. Must reach at least one height sample. Needed with center or stamps."}));
            properties.insert("strength".into(), json!({"type":"number","exclusiveMinimum":0,"maximum":10000,"description":"Units of height for raise, lower, noise and stamp; 0 to 1 for smooth, flatten, paint and erode. Leave out only for paint by paint_rules."}));
            properties.insert("height".into(), json!({"type":"number","minimum":0,"maximum":10000,"description":"The height flatten moves toward. Required for flatten."}));
            required.extend(["expected_asset_revision", "asset_id", "mode"]);
        }
        if matches!(name, "asset_texture_settings" | "asset_import_scale" | "asset_find_uses") {
            properties.insert("asset_id".into(), json!({"type":"string","minLength":1,"maxLength":128}));
            if name != "asset_texture_settings" { required.push("asset_id"); }
        }
        if name == "asset_texture_settings" {
            let labels = json!({"type":"array","maxItems":8,"items":{"type":"string","minLength":1,"maxLength":32}});
            for key in ["labels", "add_labels", "remove_labels"] {
                properties.insert(key.into(), labels.clone());
            }
            properties.insert("address".into(), json!({"type":"string","maxLength":128,"description":"The name host.assets.load finds it by, on one asset. Empty removes it."}));
            properties.insert("asset_ids".into(), json!({"type":"array","minItems":1,"maxItems":200,"uniqueItems":true,"items":{"type":"string","minLength":1,"maxLength":128},"description":"Give either asset_id or asset_ids."}));
            properties.insert("sound_load_type".into(), json!({"enum":["automatic","decompress_on_load","streaming"]}));
            properties.insert("sound_compression".into(), json!({"enum":["preserve_source","flac"]}));
            properties.insert("sound_quality".into(), json!({"enum":["economy","balanced","high"]}));
            properties.insert("sound_tempo".into(), json!({"type":["number","null"],"minimum":20,"maximum":400}));
            properties.insert("sound_beats_in_bar".into(), json!({"type":"integer","minimum":1,"maximum":16}));
            properties.insert("sound_first_beat".into(), json!({"type":"number","minimum":0,"maximum":60}));
            properties.insert("expected_asset_revision".into(), decimal.clone());
            properties.insert("max_size".into(), json!({"enum":[32,64,128,256,512,1024,2048,4096,8192]}));
            properties.insert("compression".into(), json!({"enum":["automatic","none"]}));
            properties.insert("filter".into(), json!({"enum":["smooth","pixel"]}));
            properties.insert("edges".into(), json!({"enum":["repeat","clamp"]}));
            required.push("expected_asset_revision");
        }
        if name == "asset_import_scale" {
            properties.insert("import_scale".into(), json!({"type":"number","minimum":0.0001,"maximum":10000}));
            properties.insert("lods".into(), json!({"type":"array","maxItems":3,"items":{"type":"number","exclusiveMinimum":0,"exclusiveMaximum":1}}));
            properties.insert("retarget_from".into(), json!({"type":"array","maxItems":8,"items":{"type":"string","minLength":1,"maxLength":128}}));
            properties.insert("humanoid".into(), json!({"type":["object","null"],"maxProperties":64,"additionalProperties":{"type":["string","null"],"maxLength":1024}}));
        }
        if name == "asset_inspect" {
            properties.insert("model_offset".into(), decimal.clone());
            properties.insert("prefab_offset".into(), decimal.clone());
            properties.insert("material_offset".into(), decimal.clone());
            properties.insert("issue_offset".into(), decimal.clone());
            properties.insert("usage_asset_id".into(), json!({"type":"string","description":"Exact v23 texture or Lua script asset ID. Use offset for usage pages."}));
            properties.insert("expected_session_token".into(), json!({"type":"string"}));
            properties.insert("expected_revision".into(), decimal.clone());
            properties.insert("expected_asset_revision".into(), decimal.clone());
        }
        if name == "scene_model_place" { properties.insert("name".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"Optional display name for the creator-owned placement root."})); }
        if name == "scene_prefab" {
            let id = json!({"type":"string","minLength":1,"maxLength":128});
            properties.insert("action".into(), json!({"enum":["open","save_stage","close","save","place","apply","revert","unpack","variant","change"],"description":"Open from a prefab asset or linked object. change gives the instances object_ids the prefab asset_id: they keep their place and matching changes, and the reply lists what was dropped. variant makes a Prefab Variant of asset_id, optionally named. Edit with ordinary scene object and component tools. save_stage uses only the active document guards. The editor keeps the prefab source hash from open. save creates a prefab from a scene object. In Prefab Mode, place puts a linked prefab inside the open prefab, and revert and unpack work on it; apply and save are refused."}));
            properties.insert("object_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"For open, supply a linked object ID or asset_id. Use the instance root for unpack, a new ID for place, or the target object for save, apply and revert."}));
            properties.insert("asset_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"Use a prefab asset ID for open, place, unpack, variant or change."}));
            properties.insert("name".into(), json!({"type":"string","minLength":1,"maxLength":120}));
            properties.insert("disposition".into(), json!({"enum":["save","discard"],"description":"Required when closing a dirty draft. Omit to close a clean draft."}));
            properties.insert("source".into(), json!({"type":"string","maxLength":256,"description":"Optional new Assets/*.prefab path for save."}));
            properties.insert("object_ids".into(), json!({"type":"array","items":id,"minItems":1,"maxItems":256,"description":"Instance roots for change, one Undo step."}));
            properties.insert("preview".into(), json!({"type":"boolean","description":"For change: reply with what would be dropped and change nothing."}));
            properties.insert("prefab_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"For apply: the prefab that takes the value, the instance's own or one of the override's apply_to entries in scene_components_inspect. Its copies and the prefabs that hold it follow. Outer prefabs' own values for it are cleared."}));
            properties.insert("field".into(), json!({"type":"string","maxLength":256,"description":"With prefab_id and property field."}));
            properties.insert("script_property".into(), json!({"type":"string","maxLength":128,"description":"With prefab_id and property script."}));
            properties.insert("removed_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"For removed_object: the object's ID in the prefab, from prefab_overrides in scene_components_inspect."}));
            properties.insert("property".into(), json!({"enum":["position","rotation","scale","tint","static","material","tags","layer","script","field","added","removed","added_object","removed_object"],"description":"Those after material need apply with prefab_id. added_object and removed_object also take revert: a child object that this instance added, by its object_id, or one of the prefab's that it removed, by object_id of the instance root and removed_id."}));
            properties.insert("component_id".into(), id);
            properties.insert("expected_source_hash".into(), json!({"type":"string","pattern":"^[0-9a-f]{64}$","description":"Read prefab_instance for unpack or prefab_material for material Apply/Revert."}));
            hierarchy_tools::creation_properties(&mut properties);
            properties["transform"]["description"] = json!("For place. Parent-local TRS. XYZ Euler radians about fixed X, then Y, then Z. +Y up, right-handed. Omit for the parent's origin at the prefab's own scale; scale [1,1,1] places it at unit scale.");
            required.push("action");
        }
        if matches!(name, "asset_import" | "asset_refresh") {
            properties.insert("sound_load_type".into(), json!({
                "type":"string", "enum":["automatic","decompress_on_load","streaming"],
                "description":"Automatic streams clips at least ten seconds long."
            }));
        }
        if matches!(name, "asset_import" | "asset_refresh") {
            properties.insert("sound_compression".into(), json!({
                "enum":["preserve_source","flac"],
                "description":"Build encoding. Defaults to preserve_source for new sounds."
            }));
            properties.insert("sound_quality".into(), json!({
                "enum":["economy","balanced","high"],
                "description":"FLAC precision: 8, 12 or 16 bits. Defaults to high."
            }));
        }
        if name=="asset_import" {properties.insert("normal_policy".into(),json!({"type":"string","enum":["flat","authored_when_complete"],"description":"OBJ mesh import interpretation: flat geometric normals, or complete valid authored corner normals with flat fallback when incomplete. Omitted uses the existing flat route; Texture and GLB imports reject this field. Import another asset identity to change an accepted interpretation."}));}
        if name=="asset_import" {properties.insert("texture_role".into(),json!({"type":"string","enum":["base_color_srgb","roughness_linear","metallic_linear","normal_linear","emissive_srgb","occlusion_linear","data_linear"],"description":"Immutable PNG, JPEG, TGA or HDR role. Omission uses base_color_srgb. data_linear: four linear channels, for shader_textures, height and coat maps. HDR supports only the base color and emissive role IDs, both interpreted as linear HDR. Cannot combine with normal_policy."}));}
        if matches!(name, "scene_create" | "scene_rename" | "scene_delete") {
            properties.insert("object_id".into(), json!({"type":"string","minLength":1,"maxLength":128,"description":"Immutable object identity, distinct from its display name."}));
            required.push("object_id");
            if name != "scene_delete" {
                properties.insert("name".into(), json!({"type":"string","minLength":1,"maxLength":128}));
                required.push("name");
            }
        }
        if name == "scene_duplicate" {
            properties.insert("object_ids".into(), json!({"type":"array","items":{"type":"string","minLength":1,"maxLength":128},"minItems":1,"maxItems":256,"uniqueItems":true,"description":"Selected object IDs. Copies their topmost subtrees and assigns fresh IDs."}));
            required.push("object_ids");
        }
        if matches!(name, "scene_create" | "scene_primitive") {
            properties.insert("primitive".into(), json!({"enum":["sphere","capsule","triangular_prism","cylinder","plane",null],"description":"Built-in geometry, not a collider or asset. Null means cube."}));
            if name == "scene_primitive" {
                properties.insert("object_id".into(), json!({"type":"string","minLength":1,"maxLength":128}));
                required.extend(["object_id", "primitive"]);
            }
        }
        if name == "scene_create" {
            hierarchy_tools::creation_properties(&mut properties);
        }
        if matches!(name, "scene_transform_many" | "scene_delete_many") {
            let id = json!({"type":"string","minLength":1,"maxLength":128});
            let (field, item) = if name == "scene_delete_many" {
                ("object_ids", id)
            } else {
                let vector = json!({"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3});
                let transform = object_schema(json!({"translation":vector,"rotation":vector,"scale":vector}),vec!["translation","rotation","scale"]);
                ("transforms", object_schema(json!({"object_id":id,"transform":transform}),vec!["object_id","transform"]))
            };
            properties.insert(field.into(),json!({"type":"array","items":item,"minItems":1,"maxItems":256}));
            required.push(field);
        }
        if name == "scene_transform" {
            properties.insert("object_id".into(), json!({"type":"string", "description":"Exact stable object ID returned by scene_inspect."}));
            let vector = json!({"type":"array", "items":{"type":"number"}, "minItems":3, "maxItems":3});
            properties.insert("transform".into(), object_schema(json!({"translation":vector, "rotation":vector, "scale":vector}), vec!["translation", "rotation", "scale"]));
            required.extend(["object_id", "transform"]);
        }
        let mut input_schema = object_schema(Value::Object(properties),required);
        if name == "asset_import" {
            input_schema["allOf"] = json!([
                {"not":{"required":["normal_policy","texture_role"]}},
                {"if":{"anyOf":[{"required":["sound_load_type"]},{"required":["sound_compression"]},{"required":["sound_quality"]}]},"then":{"properties":{"source":{"pattern":"\\.(wav|ogg|mp3|flac)$"}},"not":{"anyOf":[{"required":["normal_policy"]},{"required":["texture_role"]}]}}},
                {"if":{"required":["sound_quality"]},"then":{"required":["sound_compression"],"properties":{"sound_compression":{"const":"flac"}}}},
                {"if":{"required":["normal_policy"]},"then":{"properties":{"source":{"pattern":"\\.obj$"}}}},
                {"if":{"required":["texture_role"]},"then":{"properties":{"source":{"pattern":"\\.([pP][nN][gG]|[jJ][pP][eE]?[gG]|[tT][gG][aA]|[hH][dD][rR])$"}}}}
            ]);
        }
        if name == "asset_refresh" {
            input_schema["not"] = json!({"required":["sound_compression","sound_quality"],"properties":{"sound_compression":{"const":"preserve_source"}}});
        }
        tools.push(json!({"name":name,"description":description,
            "inputSchema":input_schema,
            "annotations":{"readOnlyHint":matches!(name, "scene_inspect" | "asset_inspect"), "openWorldHint":false}}));
    }
    tools.extend(component_tools::list());
    tools.extend(hierarchy_tools::list());
    tools.push(asset_reveal_tools::object_definition());
    tools.push(agent_brief::definition());
    tools.push(agent_brief::progress());
    tools.extend(material_tools::list());
    tools.extend(lighting_tools::list());
    tools.extend(view_tools::list());
    tools.push(json!({
        "name":EDITOR_PROFILER_INSPECT,
        "inputSchema":object_schema(json!({"memory_rows":{"type":"integer","minimum":1,"maximum":100,
            "description":"Also return this many of the latest memory snapshot's largest rows."}}), vec![]),
        "annotations":{"readOnlyHint":true,"openWorldHint":false}
    }));
    tools.extend(capture_tools::list());
    tools.extend(export_tools::list());
    tools.push(json!({
        "name":"asset_entry_inspect",
        "inputSchema":object_schema(json!({
            "asset_id":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$",
                "description":"Exact registered asset or generated clip ID from asset_inspect."},
            "kind":{"type":"string","enum":["material","model","model_clip"],"description":"Select the namespace for a registered material, imported model or generated model clip."}
        }), vec!["asset_id"]),
        "annotations":{"readOnlyHint":true,"openWorldHint":false}
    }));
    tools.push(asset_reveal_tools::definition());
    tools.extend(build_request_tools::list());
    tools.push(project_scene_tools::definition());
    tools.push(project_scene_tools::open_request_definition());
    tools.push(project_scene_tools::create_request_definition());
    tools.push(project_start::definition());
    tools.extend(play_check_tools::list());
    tools.extend(persistence_tools::list());
    tools.extend(behavior_tools::list());
    tools.extend(runtime_tools::list());
    tools.extend(hud_tools::list());
    tools.extend(player_view_tools::list());
    tools.push(audio_edit::inspect_definition());
    tools.extend(localization_tools::list());
    tools.extend(animation_clip_tools::list());
    tools.extend(timeline_file_tools::list());
    tools.extend(material_function_tools::list());
    tools.extend(physics_material_tools::list());
    tools.extend(sprite_atlas_tools::list());
    tools.extend(sprite_rig_tools::list());
    tools.extend(sorting_layer_tools::list());
    tools.extend(game_variable_tools::list());
    tools.extend(shader_value_tools::list());
    tools.extend(animation_tools::list());
    tools.push(timeline_tools::definition());
    tools.extend(music_tools::list());
    tools.push(reflection_tools::definition());
    tools.push(reflection_tools::light_definition());
    tools.push(reflection_tools::lighting_definition());
    tools.push(nav_tools::definition());
    tools.push(lua_completion_tools::definition());
    tools.extend(visual_script_tools::list());
    tools.push(json!({"name":"viewport_screenshot","description":"","inputSchema":object_schema(json!({"view":view_tools::view_schema()}),vec![]),"annotations":{"readOnlyHint":true}}));
    tools.push(json!({"name":"project_disconnect","description":"","inputSchema":object_schema(json!({}),vec![])}));
    tools.push(tool_catalog::definition());
    json!({"tools":tools})
}

/// Arguments the adapter fills in from the open scene when a call leaves them
/// out, so a client need not read before every edit.
const SCENE_GUARDS: [(&str, &str); 2] = [
    ("expected_session_token", "session_token"),
    ("expected_revision", "revision"),
];

/// What tools/list shows: the plain description, and only the schema a client
/// needs to form a call. Bounds and exact shapes are still checked by
/// valid_arguments and the editor.
fn listed(bound_to_editor: bool) -> Value {
    fn compact(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for key in [
                    "minLength",
                    "maxLength",
                    "pattern",
                    "additionalProperties",
                    "minItems",
                    "maxItems",
                    "uniqueItems",
                    "minimum",
                    "maximum",
                    "exclusiveMinimum",
                    "exclusiveMaximum",
                    "description",
                ] {
                    map.remove(key);
                }
                map.values_mut().for_each(compact);
            }
            Value::Array(items) => items.iter_mut().for_each(compact),
            _ => {}
        }
    }
    let mut listed = json!({"tools": tool_definitions().iter()
        .filter(|tool| {
            let name = tool["name"].as_str().unwrap();
            tool_catalog::advertised(name) && tool_catalog::available(name, bound_to_editor)
        })
        .collect::<Vec<_>>()});
    for tool in listed["tools"].as_array_mut().unwrap() {
        let name = tool["name"].as_str().unwrap().to_owned();
        let schema = &mut tool["inputSchema"];
        if name != "scene_save" {
            if !matches!(
                name.as_str(),
                "scene_components_edit" | "asset_inspect" | "scene_inspect"
            ) {
                if let Some(properties) =
                    schema.get_mut("properties").and_then(Value::as_object_mut)
                {
                    for (guard, _) in SCENE_GUARDS {
                        properties.remove(guard);
                    }
                }
            }
            if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
                required.retain(|r| !SCENE_GUARDS.iter().any(|(guard, _)| r == *guard));
            }
        }
        if name == "scene_components_edit" {
            for guard in ["expected_revision", "expected_asset_revision"] {
                schema["properties"][guard]["type"] = json!(["string", "integer"]);
            }
            let edits = &mut schema["properties"]["edits"]["items"];
            *edits = component_tools::advertised_edit_items(edits);
        }
        if name == "asset_import" {
            // Exact extension and option combinations are in the full schema.
            schema.as_object_mut().expect("tool schema").remove("allOf");
            // The role names grow with the engine; describe lists them.
            schema["properties"]["texture_role"] = json!({"type":"string"});
        }
        if name == "scene_prefab" {
            // Arguments of change and of apply with a prefab_id, and the
            // property names, are in the full schema.
            if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
                for key in PREFAB_LEVEL_ARGUMENTS {
                    properties.remove(key);
                }
                properties.insert("property".into(), json!({"type":"string"}));
            }
        }
        if name == "asset_refresh" {
            schema.as_object_mut().expect("tool schema").remove("not");
        }
        // How to send a device or fingers is in the full schema.
        if let Some(frame) = schema
            .pointer_mut("/properties/input_frame/properties")
            .and_then(Value::as_object_mut)
        {
            for entry in [rot_scene::input::DEVICE_ID, rot_scene::input::TOUCHES_ID] {
                frame.remove(entry);
            }
        }
        if name == "scene_display_set" {
            // Advertise compact fog/post shapes; rot_tools describe exposes full bounds.
            if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
                props.insert("fog".into(), json!({"type":["object","null"]}));
                props.insert("post_process".into(), json!({"type":["object","null"]}));
            }
        }
        compact(schema);
        let read_only = tool["annotations"]["readOnlyHint"] == true;
        let object = tool.as_object_mut().unwrap();
        object.remove("annotations");
        if read_only {
            object.insert("annotations".into(), json!({"readOnlyHint":true}));
        }
        let description = match name.as_str() {
            "scene_components_edit" => "For Add, describe topic:components with arguments.type. For other edits, use rot_tools describe with arguments.operation. Call scene_components_edit directly.",
            "scene_prefab" => "Prefab Mode and edits. Describe variants via rot_tools with arguments.action set to variant.",
            _ => tool_description(&name),
        };
        object.insert("description".into(), json!(description));
    }
    listed
}

fn tool_description(name: &str) -> &'static str {
    descriptions::DESCRIPTIONS
        .iter()
        .find(|(key, _)| *key == name)
        .map_or("", |(_, description)| *description)
}

fn tool_definitions() -> &'static [Value] {
    static DEFINITIONS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        tools()["tools"]
            .as_array_mut()
            .map(std::mem::take)
            .expect("tool definitions")
    })
}

fn tool_definition(name: &str) -> Option<&'static Value> {
    tool_definitions().iter().find(|tool| tool["name"] == name)
}

/// While the creator has paused AI edits the editor refuses changes (they
/// did not apply); hold the call and ask again until resumed, within the
/// time an MCP client usually allows a tool call.
fn wait_while_paused(
    bridge: &mut impl FnMut(&str, &Value) -> Value,
    name: &str,
    arguments: &Value,
) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(50);
    loop {
        let result = bridge(name, arguments);
        if result["error"]["code"] != "ai_paused" || std::time::Instant::now() >= deadline {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Tools whose full schema requires the scene guards.
fn guarded(name: &str) -> bool {
    tool_definition(name).is_some_and(|tool| {
        tool["inputSchema"]["required"]
            .as_array()
            .is_some_and(|required| required.iter().any(|field| field == "expected_revision"))
    })
}

/// Accept JSON integers wherever a tool takes a decimal string, by turning
/// them into that string before validation.
fn decimals_as_strings(schema: &Value, value: &mut Value) {
    if schema["pattern"] == "^(0|[1-9][0-9]*)$" {
        if let Some(number) = value.as_u64() {
            *value = json!(number.to_string());
        }
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                decimals_as_strings(&schema["properties"][key], item);
            }
        }
        Value::Array(items) => {
            for item in items {
                decimals_as_strings(&schema["items"], item);
            }
        }
        _ => {}
    }
}

impl Server {
    /// Fill in left-out scene guards from the last known scene state, reading
    /// it from the editor only when nothing is known. True when filled.
    fn fill_scene_guards(
        &mut self,
        name: &str,
        arguments: &mut Value,
        bridge: &mut impl FnMut(&str, &Value) -> Value,
    ) -> bool {
        let Some(map) = arguments.as_object() else {
            return false;
        };
        if tool_catalog::explicit_scene_guards(name)
            || !guarded(name)
            || SCENE_GUARDS
                .iter()
                .all(|(guard, _)| map.contains_key(*guard))
        {
            return false;
        }
        if self.scene_guards.is_none() {
            let mut current = bridge("viewport_inspect", &json!({}));
            if current["error"]["code"] == "unsupported_operation" {
                current = bridge("scene_inspect", &json!({}));
            }
            if current["ok"] != true {
                return false;
            }
            self.observe_guards(&current["result"]);
        }
        let Some(known) = &self.scene_guards else {
            return false;
        };
        for (index, (guard, _)) in SCENE_GUARDS.iter().enumerate() {
            if arguments.get(*guard).is_none() {
                arguments[*guard] = known[index].clone();
            }
        }
        true
    }

    /// Remember the session token and revision any reply reports.
    fn observe_guards(&mut self, value: &Value) {
        let token = &value["session_token"];
        let revision = &value["revision"];
        match (
            &mut self.scene_guards,
            token.is_string(),
            revision.is_string(),
        ) {
            (_, true, true) => self.scene_guards = Some([token.clone(), revision.clone()]),
            (Some(known), false, true) => known[1] = revision.clone(),
            _ => {}
        }
    }

    /// Run a tool call. An edit whose guards were filled in here and that met
    /// a newer scene (the creator edited meanwhile) did not apply, so it is
    /// sent once more against the current scene.
    fn call_tool(
        &mut self,
        name: &str,
        mut arguments: Value,
        bridge: &mut impl FnMut(&str, &Value) -> Value,
    ) -> Value {
        if let Some(message) = tool_catalog::platform_handoff(name) {
            return domain_error("unsupported_platform", message);
        }
        let schema = tool_definition(name).map_or(&Value::Null, |tool| &tool["inputSchema"]);
        decimals_as_strings(schema, &mut arguments);
        if name == "scene_components_edit" {
            component_tools::accept_property_name(&mut arguments);
        }
        // Save and screen color changes require the client's original scene pins.
        // A screen color compiler result can only be used by a new explicit request.
        if name == "scene_save"
            || (name == "scene_display_set" && arguments.get("screen_color").is_some())
        {
            return if valid_arguments(name, &arguments) {
                bridge(name, &arguments)
            } else {
                invalid_arguments(name, schema, &arguments)
            };
        }
        let pinned = SCENE_GUARDS
            .iter()
            .any(|(guard, _)| arguments.get(*guard).is_some());
        let filled = self.fill_scene_guards(name, &mut arguments, bridge);
        if !valid_arguments(name, &arguments) {
            return invalid_arguments(name, schema, &arguments);
        }
        let mut result = wait_while_paused(bridge, name, &arguments);
        for _ in 0..2 {
            let stale = matches!(
                result["error"]["code"].as_str(),
                Some("stale_revision" | "stale_session")
            );
            if result["ok"] == true {
                self.observe_guards(&result["result"]);
                if guarded(name) && !result["result"]["revision"].is_string() {
                    self.scene_guards = None;
                }
            } else {
                self.observe_guards(&result["error"]);
            }
            if !(filled && stale && !pinned) {
                break;
            }
            if result["error"]["revision"].is_null() {
                self.scene_guards = None;
            }
            for (guard, _) in SCENE_GUARDS {
                arguments.as_object_mut().unwrap().remove(guard);
            }
            self.fill_scene_guards(name, &mut arguments, bridge);
            result = wait_while_paused(bridge, name, &arguments);
        }
        result
    }
}

/// viewport_capture_start, then viewport_capture_inspect until the image is
/// ready, in one call.
fn screenshot(args: &Value, bridge: &mut impl FnMut(&str, &Value) -> Value) -> Value {
    // Framing updates the shared viewport on its next redraw. Never capture
    // the old camera if a client immediately asks for the framed image.
    let redraw_deadline = std::time::Instant::now() + std::time::Duration::from_millis(750);
    let mut pinned_scene = None;
    let mut inspect = args.clone();
    let started = loop {
        let view = bridge("viewport_inspect", &inspect);
        let result = if view["ok"] == true {
            let view = &view["result"];
            if inspect.get("view").is_none() {
                if let Some(key) = view.get("view").filter(|value| value.is_string()) {
                    inspect["view"] = key.clone();
                }
            }
            // Keep the original scene guards even when a redraw moves the viewport.
            let (token, revision) = pinned_scene
                .get_or_insert_with(|| (view["session_token"].clone(), view["revision"].clone()));
            let mut start = json!({
                "expected_session_token": token,
                "expected_revision": revision,
                "expected_view_revision": view["view_revision"],
            });
            if let Some(key) = inspect.get("view") {
                start["view"] = key.clone();
            }
            bridge("viewport_capture_start", &start)
        } else {
            view
        };
        if !matches!(
            result["error"]["code"].as_str(),
            Some("viewport_pending" | "stale_view")
        ) || std::time::Instant::now() >= redraw_deadline
        {
            break result;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    if started["ok"] != true {
        return started;
    }
    let capture = json!({"capture_id":started["result"]["capture_id"]});
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let result = bridge("viewport_capture_inspect", &capture);
        if result["ok"] != true
            || result["result"]["status"] != "pending"
            || std::time::Instant::now() >= deadline
        {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

impl Server {
    fn handle(
        &mut self,
        frame: &[u8],
        mut bridge: impl FnMut(&str, &Value) -> Value,
    ) -> Option<Value> {
        let request: Value = match strict_json::parse(frame) {
            Ok(value) => value,
            Err(_) => return Some(rpc_error(Value::Null, -32700, "Invalid JSON")),
        };
        let Some(object) = request.as_object() else {
            return Some(rpc_error(
                Value::Null,
                -32600,
                "Expected one JSON-RPC object; batches are unsupported",
            ));
        };
        let id = object.get("id").cloned();
        if request["jsonrpc"] != "2.0"
            || !request["method"].is_string()
            || id
                .as_ref()
                .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
            || !exact_keys(object, &["jsonrpc", "method"], &["id", "params"])
            || object
                .get("params")
                .is_some_and(|params| !params.is_object())
        {
            return Some(rpc_error(
                id.filter(|id| id.is_string() || id.is_i64() || id.is_u64())
                    .unwrap_or(Value::Null),
                -32600,
                "Invalid JSON-RPC request",
            ));
        }
        let method = request["method"].as_str().expect("validated method");
        let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
        // Notifications never receive replies, including unknown/malformed lifecycle notifications.
        let Some(id) = id else {
            if method == "notifications/initialized" && self.lifecycle == Lifecycle::Initializing {
                self.lifecycle = Lifecycle::Ready;
            }
            // Bounded synchronous operations cannot be cancelled after dispatch. No jobs/queue.
            return None;
        };
        let result = match method {
            "ping" => Ok(json!({})),
            "initialize" => {
                if self.lifecycle != Lifecycle::New {
                    Err((-32600, "Session is already initialized"))
                } else if !params["protocolVersion"].is_string()
                    || !params["capabilities"].is_object()
                    || !params["clientInfo"].is_object()
                    || !params["clientInfo"]["name"].is_string()
                    || !params["clientInfo"]["version"].is_string()
                {
                    Err((
                        -32602,
                        "initialize requires protocolVersion, capabilities and clientInfo",
                    ))
                } else {
                    self.lifecycle = Lifecycle::Initializing;
                    self.client_name = params["clientInfo"]["name"]
                        .as_str()
                        .filter(|name| trust::valid_name(name))
                        .map(str::to_owned);
                    let saving = tool_catalog::platform_handoff("scene_save").unwrap_or(concat!(
                        "Use scene_persistence_inspect for scene_save guards. v23 saves the active scene in place. ",
                        "If the save outcome is unknown, inspect the receipt before taking further action."
                    ));
                    let routing = if self.bound_to_editor {
                        BOUND_INSTRUCTIONS
                    } else {
                        DISCOVERY_INSTRUCTIONS
                    };
                    Ok(
                        json!({"protocolVersion":PROTOCOL,"capabilities":{"tools":{}},
                        "serverInfo":{"name":"rot-mcp","version":env!("CARGO_PKG_VERSION")},
                        "instructions":format!("{SHARED_INSTRUCTIONS}{saving} {routing}")}),
                    )
                }
            }
            _ if self.lifecycle != Lifecycle::Ready => Err((
                -32002,
                "Complete initialize and notifications/initialized first",
            )),
            "tools/list" => {
                if params
                    .as_object()
                    .is_some_and(|params| exact_keys(params, &[], &["_meta"]))
                {
                    Ok(listed(self.bound_to_editor))
                } else {
                    Err((-32602, "No cursor or other parameters are supported"))
                }
            }
            "tools/call" => {
                let Some(params) = params.as_object() else {
                    unreachable!()
                };
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                if !exact_keys(params, &["name"], &["arguments", "_meta"])
                    || tool_definition(name).is_none()
                {
                    Err((-32602, "Unknown tool or tools/call parameters"))
                } else if name == "rot_tools" {
                    Ok(tool_result(tool_catalog::handle(
                        self,
                        &arguments,
                        &mut bridge,
                    )))
                } else if name == "viewport_screenshot" {
                    if view_tools::valid("viewport_inspect", &arguments) {
                        Ok(tool_result(screenshot(&arguments, &mut bridge)))
                    } else {
                        Ok(tool_result(domain_error(
                            "invalid_arguments",
                            "view must be scene or game",
                        )))
                    }
                } else {
                    Ok(tool_result(self.call_tool(name, arguments, &mut bridge)))
                }
            }
            _ => Err((-32601, "Method not found")),
        };
        Some(match result {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err((code, message)) => rpc_error(id, code, message),
        })
    }
}

/// Snapshot the locator exactly once per adapter process, lazily on its first
/// project call. initialize/tools/list do not open or consume owner authority.
#[derive(Default)]
struct Adapter {
    attempted: bool,
    client: Option<connection::Client>,
    binding: Value,
    /// No configuration: find running editors in this directory.
    discovery: Option<std::path::PathBuf>,
    /// The selected editor incarnation and open document, including after retirement.
    pinned: Option<discovery::Selection>,
    /// Explicit disconnect can occur before the first selection.
    disconnected: bool,
    /// The AI app's name, presented with its trust token.
    client_name: Option<String>,
    panel: Option<panel::Session>,
    #[cfg(any(target_os = "linux", windows))]
    project_start: project_start::ProjectStart,
}
impl Adapter {
    fn configured() -> Self {
        let discovery = std::env::var_os("ROT_MCP_LOCATOR")
            .is_none()
            .then(discovery::directory);
        Self {
            discovery,
            ..Self::default()
        }
    }
    fn bound_to_editor(&self) -> bool {
        self.panel.is_some() || self.discovery.is_none()
    }
    fn call(&mut self, name: &str, arguments: &Value) -> Value {
        if name == project_start::NAME {
            if self.bound_to_editor() {
                return domain_error(
                    "locator_mode",
                    "Starting a project requires a local external AI connection.",
                );
            }
            #[cfg(any(target_os = "linux", windows))]
            return self.project_start.call(arguments);
            #[cfg(not(any(target_os = "linux", windows)))]
            return domain_error(
                "unsupported_platform",
                "This AI request is available on Linux and Windows. Use New Project in Rot Engine.",
            );
        }
        if (build_request_tools::supported(name) || project_scene_tools::is_review_request(name))
            && arguments.get("connection").is_some()
            && self.bound_to_editor()
        {
            return domain_error(
                "connection_changed",
                "Remove the connection field when using a fixed editor attachment.",
            );
        }
        if let Some(panel) = &mut self.panel {
            return panel.call(name, arguments);
        }
        if let Some(directory) = self.discovery.clone() {
            return self.call_discovered(&directory, name, arguments);
        }
        if matches!(
            name,
            "project_connect" | "project_list" | "project_disconnect"
        ) {
            return domain_error("locator_mode", "project_list, project_connect and project_disconnect are unavailable when ROT_MCP_LOCATOR is set.");
        }
        if !self.attempted {
            self.attempted = true;
            self.client = std::env::var_os("ROT_MCP_LOCATOR")
                .and_then(|path| connection::Client::open(path.into()).ok());
        }
        self.client.as_mut().map_or_else(
            || domain_error("bridge_unavailable", "A matched private ROT_MCP_LOCATOR and explicit editor owner approval are required. Legacy socket-only attachment is unsupported; no fallback."),
            |client| client.call(name, arguments),
        )
    }
}

fn run(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    client: Option<String>,
    mut adapter: Adapter,
) -> io::Result<()> {
    let mut server = Server {
        bound_to_editor: adapter.bound_to_editor(),
        ..Server::default()
    };
    while let Some(frame) = read_frame(reader, MAX_FRAME)? {
        adapter.client_name = client.clone().or_else(|| server.client_name.clone());
        if let Some(response) = server.handle(&frame, |op, args| adapter.call(op, args)) {
            let serialized = response.to_string();
            if serialized.len() + 1 > MAX_OUTPUT {
                return Err(io::Error::other(
                    "MCP response exceeds byte limit; closing transport",
                ));
            }
            writer.write_all(serialized.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (client, adapter) = match args.as_slice() {
        [] if !panel::configured() => (None, Adapter::configured()),
        [flag, name] if flag == "--client" && trust::valid_name(name) && !panel::configured() => {
            (Some(name.clone()), Adapter::configured())
        }
        [flag, name] if flag == "--panel" => match panel::Session::from_env(name) {
            Some(panel) => (
                None,
                Adapter {
                    panel: Some(panel),
                    ..Adapter::default()
                },
            ),
            None => {
                eprintln!("rot-mcp: missing or invalid Agent turn configuration");
                std::process::exit(2);
            }
        },
        _ => {
            eprintln!("usage: rot-mcp [--client NAME | --panel NAME]");
            std::process::exit(2);
        }
    };
    if let Err(error) = run(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        client,
        adapter,
    ) {
        eprintln!("rot-mcp: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    mod desktop_commands;

    const DIRECT_TOOL_COUNT: usize =
        30 + 2 * cfg!(unix) as usize + 2 * cfg!(target_os = "linux") as usize;

    #[test]
    fn screenshot_waits_for_new_pixels_and_preserves_scene_guards() {
        for replaced in [false, true] {
            let mut starts = 0;
            let result = screenshot(&json!({}), &mut |op, args| match op {
                "viewport_inspect" => {
                    if starts == 0 {
                        assert_eq!(args, &json!({}));
                    } else {
                        assert_eq!(args, &json!({"view":"game"}));
                    }
                    json!({"ok":true,"result":{
                        "session_token": if replaced && starts != 0 { "new" } else { "doc" },
                        "revision": if replaced && starts != 0 { "0" } else { "5" },
                        "view_revision": starts.to_string(), "view":"game"
                    }})
                }
                "viewport_capture_start" => {
                    assert_eq!(args["expected_session_token"], "doc");
                    assert_eq!(args["expected_revision"], "5");
                    assert_eq!(args["view"], "game");
                    assert_eq!(args["expected_view_revision"], starts.to_string());
                    starts += 1;
                    match (starts, replaced) {
                        (1, _) => domain_error("stale_view", "redraw pending"),
                        (2, true) => domain_error("stale_session", "document changed"),
                        (2, false) => json!({"ok":true,"result":{"capture_id":"1"}}),
                        _ => panic!("unexpected retry"),
                    }
                }
                "viewport_capture_inspect" => json!({"ok":true,"result":{"status":"ready"}}),
                other => panic!("unexpected operation {other}"),
            });
            assert_eq!(starts, 2);
            if replaced {
                assert_eq!(result["error"]["code"], "stale_session");
            } else {
                assert_eq!(result["result"]["status"], "ready");
            }
        }
    }

    #[test]
    fn registered_project_tools_route_without_implicit_project_access() {
        let listed = tools();
        let names: Vec<_> = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"project_list"));
        assert!(names.contains(&"project_connect"));
        let mut server = ready();
        let mut calls = Vec::new();
        let reply = server.handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"project_connect","arguments":{"project":"Disposable One"}}}).to_string().as_bytes(), |op, args| {
            calls.push((op.to_owned(), args.clone()));
            domain_error("approval_required", "native approval remains required")
        }).unwrap();
        assert_eq!(
            calls,
            vec![(
                "project_connect".into(),
                json!({"project":"Disposable One"})
            )]
        );
        assert_eq!(
            reply["result"]["structuredContent"]["error"]["code"],
            "approval_required"
        );
        assert!(!valid_arguments(
            "project_connect",
            &json!({"project":"Disposable One","locator":"/injected"})
        ));
    }

    fn request(server: &mut Server, method: &str, params: Value) -> Value {
        server
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
                    .to_string()
                    .as_bytes(),
                |_, _| panic!("unexpected bridge call"),
            )
            .unwrap()
    }

    pub(super) fn ready() -> Server {
        let mut server = Server::default();
        let response = request(
            &mut server,
            "initialize",
            json!({"protocolVersion":"2099-01-01","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
        );
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL);
        assert_eq!(response["result"]["capabilities"], json!({"tools":{}}));
        assert!(server
            .handle(
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                |_, _| unreachable!()
            )
            .is_none());
        assert_eq!(server.lifecycle, Lifecycle::Ready);
        server
    }

    #[test]
    fn framing_limits_truncation_utf8_and_parse_errors() {
        let mut input = Cursor::new(b"123\n4\n");
        assert_eq!(read_frame(&mut input, 4).unwrap().unwrap(), b"123");
        assert_eq!(read_frame(&mut input, 4).unwrap().unwrap(), b"4");
        assert!(read_frame(&mut input, 4).unwrap().is_none());
        for input in [&b"1234\n"[..], b"123", b"\xff"] {
            assert!(read_frame(&mut Cursor::new(input), 4).is_err());
        }
        let mut server = Server::default();
        for input in [&b"\xff"[..], b"{", b""] {
            assert_eq!(
                server.handle(input, |_, _| unreachable!()).unwrap()["error"]["code"],
                -32700
            );
        }
        for input in [
            &b"[]"[..],
            b"null",
            br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            br#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
        ] {
            assert_eq!(
                server.handle(input, |_, _| unreachable!()).unwrap()["error"]["code"],
                -32600
            );
        }
        let mut server = ready();
        let mut dispatches = 0;
        for input in [
            &br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"behavior_runtime_step","arguments":{"expected_session_token":"session","expected_revision":"0","expected_run_id":"1:2:3","expected_tick":"0","expected_map_identity":"0000000000000000000000000000000000000000000000000000000000000000","expected_input_epoch":"1","input_frame":{"fire":{"type":"axis1d","value":0},"fire":{"type":"axis1d","value":1}}}}}"#[..],
            &br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"behavior_runtime_step","arguments":{"expected_session_token":"session","expected_revision":"0","expected_run_id":"1:2:3","expected_tick":"0","expected_map_identity":"0000000000000000000000000000000000000000000000000000000000000000","expected_input_epoch":"1","input_frame":{"fire":{"type":"axis1d","value":0,"value":1}}}}}"#[..],
        ] {
            assert_eq!(server.handle(input, |_, _| {
                dispatches += 1;
                json!({"ok":true,"result":{}})
            }).unwrap()["error"]["code"], -32700);
        }
        assert_eq!(
            dispatches, 0,
            "duplicate keys must reject before normalization/dispatch"
        );
        let opaque = "return {update=function(o) return o end} -- {\"key\":1,\"key\":2}";
        let arguments = json!({"expected_session_token":"session","expected_revision":"0","object_id":"object","name":opaque});
        let request = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"scene_rename","arguments":arguments}});
        let response = server
            .handle(&serde_json::to_vec(&request).unwrap(), |name, actual| {
                dispatches += 1;
                assert_eq!(name, "scene_rename");
                assert_eq!(
                    actual, &arguments,
                    "Lua-looking string contents stay opaque"
                );
                json!({"ok":true,"result":{}})
            })
            .unwrap();
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(dispatches, 1);
    }

    #[test]
    fn lifecycle_negotiates_and_requires_initialized() {
        let mut server = Server::default();
        assert_eq!(
            request(&mut server, "tools/list", json!({}))["error"]["code"],
            -32002
        );
        assert_eq!(request(&mut server, "ping", json!({}))["result"], json!({}));
        assert_eq!(
            request(&mut server, "initialize", json!({}))["error"]["code"],
            -32602
        );
        assert_eq!(server.lifecycle, Lifecycle::New);
        request(
            &mut server,
            "initialize",
            json!({"protocolVersion":PROTOCOL,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
        );
        assert_eq!(
            request(&mut server, "tools/list", json!({}))["error"]["code"],
            -32002
        );
        assert_eq!(
            request(&mut server, "initialize", json!({}))["error"]["code"],
            -32600
        );
        let mut server = ready();
        assert_eq!(
            request(&mut server, "unknown", json!({}))["error"]["code"],
            -32601
        );
        for method in [
            "notifications/cancelled",
            "notifications/unknown",
            "tools/call",
        ] {
            assert!(server
                .handle(
                    json!({"jsonrpc":"2.0","method":method,"params":{}})
                        .to_string()
                        .as_bytes(),
                    |_, _| panic!("notifications cannot mutate")
                )
                .is_none());
        }
    }

    #[test]
    fn malformed_capture_image_is_error_not_metadata_success() {
        for data in [
            json!("not base64!"),
            json!("cG5n"),
            json!("A".repeat(54001)),
            json!(null),
            json!(42),
        ] {
            let result = tool_result(
                json!({"ok":true,"result":{"status":"ready","width":1,"height":1,"mime_type":"image/png","image_base64":data}}),
            );
            assert_eq!(result["isError"], true);
            assert_eq!(
                result["structuredContent"]["error"]["code"],
                "invalid_capture_image"
            );
            assert_eq!(result["content"].as_array().unwrap().len(), 1);
        }
    }

    #[test]
    fn project_start_accepts_only_an_action_and_refuses_fixed_attachments() {
        let name = project_start::NAME;
        assert!(valid_arguments(name, &json!({"action":"open"})));
        assert!(valid_arguments(name, &json!({"action":"status"})));
        for arguments in [
            json!({}),
            json!({"action":"create"}),
            json!({"action":"open","name":"Night Garden"}),
            json!({"action":"open","template":"basic_3d"}),
            json!({"action":"open","path":"/tmp"}),
            json!({"action":"open","connection":{"project_id":"p","epoch":"a".repeat(64)}}),
        ] {
            assert!(!valid_arguments(name, &arguments));
        }
        let mut adapter = Adapter::default();
        let result = adapter.call(name, &json!({"action":"open"}));
        assert_eq!(result["error"]["code"], "locator_mode");
        assert!(!adapter.attempted);

        #[cfg(any(target_os = "linux", windows))]
        {
            adapter.discovery = Some(std::env::temp_dir());
            let result = adapter.call(name, &json!({"action":"status"}));
            assert_eq!(result["result"]["state"], "none");
            assert!(!adapter.attempted);
        }
    }

    #[test]
    fn viewport_image_uses_mcp_image_content_without_text_duplication() {
        use base64::Engine as _;
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[1, 2, 3])
                .unwrap();
        }
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let result = tool_result(
            json!({"ok":true,"result":{"status":"ready","capture_id":"2","revision":"9","width":1,"height":1,"mime_type":"image/png","image_base64":data}}),
        );
        assert_eq!(result["content"][0]["type"], "image");
        assert_eq!(result["content"][0]["mimeType"], "image/png");
        assert_eq!(result["content"][0]["data"], data);
        assert!(result["structuredContent"]["result"]
            .get("image_base64")
            .is_none());
        assert_eq!(result["structuredContent"]["result"]["revision"], "9");
        let pending =
            tool_result(json!({"ok":true,"result":{"status":"pending","capture_id":"2"}}));
        assert_eq!(pending["content"].as_array().unwrap().len(), 1);
        assert_eq!(pending["content"][0]["type"], "text");
    }

    #[test]
    fn duplicate_accepts_exact_v23_selection_only() {
        let args = json!({"expected_session_token":"s","expected_revision":"0","object_ids":["rig","camera"]});
        assert!(valid_arguments("scene_duplicate", &args));
        assert!(!tool_catalog::advertised("scene_duplicate"));
        let definition = tool_definition("scene_duplicate").unwrap();
        assert_eq!(
            definition["inputSchema"]["properties"]["object_ids"]["uniqueItems"],
            true
        );
        let mut invalid = args.clone();
        invalid["object_ids"] = json!(["rig", "rig"]);
        assert!(!valid_arguments("scene_duplicate", &invalid));
        let mut invalid = args;
        invalid["object_id"] = json!("rig");
        assert!(!valid_arguments("scene_duplicate", &invalid));
        assert!(!valid_arguments(
            "scene_duplicate",
            &json!({"expected_session_token":"s","expected_revision":"0",
            "object_id":"rig","new_object_id":"copy","name":"Copy"})
        ));
    }

    #[test]
    fn texture_uses_is_read_only_and_requires_exact_continuation_guards() {
        let first = json!({"usage_asset_id":"panel"});
        assert!(valid_arguments("asset_inspect", &first));
        assert!(valid_arguments(
            "asset_inspect",
            &json!({"material_offset":"16"})
        ));
        assert!(!valid_arguments(
            "asset_inspect",
            &json!({"material_offset":16})
        ));
        assert!(!valid_arguments(
            "asset_inspect",
            &json!({"usage_asset_id":"panel","offset":"16"})
        ));
        assert!(!valid_arguments(
            "asset_inspect",
            &json!({"usage_asset_id":"panel","model_offset":"16"})
        ));
        let next = json!({"usage_asset_id":"panel","offset":"16",
            "expected_session_token":"s","expected_revision":"1","expected_asset_revision":"2"});
        assert!(valid_arguments("asset_inspect", &next));
        let list = listed(false);
        let tool = list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "asset_inspect")
            .unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(
            tool["inputSchema"]["properties"]["expected_asset_revision"]["type"],
            "string"
        );
    }

    #[test]
    fn asset_entry_lookup_is_discoverable_by_exact_id_without_edit_guards() {
        let mut server = ready();
        let tool = "asset_entry_inspect";
        let mut calls = Vec::new();
        let mut bridge = |name: &str, arguments: &Value| {
            calls.push((name.to_owned(), arguments.clone()));
            json!({"ok":true,"result":{"asset":{"id":"hud-hearts"}}})
        };
        let catalog = tool_catalog::handle(&mut server, &json!({"action":"list"}), &mut bridge);
        assert!(catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == tool));
        let advertised = listed(false);
        let advertised = advertised["tools"].as_array().unwrap();
        assert!(!advertised.iter().any(|entry| entry["name"] == tool));
        assert!(advertised
            .iter()
            .any(|entry| entry["name"] == "asset_inspect"
                && entry["description"].as_str().unwrap().contains(tool)));
        let description = tool_catalog::handle(
            &mut server,
            &json!({"action":"describe","name":tool}),
            &mut bridge,
        );
        assert_eq!(description["result"]["annotations"]["readOnlyHint"], true);
        assert_eq!(
            description["result"]["inputSchema"]["required"],
            json!(["asset_id"])
        );
        assert_eq!(
            description["result"]["inputSchema"]["properties"]["kind"]["enum"],
            json!(["material", "model", "model_clip"])
        );
        let call = |arguments| json!({"action":"call","name":tool,"arguments":arguments});
        let model_clip_id = format!("glb-clip-{}", "a".repeat(64));
        for arguments in [
            json!({}),
            json!({"asset_id":""}),
            json!({"asset_id":"Assets/Heart Strip.png"}),
            json!({"asset_id":123}),
            json!({"asset_id":"hud-hearts","offset":"16"}),
            json!({"asset_id":"material-red","kind":"prefab"}),
            json!({"asset_id":"material-red","kind":null}),
            json!({"asset_id":"Assets/Walker.glb","kind":"model_clip"}),
            json!({"asset_id":model_clip_id,"kind":"model_clip","name":"WalkBack"}),
        ] {
            let reply = tool_catalog::handle(&mut server, &call(arguments), &mut bridge);
            assert_eq!(reply["error"]["code"], "invalid_arguments");
        }
        let id = json!({"asset_id":"hud-hearts"});
        let reply = tool_catalog::handle(&mut server, &call(id.clone()), &mut bridge);
        assert_eq!(reply["result"]["asset"]["id"], "hud-hearts");
        let material = json!({"asset_id":"material-red","kind":"material"});
        let reply = tool_catalog::handle(&mut server, &call(material.clone()), &mut bridge);
        assert_eq!(reply["ok"], true);
        let model = json!({"asset_id":"lod-rock","kind":"model"});
        let reply = tool_catalog::handle(&mut server, &call(model.clone()), &mut bridge);
        assert_eq!(reply["ok"], true);
        let model_clip = json!({"asset_id":model_clip_id,"kind":"model_clip"});
        let reply = tool_catalog::handle(&mut server, &call(model_clip.clone()), &mut bridge);
        assert_eq!(reply["ok"], true);
        assert_eq!(
            calls,
            vec![
                (tool.to_owned(), id),
                (tool.to_owned(), material),
                (tool.to_owned(), model),
                (tool.to_owned(), model_clip)
            ]
        );
    }

    #[test]
    fn editor_profiler_inspect_is_an_additional_read_with_empty_arguments() {
        let mut server = ready();
        let wrapper = |arguments| json!({"name":"rot_tools","arguments":arguments});
        let search = request(
            &mut server,
            "tools/call",
            wrapper(json!({"action":"list","arguments":{"query":"profiler frame"}})),
        );
        let tools = search["result"]["structuredContent"]["result"]["tools"]
            .as_array()
            .unwrap();
        assert_eq!(tools[0]["name"], EDITOR_PROFILER_INSPECT);
        assert_eq!(tools[0]["advertised"], false);

        let description = request(
            &mut server,
            "tools/call",
            wrapper(json!({"action":"describe","name":EDITOR_PROFILER_INSPECT})),
        );
        let definition = &description["result"]["structuredContent"]["result"];
        assert_eq!(definition["inputSchema"]["required"], json!([]));
        assert_eq!(
            definition["inputSchema"]["properties"]["memory_rows"]["maximum"],
            100
        );
        assert_eq!(
            definition["annotations"],
            json!({"readOnlyHint":true,"openWorldHint":false})
        );
        assert!(valid_arguments(
            EDITOR_PROFILER_INSPECT,
            &json!({"memory_rows":20})
        ));
        assert!(!listed(false)["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == EDITOR_PROFILER_INSPECT));

        let call = |arguments| {
            wrapper(json!({"action":"call","name":EDITOR_PROFILER_INSPECT,"arguments":arguments}))
        };
        for arguments in [
            Value::Null,
            json!([]),
            json!({"frame_id":"17"}),
            json!({"recording":true}),
            json!({"expected_session_token":"scene","expected_revision":"7"}),
            json!({"connection":{}}),
            json!({"memory_rows":0}),
            json!({"memory_rows":"5"}),
            json!({"memory_rows":101}),
        ] {
            let reply = request(&mut server, "tools/call", call(arguments));
            assert_eq!(
                reply["result"]["structuredContent"]["error"]["code"],
                "invalid_arguments"
            );
        }

        let inspected = json!({"ok":true,"result":{
            "session_token":"scene","revision":"7","recording":false,"frame_count":5,
            "frame":{"id":"17","selection":"pinned",
                "tracks":[{"label":"Present Interval","unit":"ms","value":4.25}],
                "gpu_scene_state":"Pending","resident_sample_age_ms":null
            }
        }});
        let mut calls = 0;
        let response = server
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":call(json!({}))})
                    .to_string()
                    .as_bytes(),
                |operation, arguments| {
                    calls += 1;
                    assert_eq!(operation, EDITOR_PROFILER_INSPECT);
                    assert_eq!(*arguments, json!({}));
                    inspected.clone()
                },
            )
            .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(response["result"]["structuredContent"], inspected);
    }

    #[test]
    fn scene_inspect_search_continuation_requires_both_scene_guards() {
        assert!(valid_arguments("scene_inspect", &json!({"offset":"16"})));
        assert!(valid_arguments("scene_inspect", &json!({"search":"Étage"})));
        assert!(!valid_arguments(
            "scene_inspect",
            &json!({"search":"Étage","offset":"16"})
        ));
        assert!(!valid_arguments(
            "scene_inspect",
            &json!({"search":"Étage","expected_revision":"0"})
        ));
        assert!(valid_arguments(
            "scene_inspect",
            &json!({"search":"Étage","offset":"16","expected_revision":"0","expected_session_token":"s"})
        ));
        let list = listed(false);
        let tool = list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "scene_inspect")
            .unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(
            tool["inputSchema"]["properties"]["search"]["type"],
            "string"
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["expected_session_token"]["type"],
            "string"
        );
    }

    #[test]
    fn screen_color_inspect_is_a_targeted_scene_read() {
        assert!(valid_arguments(
            "scene_inspect",
            &json!({"screen_color":true})
        ));
        assert!(!valid_arguments(
            "scene_inspect",
            &json!({"screen_color":false})
        ));
        assert!(!valid_arguments(
            "scene_inspect",
            &json!({"screen_color":true,"offset":"0"}),
        ));
        let tool = tool_definition("scene_inspect").unwrap();
        assert_eq!(
            tool["inputSchema"]["properties"]["screen_color"]["const"],
            true
        );
    }

    #[test]
    fn project_audio_edit_checks_the_low_pass_action() {
        let request = |edit: Value| {
            json!({
                "expected_session_token":"token", "expected_revision":"3",
                "expected_audio_fingerprint":"a".repeat(64), "edit":edit,
            })
        };
        for good in [
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":20}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":20000}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":null}),
            json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":300}),
            json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":null}),
        ] {
            assert!(
                valid_arguments("project_audio_edit", &request(good.clone())),
                "{good}"
            );
        }
        for good in [
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":0}),
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":1}),
            json!({"action":"set_echo", "bus_id":"sfx", "amount":0}),
            json!({"action":"set_echo", "bus_id":"sfx", "amount":0.5}),
        ] {
            assert!(
                valid_arguments("project_audio_edit", &request(good.clone())),
                "{good}"
            );
        }
        for bad in [
            json!({"action":"set_reverb", "bus_id":"sfx"}),
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":1.5}),
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":null}),
            json!({"action":"set_echo", "bus_id":"sfx"}),
            json!({"action":"set_echo", "bus_id":"sfx", "amount":1.5}),
            json!({"action":"set_echo", "bus_id":"sfx", "amount":0.5, "seconds":0.2}),
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":0.5, "cutoff_hz":400}),
            json!({"action":"set_low_pass", "bus_id":"music"}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":19}),
            json!({"action":"set_high_pass", "bus_id":"music"}),
            json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":20001}),
            json!({"action":"set_high_pass", "bus_id":"music", "amount":0.5}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":20001}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":"low"}),
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":400, "volume":1}),
            json!({"action":"set_filter", "bus_id":"music", "cutoff_hz":400}),
        ] {
            assert!(
                !valid_arguments("project_audio_edit", &request(bad.clone())),
                "{bad}"
            );
        }
    }

    #[test]
    fn project_audio_edit_checks_the_tuning_eq_and_compressor_actions() {
        let request = |edit: Value| {
            json!({
                "expected_session_token":"token", "expected_revision":"3",
                "expected_audio_fingerprint":"a".repeat(64), "edit":edit,
            })
        };
        for good in [
            json!({"action":"set_reverb", "bus_id":"sfx", "size":0.8}),
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":0.4, "size":0, "damping":1}),
            json!({"action":"set_echo", "bus_id":"sfx", "time_ms":20}),
            json!({"action":"set_echo", "bus_id":"sfx", "time_ms":1000, "feedback_db":-1}),
            json!({"action":"set_echo", "bus_id":"sfx", "feedback_db":-40}),
            json!({"action":"set_eq", "bus_id":"master", "eq":null}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"low_db":-24, "mid_octaves":0.1, "high_hz":20000}}),
            json!({"action":"set_compressor", "bus_id":"master", "compressor":null}),
            json!({"action":"set_compressor", "bus_id":"master",
                "compressor":{"threshold_db":-60, "ratio":20, "attack_ms":0.1, "release_ms":5000, "makeup_db":24}}),
        ] {
            assert!(
                valid_arguments("project_audio_edit", &request(good.clone())),
                "{good}"
            );
        }
        for good in [
            json!({"action":"set_duck", "bus_id":"music", "duck":null}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"listen_to":"voice"}}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"listen_to":"voice",
                "threshold_db":-60, "amount_db":40, "attack_ms":1, "release_ms":10000}}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"amount_db":6}}),
            json!({"action":"capture_snapshot", "name":"Calm"}),
            json!({"action":"capture_snapshot", "name":"Calm", "effects":true}),
            json!({"action":"capture_snapshot", "name":"Calm", "effects":false}),
            json!({"action":"apply_snapshot", "name":"Calm"}),
            json!({"action":"remove_snapshot", "name":"Calm"}),
            json!({"action":"rename_snapshot", "name":"Calm", "new_name":"Quiet"}),
        ] {
            assert!(
                valid_arguments("project_audio_edit", &request(good.clone())),
                "{good}"
            );
        }
        for bad in [
            json!({"action":"set_duck", "bus_id":"music"}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"listen_to":"Voice Bus"}}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"amount_db":41}}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"ratio":2}}),
            json!({"action":"capture_snapshot"}),
            json!({"action":"capture_snapshot", "name":" "}),
            json!({"action":"capture_snapshot", "effects":true}),
            json!({"action":"capture_snapshot", "name":"Calm", "effects":null}),
            json!({"action":"capture_snapshot", "name":"Calm", "effects":"all"}),
            json!({"action":"apply_snapshot", "name":"Calm", "effects":true}),
            json!({"action":"rename_snapshot", "name":"Calm", "effects":true}),
            json!({"action":"apply_snapshot", "name":"Calm", "bus_id":"music"}),
            json!({"action":"rename_snapshot", "name":"Calm"}),
            json!({"action":"set_snapshot", "name":"Calm"}),
            json!({"action":"set_reverb", "bus_id":"sfx", "size":1.5}),
            json!({"action":"set_reverb", "bus_id":"sfx", "damping":null}),
            json!({"action":"set_echo", "bus_id":"sfx", "time_ms":10}),
            json!({"action":"set_echo", "bus_id":"sfx", "feedback_db":0}),
            json!({"action":"set_echo", "bus_id":"sfx", "time_ms":"long"}),
            json!({"action":"set_eq", "bus_id":"music"}),
            json!({"action":"set_eq", "bus_id":"music", "eq":3}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"low_db":30}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"mid_octaves":0}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"bass":3}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{}, "amount":1}),
            json!({"action":"set_compressor", "bus_id":"music", "compressor":{"ratio":0.5}}),
            json!({"action":"set_compressor", "bus_id":"music", "compressor":{"knee":1}}),
            json!({"action":"set_compressor", "bus_id":"music", "eq":null}),
        ] {
            assert!(
                !valid_arguments("project_audio_edit", &request(bad.clone())),
                "{bad}"
            );
        }
    }

    #[test]
    fn asset_settings_and_uses_are_additional_commands_with_checked_arguments() {
        let all = tool_definitions();
        for name in [
            "asset_texture_settings",
            "asset_import_scale",
            "asset_find_uses",
        ] {
            assert!(!tool_catalog::advertised(name), "{name}");
            assert!(all.iter().any(|tool| tool["name"] == name), "{name}");
        }
        let guards = json!({"expected_session_token": "t", "expected_revision": "1"});
        let with = |extra: Value| {
            let mut args = guards.clone();
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            args
        };
        let pixel =
            with(json!({"expected_asset_revision": "2", "asset_id": "a", "filter": "pixel"}));
        assert!(valid_arguments("asset_texture_settings", &pixel));
        assert!(valid_arguments(
            "asset_texture_settings",
            &with(
                json!({"expected_asset_revision": "2", "asset_id": "a", "max_size": 64, "edges": "clamp"})
            )
        ));
        assert!(valid_arguments(
            "asset_texture_settings",
            &with(json!({"expected_asset_revision": "2", "asset_id": "a", "compression": "none"}))
        ));
        for good in [
            json!({"expected_asset_revision": "2", "asset_ids": ["a", "b"], "max_size": 512}),
            json!({"expected_asset_revision": "2", "asset_ids": ["a"], "labels": []}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "add_labels": ["b"], "remove_labels": ["c"]}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_compression": "flac", "sound_quality": "high", "sound_load_type": "streaming"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_tempo": 93.5, "sound_beats_in_bar": 3, "sound_first_beat": 0.25}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_tempo": null}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "address": "enemies/ogre"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "address": ""}),
        ] {
            assert!(
                valid_arguments("asset_texture_settings", &with(good.clone())),
                "{good}"
            );
        }
        for bad in [
            json!({"expected_asset_revision": "2", "asset_id": "a", "max_size": 100}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "filter": "nearest"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "edges": "mirror"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "compression": "bc7"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "compression": true}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "texture_filter": "pixel"}),
            json!({"asset_id": "a", "filter": "pixel"}),
            json!({"expected_asset_revision": "2", "max_size": 32}),
            json!({"expected_asset_revision": "2", "asset_ids": [], "max_size": 32}),
            json!({"expected_asset_revision": "2", "asset_ids": vec!["a"; 201], "max_size": 32}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "asset_ids": ["b"], "max_size": 32}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "labels": "enemy"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "labels": [" "]}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "labels": [], "add_labels": ["b"]}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_quality": "best"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "address": null}),
            json!({"expected_asset_revision": "2", "asset_ids": ["a", "b"], "address": "ogre"}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_tempo": 5}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_beats_in_bar": 0}),
            json!({"expected_asset_revision": "2", "asset_id": "a", "sound_first_beat": -1}),
        ] {
            assert!(
                !valid_arguments("asset_texture_settings", &with(bad.clone())),
                "{bad}"
            );
        }
        assert!(valid_arguments(
            "asset_import_scale",
            &with(json!({"asset_id": "m", "import_scale": 0.01}))
        ));
        for scale in [json!(0), json!(20000), json!("1")] {
            assert!(!valid_arguments(
                "asset_import_scale",
                &with(json!({"asset_id": "m", "import_scale": scale}))
            ));
        }
        for lods in [json!([0.5, 0.25]), json!([])] {
            assert!(valid_arguments(
                "asset_import_scale",
                &with(json!({"asset_id": "m", "lods": lods}))
            ));
        }
        for from in [json!(["runner"]), json!([])] {
            assert!(valid_arguments(
                "asset_import_scale",
                &with(json!({"asset_id": "m", "retarget_from": from}))
            ));
        }
        for humanoid in [
            json!(null),
            json!({}),
            json!({"left_hand": "Armature/hand_l", "neck": null, "left_index_proximal": ""}),
        ] {
            assert!(valid_arguments(
                "asset_import_scale",
                &with(json!({"asset_id": "m", "humanoid": humanoid}))
            ));
        }
        for bad in [json!([]), json!("hips"), json!({"left_hand": 1})] {
            assert!(!valid_arguments(
                "asset_import_scale",
                &with(json!({"asset_id": "m", "humanoid": bad}))
            ));
        }
        for bad in [
            json!({"asset_id": "m"}),
            json!({"asset_id": "m", "lods": [1.0]}),
            json!({"asset_id": "m", "lods": [0.5, 0.4, 0.3, 0.2]}),
            json!({"asset_id": "m", "lods": 0.5}),
            json!({"asset_id": "m", "retarget_from": "runner"}),
            json!({"asset_id": "m", "retarget_from": [""]}),
            json!({"asset_id": "m", "retarget_from": [1]}),
            json!({"asset_id": "m", "retarget_from": vec!["a"; 9]}),
        ] {
            assert!(
                !valid_arguments("asset_import_scale", &with(bad.clone())),
                "{bad}"
            );
        }
        assert!(valid_arguments(
            "asset_find_uses",
            &json!({"asset_id": "a"})
        ));
        assert!(!valid_arguments(
            "asset_find_uses",
            &json!({"asset_id": ""})
        ));
        assert!(!valid_arguments(
            "asset_find_uses",
            &with(json!({"asset_id": "a"}))
        ));
    }

    #[test]
    fn terrain_sculpt_is_an_additional_command_with_checked_arguments() {
        assert!(!tool_catalog::advertised("terrain_sculpt"));
        let all = tool_definitions();
        let tool = all
            .iter()
            .find(|tool| tool["name"] == "terrain_sculpt")
            .expect("terrain_sculpt is defined");
        let schema = &tool["inputSchema"];
        assert_eq!(
            schema["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "asset_id",
                "mode"
            ])
        );
        assert_eq!(schema["additionalProperties"], false);
        let good = json!({
            "expected_session_token":"token", "expected_revision":"3",
            "expected_asset_revision":"7", "asset_id":"hills", "mode":"raise",
            "center":[4, -2.5], "radius":6, "strength":2,
        });
        assert!(valid_arguments("terrain_sculpt", &good));
        let mut flat = good.clone();
        flat["mode"] = json!("flatten");
        flat["strength"] = json!(0.5);
        assert!(
            !valid_arguments("terrain_sculpt", &flat),
            "flatten needs a height"
        );
        flat["height"] = json!(3);
        assert!(valid_arguments("terrain_sculpt", &flat));
        for (key, value) in [
            ("mode", json!("dig")),
            ("center", json!([1])),
            ("center", json!([1, "2"])),
            ("center", json!([1, 20000])),
            ("radius", json!(0)),
            ("strength", json!(0)),
            ("strength", json!(-1)),
            ("height", json!(-1)),
            ("asset_id", json!("")),
            ("expected_asset_revision", json!(7)),
            ("image", json!("Assets/Hills.png")),
        ] {
            let mut bad = good.clone();
            bad[key] = value.clone();
            assert!(!valid_arguments("terrain_sculpt", &bad), "{key}: {value}");
        }
        let mut strong = flat.clone();
        strong["strength"] = json!(1.5);
        assert!(!valid_arguments("terrain_sculpt", &strong));
        let mut paint = good.clone();
        paint["mode"] = json!("paint");
        paint["layer"] = json!(2);
        paint["strength"] = json!(0.5);
        assert!(valid_arguments("terrain_sculpt", &paint));
        for (key, value) in [
            ("layer", json!(4)),
            ("strength", json!(2)),
            ("mode", json!("raise")),
        ] {
            let mut bad = paint.clone();
            bad[key] = value.clone();
            assert!(!valid_arguments("terrain_sculpt", &bad), "{key}: {value}");
        }
        for mode in ["hole", "fill_hole"] {
            let mut hole = good.clone();
            hole["mode"] = json!(mode);
            assert!(valid_arguments("terrain_sculpt", &hole), "{mode}");
            hole["layer"] = json!(1);
            assert!(!valid_arguments("terrain_sculpt", &hole), "{mode}");
        }
        paint.as_object_mut().unwrap().remove("layer");
        assert!(
            valid_arguments("terrain_sculpt", &paint),
            "layer defaults to the base"
        );
        let mut missing = good.clone();
        missing.as_object_mut().unwrap().remove("radius");
        assert!(!valid_arguments("terrain_sculpt", &missing));
        // stamps replace center with a stroke of 1 to 256 centres.
        let mut stroke = good.clone();
        stroke.as_object_mut().unwrap().remove("center");
        assert!(
            !valid_arguments("terrain_sculpt", &stroke),
            "needs a centre"
        );
        stroke["stamps"] = json!([[0, 0], [1.5, -2]]);
        assert!(valid_arguments("terrain_sculpt", &stroke));
        stroke["stamps"] = json!(vec![json!([0, 0]); 256]);
        assert!(valid_arguments("terrain_sculpt", &stroke));
        for stamps in [
            json!([]),
            json!(vec![json!([0, 0]); 257]),
            json!([[0, 0], [1]]),
            json!([[0, 20000]]),
            json!([0, 0]),
        ] {
            stroke["stamps"] = stamps.clone();
            assert!(!valid_arguments("terrain_sculpt", &stroke), "{stamps}");
        }
        stroke["stamps"] = json!([[0, 0]]);
        stroke["center"] = json!([0, 0]);
        assert!(
            !valid_arguments("terrain_sculpt", &stroke),
            "center and stamps together"
        );
    }

    #[test]
    fn terrain_create_is_an_additional_command_with_checked_arguments() {
        assert!(!tool_catalog::advertised("terrain_create"));
        let all = tool_definitions();
        let tool = all
            .iter()
            .find(|tool| tool["name"] == "terrain_create")
            .expect("terrain_create is defined");
        let schema = &tool["inputSchema"];
        assert_eq!(
            schema["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision"
            ])
        );
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["columns"]["maximum"], 513);
        assert_eq!(schema["properties"]["size"]["minItems"], 2);
        assert_eq!(schema["properties"]["height"]["maximum"], 10000);

        let good = json!({
            "expected_session_token":"token", "expected_revision":"3",
            "expected_asset_revision":"7", "image":"Assets/Hills.png",
        });
        assert!(valid_arguments("terrain_create", &good));
        let mut full = good.clone();
        full["size"] = json!([128, 64.5]);
        full["height"] = json!(20);
        full["columns"] = json!(513);
        full["rows"] = json!(2);
        assert!(valid_arguments("terrain_create", &full));
        for (key, value) in [
            ("image", json!("")),
            ("image", json!(7)),
            ("expected_asset_revision", json!(7)),
            ("expected_revision", json!("03")),
            ("size", json!([64])),
            ("size", json!([64, 0])),
            ("size", json!([64, 64, 64])),
            ("height", json!(10001)),
            ("height", json!("8")),
            ("columns", json!(1)),
            ("columns", json!(4.5)),
            ("rows", json!(514)),
            ("asset_id", json!("hills")),
        ] {
            let mut bad = full.clone();
            bad[key] = value.clone();
            assert!(!valid_arguments("terrain_create", &bad), "{key}: {value}");
        }
        // Without an image the terrain is flat.
        let mut flat = full.clone();
        flat.as_object_mut().unwrap().remove("image");
        assert!(valid_arguments("terrain_create", &flat));
        let mut missing = good.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove("expected_asset_revision");
        assert!(!valid_arguments("terrain_create", &missing));
    }

    #[test]
    fn play_tool_descriptions_say_the_call_order() {
        let mut server = ready();
        let listed = request(&mut server, "tools/list", json!({}));
        let described = |name: &str| {
            listed["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap()["description"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        // Reset comes first and its run_id pins the rest.
        let reset = described("behavior_runtime_reset");
        assert!(
            reset.contains("first") && reset.contains("run_id"),
            "{reset}"
        );
        for name in ["behavior_runtime_play", "behavior_runtime_step"] {
            let text = described(name);
            assert!(text.contains("after Reset"), "{name}: {text}");
        }
    }

    #[test]
    fn catalogs_offer_project_discovery_only_to_clients_that_can_choose_an_editor() {
        let names_contain = |result: &Value, name: &str| {
            result["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == name)
        };
        for bound_to_editor in [false, true] {
            let mut server = Server {
                bound_to_editor,
                ..Server::default()
            };
            let init = request(
                &mut server,
                "initialize",
                json!({"protocolVersion":PROTOCOL,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
            );
            let instructions = init["result"]["instructions"].as_str().unwrap();
            assert_eq!(instructions.contains(BOUND_INSTRUCTIONS), bound_to_editor);
            assert_eq!(instructions.contains("scene_save"), cfg!(unix));
            assert_eq!(
                instructions.contains("scene_persistence_inspect"),
                cfg!(unix)
            );
            if !cfg!(unix) {
                assert!(instructions.contains("File → Save"));
            }
            assert_eq!(
                instructions.contains(DISCOVERY_INSTRUCTIONS),
                !bound_to_editor
            );
            assert!(server
                .handle(
                    br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                    |_, _| unreachable!(),
                )
                .is_none());
            let root = request(&mut server, "tools/list", json!({}));
            assert!(root.to_string().len() < 15_000);
            let root = &root["result"];
            assert_eq!(
                root["tools"].as_array().unwrap().len(),
                DIRECT_TOOL_COUNT - if bound_to_editor { 3 } else { 0 }
            );
            assert!(names_contain(root, "scene_inspect"));
            for name in ["project_list", "project_connect", "project_disconnect"] {
                assert_eq!(names_contain(root, name), !bound_to_editor, "{name}");
            }
            let mut catalog = |arguments| {
                request(
                    &mut server,
                    "tools/call",
                    json!({"name":"rot_tools","arguments":arguments}),
                )["result"]["structuredContent"]["result"]
                    .clone()
            };
            let extras = catalog(json!({"action":"list"}));
            let new_project = !bound_to_editor && cfg!(any(target_os = "linux", windows));
            assert_eq!(names_contain(&extras, project_start::NAME), new_project);
            assert!(names_contain(&extras, "play_check_refresh_request"));
            assert!(extras["topics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| { item["name"] == "topic:authoring_guides" }));
            for (name, expected) in [
                ("project_list", !bound_to_editor),
                ("project_connect", !bound_to_editor),
                ("project_disconnect", !bound_to_editor),
                (project_start::NAME, new_project),
            ] {
                let matches = catalog(json!({"action":"list","arguments":{"query":name}}));
                assert_eq!(names_contain(&matches, name), expected, "{name}");
            }
        }
    }

    #[test]
    fn scene_wind_is_in_the_full_schema_and_not_the_tool_list() {
        let mut server = ready();
        let listed = request(&mut server, "tools/list", json!({}));
        // scene_display_set is found through rot_tools; nothing about wind
        // is advertised.
        let advertised = listed.to_string();
        assert!(!advertised.contains("wind"));
        let full = tool_definition("scene_display_set").unwrap();
        assert!(full["inputSchema"]["properties"]["wind"].is_object());
        let call = |wind: Value| json!({"expected_session_token":"scene", "expected_revision":"0", "wind":wind});
        assert!(valid_arguments(
            "scene_display_set",
            &call(json!({"direction":90, "strength":0.3}))
        ));
        assert!(valid_arguments("scene_display_set", &call(Value::Null)));
        for bad in [json!({"strength":2}), json!({"gust":1}), json!("calm")] {
            assert!(!valid_arguments("scene_display_set", &call(bad)));
        }
    }

    #[test]
    fn tool_list_is_small_and_every_tool_is_described() {
        let mut server = ready();
        let listed = request(&mut server, "tools/list", json!({}));
        let bytes = listed.to_string().len();
        eprintln!("tools/list bytes={bytes}");
        assert!(bytes < 15_000, "tools/list is {bytes} bytes");
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), DIRECT_TOOL_COUNT);
        let component_edit = tools
            .iter()
            .find(|tool| tool["name"] == "scene_components_edit")
            .unwrap();
        let fields = &component_edit["inputSchema"]["properties"]["edits"]["items"]["properties"];
        assert_eq!(
            fields["component"],
            json!({"type":"object","required":["id","enabled","type"],
            "properties":{"id":{"type":"string"},"enabled":{"type":"boolean"},"type":{"type":"string"}}})
        );
        assert!(component_edit["description"]
            .as_str()
            .unwrap()
            .contains("arguments.operation"));
        let catalog = tools
            .iter()
            .find(|tool| tool["name"] == "rot_tools")
            .unwrap();
        assert!(catalog["description"]
            .as_str()
            .unwrap()
            .contains("Describe scene_components_edit with arguments.operation"));
        let all = tool_definitions();
        assert_eq!(all.len(), descriptions::DESCRIPTIONS.len());
        for &(name, summary) in descriptions::DESCRIPTIONS {
            assert!(!summary.is_empty(), "empty description for {name}");
            assert!(
                all.iter().any(|tool| tool["name"] == name),
                "stale description entry {name}"
            );
        }
        for tool in all {
            let name = tool["name"].as_str().unwrap();
            assert!(
                descriptions::DESCRIPTIONS
                    .iter()
                    .any(|(described, _)| *described == name),
                "missing description entry {name}"
            );
        }
        for tool in tools {
            let description = tool["description"].as_str().unwrap();
            assert!(
                !description.is_empty() && description.len() <= 200,
                "{}",
                tool["name"]
            );
            // Clients validate these shapes (Claude Code drops every tool
            // when one schema has "required": null).
            let schema = tool["inputSchema"].as_object().unwrap();
            assert_eq!(schema["type"], "object", "{}", tool["name"]);
            assert!(
                schema
                    .get("required")
                    .is_none_or(|r| r.as_array().is_some_and(|r| r.iter().all(Value::is_string))),
                "{}",
                tool["name"]
            );
            assert!(
                schema.get("properties").is_none_or(Value::is_object),
                "{}",
                tool["name"]
            );
        }

        let create = tools
            .iter()
            .find(|tool| tool["name"] == "scene_create")
            .unwrap();
        let description = create["description"].as_str().unwrap();
        assert!(description.contains("radius 0.5 and height 2 along +Y"));
        assert!(description.contains("parent_id makes transform parent-local"));
        assert!(create["inputSchema"]["properties"]["primitive"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("cylinder")));

        if cfg!(unix) {
            let save = tools
                .iter()
                .find(|tool| tool["name"] == "scene_save")
                .unwrap();
            let schema = &save["inputSchema"];
            assert_eq!(
                schema["required"],
                json!([
                    "expected_session_token",
                    "expected_revision",
                    "expected_persistence_token"
                ])
            );
            for field in schema["required"].as_array().unwrap() {
                assert_eq!(
                    schema["properties"][field.as_str().unwrap()]["type"],
                    "string"
                );
            }
            assert!(schema["properties"].get("filename").is_none());
        }

        let component_edit = tools
            .iter()
            .find(|tool| tool["name"] == "scene_components_edit")
            .unwrap();
        let schema = &component_edit["inputSchema"];
        let edit_fields = &schema["properties"]["edits"]["items"]["properties"];
        assert!(edit_fields["operation"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("fit_box_to_mesh")));
        assert!(edit_fields["operation"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("set_script_bool")));
        assert!(edit_fields["operation"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("set_script_vec3")));
        let values = edit_fields["value"]["anyOf"].as_array().unwrap();
        assert!(values
            .iter()
            .any(|value| value["type"] == json!(["string", "null"])));
        assert!(values
            .iter()
            .any(|value| value["items"]["type"] == "string"));
        assert!(values
            .iter()
            .filter_map(|value| value["anyOf"].as_array())
            .flatten()
            .any(|value| value["items"]["type"] == json!(["string", "null"])));
        assert_eq!(edit_fields["cells"]["items"]["items"]["type"], "integer");
        for field in ["fill", "flood"] {
            assert_eq!(edit_fields[field]["type"], "array");
            assert_eq!(edit_fields[field]["items"]["type"], "integer");
        }
        assert_eq!(edit_fields["rule_tile"]["type"], "string");
        assert_eq!(edit_fields["layer"]["type"], "string");
        for operation in [
            "aim_spot_at_object",
            "aim_directional_at_object",
            "set_layer",
        ] {
            assert!(edit_fields["operation"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(operation)));
        }
        assert_eq!(edit_fields["target_object_id"]["type"], "string");
        assert_eq!(edit_fields["renderer_component_id"]["type"], "string");
        let required = schema["required"].as_array().unwrap();
        assert_eq!(
            schema["properties"]["expected_session_token"]["type"],
            "string"
        );
        for guard in ["expected_revision", "expected_asset_revision"] {
            assert_eq!(
                schema["properties"][guard]["type"],
                json!(["string", "integer"])
            );
        }
        for guard in [
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
        ] {
            assert!(!required.contains(&json!(guard)));
        }
    }

    // Left-out scene guards come from the open scene; supplied ones are kept.
    #[test]
    fn edits_without_guards_apply_to_the_current_scene() {
        let mut server = ready();
        let mut seen = Vec::new();
        let edit = json!({"object_id":"cube","transform":{"translation":[1,2,3],"rotation":[0,0,0],"scale":[1,1,1]}});
        server.handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"scene_transform","arguments":edit}}).to_string().as_bytes(), |name, args| {
            seen.push((name.to_owned(), args.clone()));
            if name == "viewport_inspect" {
                json!({"ok":true,"result":{"session_token":"s:1","revision":"7","view_revision":"2"}})
            } else {
                json!({"ok":true,"result":{}})
            }
        });
        assert_eq!(seen[0].0, "viewport_inspect");
        assert_eq!(seen[1].1["expected_session_token"], "s:1");
        assert_eq!(seen[1].1["expected_revision"], "7");
        let mut guarded = edit.clone();
        guarded["expected_session_token"] = json!("old");
        guarded["expected_revision"] = json!("3");
        let mut calls = Vec::new();
        server.handle(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"scene_transform","arguments":guarded}}).to_string().as_bytes(), |name, args| {
            calls.push((name.to_owned(), args.clone()));
            json!({"ok":true,"result":{}})
        });
        assert_eq!(calls, vec![("scene_transform".to_owned(), guarded)]);
    }

    // The creator edits between the AI's read and its write: the edit, which
    // did not apply, is sent again against the current scene, once.
    #[test]
    fn edit_after_a_human_change_applies_to_the_current_scene() {
        let mut server = ready();
        let edit = json!({"object_id":"cube","transform":{"translation":[1,2,3],"rotation":[0,0,0],"scale":[1,1,1]}});
        let mut revisions = Vec::new();
        let mut current = 8u64;
        for id in 0..3 {
            let request = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"scene_transform","arguments":edit}});
            let reply = server
                .handle(request.to_string().as_bytes(), |name, args| {
                    if name == "viewport_inspect" {
                        return json!({"ok":true,"result":{"session_token":"s:1","revision":"7"}});
                    }
                    let sent = args["expected_revision"].as_str().unwrap().to_owned();
                    revisions.push(sent.clone());
                    if sent == current.to_string() {
                        // This edit lands, then the creator edits once more.
                        let after = current + 1;
                        current += 2;
                        json!({"ok":true,"result":{"revision":after.to_string()}})
                    } else {
                        json!({"ok":false,"error":{"code":"stale_revision","session_token":"s:1","revision":current.to_string()}})
                    }
                })
                .unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
        }
        assert_eq!(revisions, ["7", "8", "9", "10", "11", "12"]);
    }

    #[test]
    fn an_explicit_scene_guard_prevents_retargeting_on_retry() {
        let mut server = ready();
        let edit = json!({"expected_session_token":"original","object_id":"cube","transform":{"translation":[1,2,3],"rotation":[0,0,0],"scale":[1,1,1]}});
        let mut edits = 0;
        let result = server.call_tool("scene_transform", edit, &mut |name, args| {
            if name == "viewport_inspect" {
                return json!({"ok":true,"result":{"session_token":"replacement","revision":"7"}});
            }
            edits += 1;
            assert_eq!(args["expected_session_token"], "original");
            json!({"ok":false,"error":{"code":"stale_session","session_token":"replacement","revision":"7"}})
        });
        assert_eq!(result["error"]["code"], "stale_session");
        assert_eq!(edits, 1);
    }

    #[cfg(unix)]
    #[test]
    fn save_requires_explicit_guards_and_never_retargets() {
        let mut server = ready();
        let inspected = server.call_tool("scene_persistence_inspect", json!({}), &mut |name, args| {
            assert_eq!(name, "scene_persistence_inspect");
            assert_eq!(args, &json!({}));
            json!({"ok":true,"result":{"session_token":"original","revision":"7","persistence_token":"p"}})
        });
        let inspected = &inspected["result"];
        let save = json!({
            "expected_session_token": inspected["session_token"],
            "expected_revision": inspected["revision"],
            "expected_persistence_token": inspected["persistence_token"],
        });
        for field in save.as_object().unwrap().keys() {
            let mut partial = save.clone();
            partial.as_object_mut().unwrap().remove(field);
            let result = server.call_tool("scene_save", partial, &mut |_, _| {
                panic!("a save without all guards must stay local");
            });
            assert_eq!(result["error"]["code"], "invalid_arguments", "{field}");
        }

        let cached = server.scene_guards.clone();
        for (code, active_session, active_revision) in [
            ("stale_session", "replacement", "7"),
            ("stale_revision", "original", "8"),
            ("ai_paused", "original", "7"),
            ("bridge_unavailable", "original", "7"),
        ] {
            let mut calls = 0;
            let result = server.call_tool("scene_save", save.clone(), &mut |name, args| {
                calls += 1;
                assert_eq!(name, "scene_save");
                assert_eq!(args, &save);
                json!({"ok":false,"error":{
                    "code":code,"session_token":active_session,"revision":active_revision
                }})
            });
            assert_eq!(calls, 1, "{code}");
            assert_eq!(result["error"]["code"], code);
            assert_eq!(server.scene_guards, cached);
        }
    }

    #[test]
    fn screen_color_write_only_retries_when_the_caller_requests_it() {
        let mut server = ready();
        let candidate = json!({
            "expected_session_token":"original", "expected_revision":"7",
            "screen_color":"fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb; }",
            "background":[0.25, 0.5, 0.75],
        });
        let mut incomplete = candidate.clone();
        incomplete
            .as_object_mut()
            .unwrap()
            .remove("expected_session_token");
        assert_eq!(
            server.call_tool("scene_display_set", incomplete, &mut |_, _| {
                panic!("a shader write needs both original pins");
            })["error"]["code"],
            "invalid_arguments"
        );
        for code in [
            "shader_preparing",
            "stale_revision",
            "stale_session",
            "ai_paused",
            "drafts_pending",
            "invalid_shader",
            "bridge_unavailable",
        ] {
            let mut calls = 0;
            let result =
                server.call_tool("scene_display_set", candidate.clone(), &mut |name, args| {
                    calls += 1;
                    assert_eq!(calls, 1, "{code}");
                    assert_eq!(name, "scene_display_set");
                    assert_eq!(args, &candidate);
                    json!({"ok":false,"error":{"code":code,"changed":false}})
                });
            assert_eq!(calls, 1);
            assert_eq!(result["error"]["code"], code);
        }
    }

    // While the creator has paused AI edits, an edit waits and then lands.
    #[test]
    fn paused_edits_wait_until_resumed() {
        let mut server = ready();
        let edit = json!({"expected_session_token":"s","expected_revision":"1","object_id":"cube","transform":{"translation":[1,2,3],"rotation":[0,0,0],"scale":[1,1,1]}});
        let mut refusals = 2;
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"scene_transform","arguments":edit}});
        let reply = server
            .handle(request.to_string().as_bytes(), |_, _| {
                if refusals > 0 {
                    refusals -= 1;
                    json!({"ok":false,"error":{"code":"ai_paused"}})
                } else {
                    json!({"ok":true,"result":{"revision":"2"}})
                }
            })
            .unwrap();
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        assert_eq!(refusals, 0);
    }

    #[test]
    fn prefab_stage_schema_admits_only_the_fields_for_the_requested_action() {
        let mut request = json!({"expected_session_token":"scene","expected_revision":"0",
            "action":"open","asset_id":"riverside"});
        assert!(valid_arguments("scene_prefab", &request));
        request["object_id"] = json!("instance");
        assert!(!valid_arguments("scene_prefab", &request));
        request.as_object_mut().unwrap().remove("asset_id");
        assert!(valid_arguments("scene_prefab", &request));
        request.as_object_mut().unwrap().remove("object_id");
        assert!(!valid_arguments("scene_prefab", &request));
        request["action"] = json!("save_stage");
        assert!(valid_arguments("scene_prefab", &request));
        request["disposition"] = json!("discard");
        assert!(!valid_arguments("scene_prefab", &request));
        request["action"] = json!("close");
        assert!(valid_arguments("scene_prefab", &request));
        request["disposition"] = json!("unknown");
        assert!(!valid_arguments("scene_prefab", &request));
        let mut variant = json!({"expected_session_token":"scene","expected_revision":"0",
            "action":"variant","asset_id":"guard"});
        assert!(valid_arguments("scene_prefab", &variant));
        variant["name"] = json!("Red Guard");
        assert!(valid_arguments("scene_prefab", &variant));
        variant["name"] = json!("");
        assert!(!valid_arguments("scene_prefab", &variant));
        variant["name"] = json!("Red Guard");
        variant["object_id"] = json!("guard-1");
        assert!(!valid_arguments("scene_prefab", &variant));
        assert!(rule_hint("scene_prefab", &variant)
            .is_some_and(|hint| hint.contains("variant takes asset_id, name")));
        variant.as_object_mut().unwrap().remove("object_id");
        variant.as_object_mut().unwrap().remove("asset_id");
        assert!(!valid_arguments("scene_prefab", &variant));
    }

    #[test]
    fn prefab_change_and_apply_to_a_prefab_take_their_own_arguments() {
        let base = json!({"expected_session_token":"scene","expected_revision":"0"});
        let request = |more: Value| {
            let mut request = base.clone();
            request
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            valid_arguments("scene_prefab", &request)
        };
        let change = json!({"action":"change","object_ids":["a","b"],"asset_id":"barrel"});
        assert!(request(change.clone()));
        for (key, value, valid) in [
            ("preview", json!(true), true),
            ("preview", json!("yes"), false),
            ("object_ids", json!([]), false),
            ("object_ids", json!([""]), false),
            ("object_id", json!("a"), false),
        ] {
            let mut change = change.clone();
            change[key] = value;
            assert_eq!(request(change), valid, "{key}");
        }
        for (property, extra, valid) in [
            ("position", json!({}), true),
            ("position", json!({"component_id":"mesh"}), false),
            ("tags", json!({}), true),
            ("tint", json!({"component_id":"mesh"}), true),
            ("tint", json!({}), false),
            (
                "field",
                json!({"component_id":"light","field":"kind.range"}),
                true,
            ),
            ("field", json!({"component_id":"light"}), false),
            (
                "script",
                json!({"component_id":"door","script_property":"speed"}),
                true,
            ),
            ("name", json!({}), false),
            ("added_object", json!({}), true),
            ("added_object", json!({"removed_id":"door"}), false),
            ("removed_object", json!({"removed_id":"door"}), true),
            ("removed_object", json!({}), false),
        ] {
            let mut apply = json!({"action":"apply","object_id":"flame","prefab_id":"lantern",
                "property":property});
            apply
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert_eq!(request(apply.clone()), valid, "{apply}");
            apply.as_object_mut().unwrap().remove("prefab_id");
            assert!(!request(apply.clone()) || matches!(property, "position" | "tint"));
            apply["action"] = json!("revert");
            let reverts = matches!(
                property,
                "position" | "tint" | "added_object" | "removed_object"
            );
            assert_eq!(request(apply.clone()), valid && reverts, "{apply}");
        }
        // The list names the action; describe has its arguments.
        let list = listed(false);
        let short = list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "scene_prefab")
            .unwrap();
        let full = tool_definition("scene_prefab").unwrap();
        for tool in [short, full] {
            let actions = tool["inputSchema"]["properties"]["action"]["enum"].as_array();
            assert!(actions.unwrap().contains(&json!("change")));
        }
        for key in PREFAB_LEVEL_ARGUMENTS {
            assert!(short["inputSchema"]["properties"].get(key).is_none());
            assert!(full["inputSchema"]["properties"][key].is_object(), "{key}");
        }
        let missing = json!({"action":"change","asset_id":"barrel"});
        assert!(rule_hint("scene_prefab", &missing)
            .is_some_and(|hint| hint.contains("missing `object_ids`")));
    }

    #[test]
    fn schemas_and_validation_prevent_unknown_or_rounded_arguments() {
        let mut server = ready();
        let tools = tool_definitions();
        for primitive in rot_scene::Primitive::ALL {
            let mut shape = json!({"expected_session_token":"s","expected_revision":"0","object_id":"a","primitive":primitive});
            assert_eq!(shape["primitive"], primitive.as_str());
            assert!(valid_arguments("scene_primitive", &shape));
            shape["name"] = json!(primitive.label());
            assert!(valid_arguments("scene_create", &shape));
        }
        let mut unpack = json!({
            "expected_session_token":"scene","expected_revision":"0","action":"unpack",
            "object_id":"station","asset_id":"fixture","expected_source_hash":"a".repeat(64)
        });
        assert!(valid_arguments("scene_prefab", &unpack));
        unpack["expected_asset_revision"] = json!("0");
        assert!(!valid_arguments("scene_prefab", &unpack));
        unpack
            .as_object_mut()
            .unwrap()
            .remove("expected_asset_revision");
        unpack.as_object_mut().unwrap().remove("asset_id");
        assert!(!valid_arguments("scene_prefab", &unpack));
        let names: Vec<_> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "project_list",
                "project_connect",
                "asset_inspect",
                "asset_import",
                "asset_refresh",
                "scene_model_place",
                "scene_prefab",
                "scene_mesh",
                "terrain_create",
                "terrain_sculpt",
                "terrain_settings",
                "asset_texture_settings",
                "asset_import_scale",
                "asset_find_uses",
                "project_audio_edit",
                "project_player_edit",
                "scene_inspect",
                "scene_create",
                "scene_primitive",
                "scene_rename",
                "scene_duplicate",
                "scene_delete",
                "scene_transform_many",
                "scene_delete_many",
                "scene_transform",
                "scene_undo",
                "scene_redo",
                "scene_components_inspect",
                "scene_components_edit",
                "scene_copy_local_transform",
                "scene_place_on_ground",
                "scene_group_create",
                "scene_reparent",
                "scene_folder_edit",
                "scene_object_reveal_request",
                "agent_brief_request",
                "agent_goal_progress",
                "material_inspect",
                "scene_material_set",
                "scene_material_assign",
                "scene_material_copy",
                "scene_display_set",
                "viewport_inspect",
                "viewport_frame",
                "editor_profiler_inspect",
                "viewport_capture_pick",
                "viewport_capture_start",
                "viewport_capture_inspect",
                "creation_export_inspect",
                "asset_entry_inspect",
                "asset_reveal_request",
                "creation_build_request",
                "creation_build_request_inspect",
                "project_scene_list",
                "project_scene_open_request",
                "project_scene_create_request",
                "project_new_request",
                "play_check_inspect",
                "play_check_start",
                "play_check_refresh_request",
                "play_check_cancel",
                "scene_persistence_inspect",
                "scene_save",
                "behavior_inspect",
                "behavior_action",
                "behavior_action_set",
                "behavior_action_remove",
                "behavior_runtime_state",
                "behavior_runtime_variables",
                "behavior_runtime_inspect",
                "behavior_runtime_audio_inspect",
                "behavior_runtime_reset",
                "behavior_runtime_play",
                "behavior_runtime_pause",
                "behavior_runtime_step",
                "behavior_runtime_stop",
                "script_debugger_inspect",
                "script_debugger_breakpoint",
                "script_debugger_resume",
                "hud_inspect",
                "hud_settings_set",
                "hud_label_set",
                "hud_label_move",
                "hud_activate",
                "hud_panel_inspect",
                "hud_panel_set",
                "hud_panel_move",
                "player_view_inspect",
                "scene_player_view_set",
                "project_audio_inspect",
                "project_localization_inspect",
                "project_localization_edit",
                "project_animation_clip_inspect",
                "project_animation_clip_create",
                "project_animation_clip_edit",
                "project_timeline_inspect",
                "project_timeline_create",
                "project_timeline_edit",
                "project_material_function_inspect",
                "project_material_function_create",
                "project_material_function_edit",
                "project_physics_material_inspect",
                "project_physics_material_create",
                "project_physics_material_edit",
                "project_sprite_atlas_inspect",
                "project_sprite_atlas_create",
                "project_sprite_atlas_edit",
                "sprite_rig_inspect",
                "sprite_rig_edit",
                "project_sorting_layers_set",
                "project_game_variables_set",
                "project_shader_values_set",
                "scene_animation_set",
                "scene_timeline_shot_inspect",
                "project_music_list",
                "project_music_inspect",
                "project_music_create",
                "project_music_edit",
                "project_music_render_sound",
                "project_music_export_midi",
                "scene_reflection_probe_bake",
                "scene_light_probe_bake",
                "scene_lighting_bake",
                "scene_nav_path",
                "project_lua_completion_write",
                "visual_script_source_inspect",
                "visual_script_source_replace",
                "visual_script_source_propose",
                "visual_script_create",
                "lua_script_create",
                "lua_script_source_inspect",
                "lua_script_source_propose",
                "viewport_screenshot",
                "project_disconnect",
                "rot_tools",
            ]
        );
        for tool in tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        assert_eq!(
            request(&mut server, "tools/list", json!({"cursor":"bad"}))["error"]["code"],
            -32602
        );
        assert_eq!(
            request(
                &mut server,
                "tools/call",
                json!({"name":"shell","arguments":{}})
            )["error"]["code"],
            -32602
        );
        for retired in [
            "inspect",
            "edit",
            "undo",
            "redo",
            "replay",
            "asset_rename",
            "shader_refresh",
            "scene_duplicate_many",
            "scene_replay",
            "scene_collider_set",
            "scene_color",
            "scene_material_remove",
            "lighting_inspect",
            "scene_light_create",
            "scene_light_set",
            "scene_ambient_set",
            "viewport_camera",
            "viewport_player_view",
            "scene_select",
            "creation_export_start",
            "creation_export_cancel",
            "behavior_source",
            "behavior_source_set",
            "behavior_source_remove",
            "behavior_create",
            "behavior_binding",
            "behavior_binding_set",
            "behavior_binding_remove",
            "behavior_property",
            "behavior_property_set",
            "behavior_state_default",
            "behavior_state_default_set",
            "behavior_command",
            "behavior_command_set",
            "behavior_runtime_command",
            "behavior_breakpoints",
            "behavior_breakpoint_set",
            "behavior_debug_inspect",
            "behavior_debug_next",
            "behavior_debug_continue",
        ] {
            assert!(!valid_arguments(retired, &json!({})), "{retired}");
            assert!(
                request(
                    &mut server,
                    "tools/call",
                    json!({"name":retired,"arguments":{}})
                )["error"]["code"]
                    == -32602,
                "retired {retired} must reject"
            );
        }
        let base =
            json!({"expected_session_token":"session","expected_revision":"18446744073709551615"});
        assert!(valid_arguments(
            "behavior_runtime_inspect",
            &json!({"operation_id":"2","offset":"0"})
        ));
        assert!(!valid_arguments("behavior_runtime_step", &base));

        // JSON integers are accepted for decimal fields and sent as strings.
        let mut numeric = base.clone();
        numeric["expected_revision"] = json!(7);
        let mut forwarded = Value::Null;
        server.handle(
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"scene_undo","arguments":numeric}}).to_string().as_bytes(),
            |_, args| {
                forwarded = args.clone();
                json!({"ok":true,"result":{}})
            },
        );
        assert_eq!(forwarded["expected_revision"], "7");
        for bad in [
            json!(-1),
            json!(1.5),
            json!(null),
            json!(""),
            json!("01"),
            json!("+1"),
            json!("-1"),
            json!("1.0"),
            json!("18446744073709551616"),
        ] {
            let mut args = base.clone();
            args["expected_revision"] = bad;
            let response = request(
                &mut server,
                "tools/call",
                json!({"name":"scene_undo","arguments":args}),
            );
            assert_eq!(response["result"]["isError"], true);
            assert_eq!(
                response["result"]["structuredContent"]["error"]["code"],
                "invalid_arguments"
            );
        }
        assert!(valid_arguments("scene_inspect", &json!({})));
        assert!(valid_arguments("scene_inspect", &json!({"offset":"16"})));
        assert!(!valid_arguments("scene_inspect", &json!({"offset":16})));
        assert!(!valid_arguments("scene_inspect", &json!({"offset":"01"})));
        assert!(!valid_arguments("scene_inspect", &json!({"path":"secret"})));
    }

    #[test]
    fn scene_shapes_are_strict_and_semantic_validation_stays_with_owner() {
        let mut server = ready();
        let shape_args = json!({"expected_session_token":"s","expected_revision":"0","object_id":"shape","primitive":"sphere"});
        let response = server.handle(&serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"scene_primitive","arguments":shape_args}})).unwrap(), |name, actual| {
            assert_eq!(name, "scene_primitive");
            assert_eq!(actual, &shape_args);
            json!({"ok":true,"result":{}})
        }).unwrap();
        assert_eq!(response["result"]["isError"], false);
        for (name, field, item) in [
            (
                "scene_transform_many",
                "transforms",
                json!({"object_id":"a","transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]}}),
            ),
            ("scene_delete_many", "object_ids", json!("a")),
        ] {
            let mut args = json!({"expected_session_token":"s","expected_revision":"7"});
            args[field] = json!([item.clone()]);
            assert!(valid_arguments(name, &args));
            args[field] = json!([]);
            assert!(!valid_arguments(name, &args));
            args[field] = json!(vec![item; 257]);
            assert!(!valid_arguments(name, &args));
        }
        assert!(valid_arguments("creation_export_inspect", &json!({})));
        assert!(!valid_arguments(
            "creation_export_inspect",
            &json!({"operation_id":"1"})
        ));
        // Persistence adds an independent save-association precondition, without
        // letting the adapter infer paths or apply pending editor drafts.
        assert!(valid_arguments("scene_persistence_inspect", &json!({})));
        assert!(!valid_arguments(
            "scene_persistence_inspect",
            &json!({"path":"secret"})
        ));
        let save = json!({"expected_session_token":"s","expected_revision":"7","expected_persistence_token":"p"});
        assert!(valid_arguments("scene_save", &save));
        let mut fresh = save.clone();
        fresh["filename"] = json!("creation.json");
        assert!(!valid_arguments("scene_save", &fresh));
        for field in [
            "expected_session_token",
            "expected_revision",
            "expected_persistence_token",
        ] {
            let mut missing = save.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(!valid_arguments("scene_save", &missing));
        }
        for field in ["expected_session_token", "expected_persistence_token"] {
            for value in [json!(null), json!(7), json!(""), json!("x".repeat(257))] {
                let mut invalid = save.clone();
                invalid[field] = value;
                assert!(!valid_arguments("scene_save", &invalid));
            }
        }
        for value in [json!(7), json!("01"), json!("18446744073709551616")] {
            let mut invalid = save.clone();
            invalid["expected_revision"] = value;
            assert!(!valid_arguments("scene_save", &invalid));
        }
        let mut invalid = save;
        invalid["path"] = json!("/arbitrary/path");
        assert!(!valid_arguments("scene_save", &invalid));
        // Object operations have distinct, bounded shapes before forwarding to the owner.
        for (name, mut args) in [
            (
                "scene_create",
                json!({"expected_session_token":"s","expected_revision":"7","object_id":"cube","name":"Cube"}),
            ),
            (
                "scene_duplicate",
                json!({"expected_session_token":"s","expected_revision":"7","object_ids":["cube"]}),
            ),
            (
                "scene_delete",
                json!({"expected_session_token":"s","expected_revision":"7","object_id":"cube"}),
            ),
        ] {
            assert!(valid_arguments(name, &args));
            args["extra"] = json!(true);
            assert!(!valid_arguments(name, &args));
            args.as_object_mut().unwrap().remove("extra");
            if args.get("object_id").is_some() {
                args["object_id"] = json!("x".repeat(129));
            } else {
                args["object_ids"] = json!(["x".repeat(129)]);
            }
            assert!(!valid_arguments(name, &args));
        }
        let mut server = ready();
        let arguments = json!({"expected_session_token":"scene-session","expected_revision":"7",
            "object_id":"left","transform":{"translation":[1,2.5,-3],"rotation":[0,0,0],"scale":[1,1,1]}});
        for vector in [
            json!([1, 2]),
            json!([1, 2, 3, 4]),
            json!([1, "2", 3]),
            json!(null),
        ] {
            let mut invalid = arguments.clone();
            invalid["transform"]["translation"] = vector;
            assert!(!valid_arguments("scene_transform", &invalid));
        }
        let mut invalid = arguments.clone();
        invalid["transform"]["extra"] = json!(0);
        assert!(!valid_arguments("scene_transform", &invalid));
        let mut invalid = arguments.clone();
        invalid["transform"]
            .as_object_mut()
            .unwrap()
            .remove("rotation");
        assert!(!valid_arguments("scene_transform", &invalid));
        for (name, args) in [
            ("scene_transform", arguments.clone()),
            (
                "scene_transform_many",
                json!({"expected_session_token":"s","expected_revision":"7","transforms":[{"object_id":"a","transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]}}]}),
            ),
            (
                "scene_delete_many",
                json!({"expected_session_token":"s","expected_revision":"7","object_ids":["a","b"]}),
            ),
            (
                "scene_create",
                json!({"expected_session_token":"s","expected_revision":"7","object_id":"cube-1","name":"Cube"}),
            ),
            (
                "scene_rename",
                json!({"expected_session_token":"s","expected_revision":"7","object_id":"cube-1","name":"My cube"}),
            ),
            (
                "scene_duplicate",
                json!({"expected_session_token":"s","expected_revision":"7","object_ids":["cube-1"]}),
            ),
            (
                "scene_delete",
                json!({"expected_session_token":"s","expected_revision":"7","object_id":"cube-1"}),
            ),
            ("scene_inspect", json!({"offset":"16"})),
            (
                "scene_display_set",
                json!({"expected_session_token":"s","expected_revision":"7","display":{"type":"surface_hdr","exposure_stops":0}}),
            ),
            ("creation_export_inspect", json!({})),
            ("scene_persistence_inspect", json!({})),
            (
                "scene_save",
                json!({"expected_session_token":"s","expected_revision":"7","expected_persistence_token":"p"}),
            ),
            (
                "scene_undo",
                json!({"expected_session_token":"scene-session","expected_revision":"7"}),
            ),
            (
                "scene_redo",
                json!({"expected_session_token":"scene-session","expected_revision":"7"}),
            ),
        ] {
            let response = server.handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string().as_bytes(), |forwarded_name, forwarded_args| {
                assert_eq!(forwarded_name, name);
                assert_eq!(forwarded_args, &args);
                domain_error("owner_validation", "Editor owns semantic validation")
            }).unwrap();
            assert_eq!(
                response["result"]["structuredContent"]["error"]["code"],
                if !cfg!(unix) && matches!(name, "scene_persistence_inspect" | "scene_save") {
                    "unsupported_platform"
                } else {
                    "owner_validation"
                },
                "{name}"
            );
        }
        // Do not silently clamp scale, numeric range or work limits in the adapter.
        let mut args = arguments;
        args["transform"]["scale"] = json!([0, 1e100, -1]);
        assert!(valid_arguments("scene_transform", &args));
    }

    // Unique risk: content commands must preserve independent catalog/shader
    // revisions, nullable assignment and path shapes at the transport boundary.
    #[test]
    fn content_shapes_and_independent_revisions_are_forwarded_without_semantic_rewrites() {
        let mut server = ready();
        let common = json!({"expected_session_token":"scene-session","expected_revision":"7"});
        let mut import = common.clone();
        import["expected_asset_revision"] = json!("18446744073709551615");
        import["asset_id"] = json!("pyramid");
        import["source"] = json!("meshes/pyramid.obj");
        let mut flat_import = import.clone();
        flat_import["normal_policy"] = json!("flat");
        let mut authored_import = import.clone();
        authored_import["normal_policy"] = json!("authored_when_complete");
        let mut color_import = import.clone();
        color_import["source"] = json!("images/finish.png");
        color_import["texture_role"] = json!("base_color_srgb");
        for source in [
            "images/finish.JPG",
            "images/finish.Jpeg",
            "images/finish.tga",
            "images/finish.HDR",
        ] {
            let mut variant = color_import.clone();
            variant["source"] = json!(source);
            assert!(valid_arguments("asset_import", &variant));
            variant["texture_role"] = json!("roughness_linear");
            assert_eq!(
                valid_arguments("asset_import", &variant),
                !source.ends_with(".HDR")
            );
        }
        let mut roughness_import = color_import.clone();
        roughness_import["texture_role"] = json!("roughness_linear");
        let mut refresh = import.clone();
        refresh.as_object_mut().unwrap().remove("source");
        let mut model_import = import.clone();
        model_import["source"] = json!("models/assembly.glb");
        let mut sound_import = import.clone();
        sound_import["source"] = json!("sounds/chime.wav");
        let mut stream_import = sound_import.clone();
        stream_import["source"] = json!("sounds/music.ogg");
        stream_import["sound_load_type"] = json!("streaming");
        let mut reset_load_type = refresh.clone();
        reset_load_type["sound_load_type"] = json!("automatic");
        let mut cooked_refresh = refresh.clone();
        cooked_refresh["sound_compression"] = json!("flac");
        cooked_refresh["sound_quality"] = json!("balanced");
        cooked_refresh["sound_load_type"] = json!("streaming");
        let mut invalid_quality = cooked_refresh.clone();
        invalid_quality["sound_compression"] = json!("preserve_source");
        assert!(!valid_arguments("asset_refresh", &invalid_quality));
        invalid_quality["sound_compression"] = json!("flac");
        invalid_quality["sound_quality"] = json!(12);
        assert!(!valid_arguments("asset_refresh", &invalid_quality));
        let mut invalid_load_type = import.clone();
        invalid_load_type["sound_load_type"] = json!("streaming");
        assert!(!valid_arguments("asset_import", &invalid_load_type));
        let placement = refresh.clone();
        let mut named_placement = placement.clone();
        named_placement["name"] = json!("Workshop assembly");
        let mut mesh = refresh.clone();
        mesh["object_id"] = json!("left");
        mesh["asset_id"] = Value::Null;
        for (name, args) in [
            ("asset_inspect", json!({"offset":"16", "model_offset":"32"})),
            ("asset_import", model_import.clone()),
            ("asset_import", sound_import.clone()),
            ("asset_import", stream_import),
            ("asset_refresh", reset_load_type),
            ("asset_refresh", cooked_refresh),
            ("scene_model_place", placement.clone()),
            ("scene_model_place", named_placement.clone()),
            ("asset_import", import.clone()),
            ("asset_import", flat_import),
            ("asset_import", authored_import),
            ("asset_import", color_import.clone()),
            ("asset_import", roughness_import.clone()),
            ("asset_refresh", refresh.clone()),
            ("scene_mesh", mesh.clone()),
        ] {
            assert!(valid_arguments(name, &args), "{name}: {args}");
            let response = server.handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string().as_bytes(),
                |forwarded_name, forwarded_args| {
                    assert_eq!(forwarded_name, name);
                    assert_eq!(forwarded_args, &args);
                    domain_error("asset_error", "The editor validates content semantics")
                },
            ).unwrap();
            assert_eq!(
                response["result"]["structuredContent"]["error"]["code"],
                if !cfg!(target_os = "linux") && matches!(name, "asset_import" | "asset_refresh") {
                    "unsupported_platform"
                } else {
                    "asset_error"
                },
                "{name}"
            );
        }
        assert!(!valid_arguments("asset_rename", &import));
        let mut shader = common;
        shader["expected_shader_revision"] = json!("9");
        assert!(!valid_arguments("shader_refresh", &shader));
        for (name, valid, revision) in [
            ("asset_import", &import, "expected_asset_revision"),
            ("scene_model_place", &placement, "expected_asset_revision"),
            ("scene_model_place", &placement, "expected_revision"),
        ] {
            for value in [
                json!(1),
                Value::Null,
                json!("01"),
                json!("18446744073709551616"),
            ] {
                let mut invalid = valid.clone();
                invalid[revision] = value;
                assert!(!valid_arguments(name, &invalid));
            }
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(revision);
            assert!(!valid_arguments(name, &missing));
            let mut extra = valid.clone();
            extra["expected_shader_revision"] = json!("0");
            assert!(!valid_arguments(name, &extra));
        }
        for value in [Value::Null, json!(4), json!(""), json!("x".repeat(257))] {
            let mut invalid = import.clone();
            invalid["source"] = value;
            assert!(!valid_arguments("asset_import", &invalid));
        }
        for value in [
            Value::Null,
            json!(true),
            json!("smooth"),
            json!("AuthoredWhenComplete"),
        ] {
            let mut invalid = import.clone();
            invalid["normal_policy"] = value;
            assert!(!valid_arguments("asset_import", &invalid));
        }
        {
            let mut invalid = refresh.clone();
            invalid["normal_policy"] = json!("flat");
            assert!(
                !valid_arguments("asset_refresh", &invalid),
                "Normal policy is an import-only argument"
            );
        }
        for value in [Value::Null, json!(true), json!("roughness"), json!({})] {
            let mut invalid = roughness_import.clone();
            invalid["texture_role"] = value;
            assert!(!valid_arguments("asset_import", &invalid));
        }
        let mut wrong_source = import.clone();
        wrong_source["texture_role"] = json!("roughness_linear");
        assert!(!valid_arguments("asset_import", &wrong_source));
        let mut conflict = roughness_import;
        conflict["normal_policy"] = json!("flat");
        assert!(!valid_arguments("asset_import", &conflict));
        color_import["normal_policy"] = json!("flat");
        color_import.as_object_mut().unwrap().remove("texture_role");
        assert!(!valid_arguments("asset_import", &color_import));
        for value in [json!(4), json!(""), json!("x".repeat(129))] {
            let mut invalid = mesh.clone();
            invalid["asset_id"] = value;
            assert!(!valid_arguments("scene_mesh", &invalid));
        }
        // Model import must not silently inherit OBJ/PNG interpretation options;
        // placement carries both independent revisions unchanged and a bounded name.
        for (key, value) in [
            ("normal_policy", json!("flat")),
            ("texture_role", json!("base_color_srgb")),
        ] {
            let mut invalid = model_import.clone();
            invalid[key] = value.clone();
            assert!(!valid_arguments("asset_import", &invalid));
            let mut invalid_sound = sound_import.clone();
            invalid_sound[key] = value;
            assert!(!valid_arguments("asset_import", &invalid_sound));
        }
        for (key, value) in [
            ("name", Value::Null),
            ("name", json!("")),
            ("name", json!("é".repeat(65))),
            ("asset_id", Value::Null),
            ("expected_session_token", json!("")),
            ("source", json!("models/assembly.glb")),
        ] {
            let mut invalid = named_placement.clone();
            invalid[key] = value;
            assert!(!valid_arguments("scene_model_place", &invalid));
        }
        for key in [
            "expected_session_token",
            "expected_revision",
            "expected_asset_revision",
            "asset_id",
        ] {
            let mut missing = placement.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!valid_arguments("scene_model_place", &missing));
        }
        for value in [
            json!(16),
            Value::Null,
            json!("01"),
            json!("18446744073709551616"),
        ] {
            assert!(!valid_arguments(
                "asset_inspect",
                &json!({"model_offset":value})
            ));
            assert!(!valid_arguments(
                "asset_inspect",
                &json!({"issue_offset":value})
            ));
        }
        assert!(valid_arguments(
            "asset_inspect",
            &json!({"issue_offset": "4"})
        ));
        let mut invalid = refresh;
        invalid["asset_id"] = Value::Null;
        assert!(!valid_arguments("asset_refresh", &invalid));
        assert!(!valid_arguments("asset_inspect", &json!({"offset":16})));
        // Confinement is checked against the owning project/filesystem by the
        // editor, not guessed or normalized by the transport adapter.
        import["source"] = json!("../escape.obj");
        assert!(valid_arguments("asset_import", &import));
        let response = server.handle(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"asset_import","arguments":import}}).to_string().as_bytes(),
            |_, args| { assert_eq!(args, &import); domain_error("asset_error", "Project path escapes root") },
        ).unwrap();
        assert_eq!(
            response["result"]["structuredContent"]["error"]["code"],
            if cfg!(target_os = "linux") {
                "asset_error"
            } else {
                "unsupported_platform"
            }
        );
        let schemas = tools();
        let listed = schemas["tools"].as_array().unwrap();
        let schema =
            |name| &listed.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"];
        assert_eq!(
            schema("scene_mesh")["properties"]["asset_id"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(
            schema("scene_mesh")["properties"]["asset_id"]["minLength"],
            1
        );
        assert!(schema("asset_import")["properties"]
            .get("expected_shader_revision")
            .is_none());
        assert_eq!(
            schema("asset_import")["properties"]["normal_policy"]["enum"],
            json!(["flat", "authored_when_complete"])
        );
        assert_eq!(
            schema("asset_import")["properties"]["texture_role"]["enum"],
            json!([
                "base_color_srgb",
                "roughness_linear",
                "metallic_linear",
                "normal_linear",
                "emissive_srgb",
                "occlusion_linear",
                "data_linear"
            ])
        );
        for operation in ["asset_import", "asset_refresh"] {
            assert_eq!(
                schema(operation)["properties"]["sound_load_type"]["enum"],
                json!(["automatic", "decompress_on_load", "streaming"])
            );
        }
        assert_eq!(schema("asset_import")["allOf"].as_array().unwrap().len(), 5);
        assert_eq!(
            schema("scene_model_place")["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_asset_revision",
                "asset_id"
            ])
        );
        assert_eq!(
            schema("scene_model_place")["properties"]["name"]["type"],
            "string"
        );
        assert_eq!(
            schema("asset_inspect")["properties"]["issue_offset"]["type"],
            "string"
        );
        assert_eq!(
            schema("asset_inspect")["properties"]["model_offset"]["type"],
            "string"
        );
    }

    #[test]
    fn tool_forwarding_preserves_preconditions_and_domain_errors() {
        let mut server = ready();
        let arguments = json!({"expected_session_token":"old","expected_revision":"9"});
        let domain = json!({"ok":false,"error":{"code":"stale_session","message":"Inspect again","session_token":"current","revision":"10"}});
        let response = server.handle(json!({"jsonrpc":"2.0","id":"request","method":"tools/call","params":{"name":"scene_undo","arguments":arguments}}).to_string().as_bytes(), |name, args| {
            assert_eq!(name, "scene_undo"); assert_eq!(args, &arguments); domain.clone()
        }).unwrap();
        assert_eq!(response["id"], "request");
        assert_eq!(response["result"]["structuredContent"], domain);
        assert_eq!(response["result"]["isError"], true);
        let text: Value =
            serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(text, domain);
        let response = server
            .handle(
                br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"scene_inspect"}}"#,
                |name, args| {
                    assert_eq!(name, "scene_inspect");
                    assert_eq!(args, &json!({}));
                    json!({"ok":true,"result":{"revision":"10"}})
                },
            )
            .unwrap();
        assert_eq!(response["result"]["isError"], false);

        // Unique relay risk observed with spatial f64 contact coordinates. Decode
        // the actual editor decimal as exchange() does, then preserve its bits in
        // both MCP result representations and across JSON transport serialization.
        let coordinate = 4.0543599477693704e-7_f64;
        let response = server
            .handle(
                br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"scene_inspect"}}"#,
                |_, _| {
                    serde_json::from_slice(
                        br#"{"ok":true,"result":{"point":[4.0543599477693704e-7]}}"#,
                    )
                    .unwrap()
                },
            )
            .unwrap();
        let transported: Value =
            serde_json::from_slice(&serde_json::to_vec(&response).unwrap()).unwrap();
        let structured = &transported["result"]["structuredContent"];
        assert_eq!(
            structured["result"]["point"][0].as_f64().unwrap().to_bits(),
            coordinate.to_bits()
        );
        let text: Value = serde_json::from_str(
            transported["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            text["result"]["point"][0].as_f64().unwrap().to_bits(),
            coordinate.to_bits()
        );
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::*;

    fn refusal(name: &str, arguments: Value) -> String {
        let schema = &tool_definition(name).unwrap()["inputSchema"];
        assert!(!valid_arguments(name, &arguments), "{arguments}");
        invalid_arguments(name, schema, &arguments)["error"]["message"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn step_refusals_explain_pins_and_the_observed_bad_frames() {
        let pinned = json!({
            "expected_session_token":"session", "expected_revision":"3", "expected_run_id":"1:2:3",
            "expected_tick":"0", "expected_map_identity":"ab".repeat(32), "expected_input_epoch":"1"
        });
        let mut server = super::tests::ready();
        let mut refusal = |args: Value| {
            let refusal = server.call_tool("behavior_runtime_step", args, &mut |_, _| {
                panic!("a refused Step must never reach the editor")
            });
            assert_eq!(refusal["error"]["code"], "invalid_arguments");
            refusal["error"]["message"].as_str().unwrap().to_owned()
        };
        for malformed in [
            json!({"step_right":{"type":"button","value":true}}),
            json!({"step_right":{"type":"button","held":true}}),
        ] {
            let mut args = pinned.clone();
            args["input_frame"] = malformed;
            let hint = refusal(args);
            assert!(
                hint.contains(r#""held":true,"pressed":true,"released":false"#),
                "{hint}"
            );
            assert!(hint.contains("behavior_inspect kind actions"), "{hint}");
        }
        for malformed in [json!({"$keys":["space"]}), json!({"$keys":{"space":true}})] {
            let mut args = pinned.clone();
            args["input_frame"] = malformed;
            let hint = refusal(args);
            assert!(
                hint.contains(r#""$keys":{"type":"keys","pressed":["space"]}"#),
                "{hint}"
            );
            assert!(hint.contains("action ID"), "{hint}");
        }
        let hint = refusal(json!({
            "expected_session_token":"session", "expected_revision":"3", "expected_run_id":"1:2:3",
            "input_frame":{"jump":{"type":"button","held":true,"pressed":true,"released":false}}
        }));
        for field in [
            "expected_tick",
            "expected_map_identity",
            "expected_input_epoch",
            "behavior_runtime_inspect",
        ] {
            assert!(hint.contains(field), "{hint}");
        }
    }

    /// tools/list merges the edit operations' fields, so it shows both `name`
    /// (set_script_*) and `property_name` (create_and_bind_box_sensor). A
    /// dry-run client sent property_name to set_script_number.
    #[test]
    fn a_script_property_edit_takes_either_advertised_name() {
        let mut server = super::tests::ready();
        let listed = server.handle(
            br#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#,
            |_, _| unreachable!(),
        );
        let listed = listed.unwrap();
        let edit = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "scene_components_edit")
            .unwrap()["inputSchema"]["properties"]["edits"]["items"]["properties"]
            .clone();
        assert!(edit.get("name").is_some() && edit.get("property_name").is_some());
        let call = json!({"expected_session_token":"s", "expected_revision":"1",
            "edits":[{"operation":"set_script_number", "object_id":"cart",
                "component_id":"cart-script", "property_name":"speed", "value":2.5}]});
        let mut sent = Vec::new();
        let result = server.call_tool("scene_components_edit", call, &mut |name, args| {
            sent.push((name.to_owned(), args.clone()));
            json!({"ok":true,"result":{}})
        });
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            sent[0].1["edits"][0],
            json!({"operation":"set_script_number", "object_id":"cart",
                "component_id":"cart-script", "name":"speed", "value":2.5})
        );
    }

    /// A real client guessed expected_asset_revision "0".
    #[test]
    fn visual_script_create_says_where_the_asset_revision_comes_from() {
        assert!(
            tool_description("visual_script_create").contains("asset_inspect"),
            "{}",
            tool_description("visual_script_create")
        );
    }

    /// The five calls the 2026-12-04 dry runs got the bare refusal for, or
    /// had to correct one field at a time.
    #[test]
    fn the_dry_run_refusals_name_the_argument() {
        let guards = |mut arguments: Value| {
            arguments["expected_session_token"] = json!("s");
            arguments["expected_revision"] = json!("2");
            arguments
        };
        let prefix = "Arguments must match the tool schema: ";
        assert_eq!(
            refusal(
                "scene_prefab",
                guards(json!({"action":"place", "asset_id":"crate"}))
            ),
            format!(
                "{prefix}arguments is missing `object_id`; place takes asset_id, object_id, \
                 parent_id, transform."
            )
        );
        assert_eq!(
            refusal(
                "scene_prefab",
                guards(json!({"action":"close", "disposition":"keep"}))
            ),
            format!("{prefix}arguments.disposition must be one of save, discard.")
        );
        assert_eq!(
            refusal(
                "scene_prefab",
                guards(json!({"action":"close", "asset_id":"crate"}))
            ),
            format!("{prefix}arguments has an unexpected key `asset_id`; close takes disposition.")
        );
        let replace = refusal(
            "scene_components_edit",
            guards(json!({"edits":[{"operation":"replace", "object_id":"lamp",
                "component":{"id":"light", "enabled":true, "type":"light", "intensity":2}}]})),
        );
        assert_eq!(
            replace,
            format!("{prefix}arguments.edits[0].component: missing field `color`")
        );
        assert_eq!(
            refusal(
                "scene_components_edit",
                guards(json!({"edits":[{"operation":"remove", "object_id":"lamp",
                    "component_id":"Point Light"}]}))
            ),
            format!(
                "{prefix}arguments.edits[0].component_id is not an ID: use 1 to 128 ASCII \
                 letters, digits, -, _ or . as scene_components_inspect lists them."
            )
        );
        let mut material = guards(json!({"material_id":"red", "material":{"tint":[1, 0, 0]}}));
        material["expected_asset_revision"] = json!("3");
        assert_eq!(
            refusal("scene_material_set", material),
            format!(
                "{prefix}arguments.material is missing `base_color_texture`, `filter`, \
                 `address`."
            )
        );
        let mut filter = guards(json!({"material_id":"red", "material":{"tint":[1, 0, 0],
            "base_color_texture":null, "filter":"bilinear", "address":"repeat"}}));
        filter["expected_asset_revision"] = json!("3");
        assert_eq!(
            refusal("scene_material_set", filter),
            format!("{prefix}arguments.material.filter must be one of nearest, linear.")
        );
    }

    #[test]
    fn a_script_curve_is_checked_before_it_reaches_the_editor() {
        let edit = |value: Value| {
            json!({"expected_session_token":"owner", "expected_revision":"2",
                "edits":[{"operation":"set_script_curve", "object_id":"pad",
                    "component_id":"pad-script", "name":"lift", "value":value}]})
        };
        for good in [
            json!({"keys":[{"time":0,"value":0,"ease":"ease_out"},{"time":1,"value":2}]}),
            json!(null),
        ] {
            assert!(
                valid_arguments("scene_components_edit", &edit(good.clone())),
                "{good}"
            );
        }
        let over: Vec<Value> = (0..65).map(|i| json!({"time":i,"value":0})).collect();
        for bad in [
            json!({ "keys": over }),
            json!({"keys":[]}),
            json!({"keys":[{"time":1,"value":0},{"time":0,"value":0}]}),
            json!({"keys":[{"time":0,"value":0},{"time":0,"value":1}]}),
            json!({"keys":[{"time":0,"value":0,"ease":"bounce"}]}),
            json!({"keys":[{"time":0,"value":0,"tangent":1}]}),
            json!([[0, 0]]),
            json!(1),
        ] {
            assert!(
                !valid_arguments("scene_components_edit", &edit(bad.clone())),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_refusal_names_the_wrong_or_missing_key() {
        let system = json!({"id":"sparks", "enabled":true, "type":"particle_system",
            "collision":{"bounce":0.33}});
        let guards = json!({"expected_session_token":"owner", "expected_revision":"2"});
        let edits = |edits: Value| {
            let mut arguments = guards.clone();
            arguments["edits"] = edits;
            arguments
        };
        // A real client sent this: the ID beside the component that holds it.
        assert_eq!(
            refusal(
                "scene_components_edit",
                edits(json!([{"operation":"replace", "object_id":"emitter",
                    "component_id":"sparks", "component":system}]))
            ),
            "Arguments must match the tool schema: arguments.edits[0] has an unexpected key \
             `component_id`; it takes component, object_id, operation."
        );
        assert!(valid_arguments(
            "scene_components_edit",
            &edits(json!([{"operation":"replace", "object_id":"emitter", "component":system}]))
        ));
        assert_eq!(
            refusal(
                "scene_components_edit",
                edits(json!([
                    {"operation":"replace", "object_id":"emitter", "component":system},
                    {"operation":"remove", "object_id":"emitter"}
                ]))
            ),
            "Arguments must match the tool schema: arguments.edits[1] is missing `component_id`."
        );
        assert_eq!(
            refusal(
                "scene_components_edit",
                edits(json!([{"operation":"paint", "object_id":"emitter"}]))
            ),
            "Arguments must match the tool schema: arguments.edits[0].operation must be one of \
             add, replace, stamp_foliage, paint_tiles, remove, aim_spot_at_object, \
             aim_directional_at_object, create_and_bind_box_sensor, fit_box_to_mesh, \
             fit_capsule_to_mesh, fit_sphere_to_mesh, set_script_number, set_script_bool, \
             set_script_vec3, set_script_text, set_script_text_list, set_script_curve, \
             set_script_reference, set_tags, set_layer, set_enabled."
        );
        let mut extra = edits(json!([{"operation":"remove", "object_id":"e", "component_id":"c"}]));
        extra["dry_run"] = json!(true);
        assert!(refusal("scene_components_edit", extra)
            .contains("arguments has an unexpected key `dry_run`; it takes "));
        // A long key is cut short, and a wrong value names the argument.
        let mut long = edits(json!([{"operation":"remove", "object_id":"e", "component_id":"c"}]));
        long["k".repeat(500)] = json!(1);
        assert!(refusal("scene_components_edit", long).len() < 300);
        assert_eq!(
            refusal(
                "scene_components_edit",
                edits(json!([{"operation":"remove", "object_id":"e", "component_id":7}]))
            ),
            "Arguments must match the tool schema: arguments.edits[0].component_id must be a \
             string."
        );
    }
}
