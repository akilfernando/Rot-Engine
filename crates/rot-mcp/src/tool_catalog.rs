//! Advertise the regular editing workflow. Keep additional operations callable
//! by name, including through clients that can only invoke advertised tools.
use super::{
    domain_error, exact_keys, object_schema, tool_definition, tool_definitions, tool_description,
    Server, SCENE_GUARDS,
};
use rot_support::authoring_guides::{search, QUERY_LIMIT};
use serde_json::{json, Map, Value};

const LUA_TOPIC: &str = "topic:lua_api";
const LUA_REFERENCE: &str = include_str!("../../../docs/LUA-API.md");
const LUA_PAGE_BYTES: usize = 8 * 1024;
const COMPONENT_TOPIC: &str = "topic:components";
const VISUAL_SCRIPT_TOPIC: &str = "topic:visual_script";
const EDITOR_CONTEXT_TOPIC: &str = "topic:editor_context";
const WALK_CONTROLLER_TOPIC: &str = "topic:walk_controller";
const HARBOR_BELL_LIGHTING_TOPIC: &str = "topic:harbor_bell_lighting";
const CAMERA_FRAMING_TOPIC: &str = "topic:camera_framing";
const AUTHORING_GUIDES_TOPIC: &str = "topic:authoring_guides";
const DOCS_TOPIC: &str = "topic:docs";
const DOCS_MATCH_LIMIT: usize = 10;
const COMMAND_QUERY_LIMIT: usize = 120;
const COMMAND_MATCH_LIMIT: usize = 12;

pub(super) fn explicit_scene_guards(name: &str) -> bool {
    matches!(
        name,
        "scene_save"
            | "project_audio_edit"
            | "project_player_edit"
            | "project_localization_edit"
            | super::sorting_layer_tools::SET
            | super::game_variable_tools::SET
            | super::shader_value_tools::SET
            | "visual_script_source_replace"
            | rot_support::agent_brief::REQUEST
            | rot_support::agent_brief::PROGRESS
            | super::asset_reveal_tools::REQUEST
            | super::asset_reveal_tools::OBJECT_REQUEST
            | super::build_request_tools::REQUEST
            | super::play_check_tools::REFRESH_REQUEST
            | super::runtime_tools::AUDIO_INSPECT
            | "behavior_runtime_variables"
            | super::visual_script_tools::CREATE
            | super::visual_script_tools::LUA_CREATE
            | super::visual_script_tools::PROPOSE
            | super::visual_script_tools::LUA_PROPOSE
    ) || super::music_tools::mutates(name)
        || super::project_scene_tools::is_review_request(name)
        || name == super::timeline_tools::SHOT_INSPECT
        || name == super::reflection_tools::BAKE
        || name == super::reflection_tools::LIGHT_BAKE
        || name == super::reflection_tools::LIGHTING_BAKE
        || name == super::nav_tools::PATH
}

pub(super) fn advertised(name: &str) -> bool {
    matches!(
        name,
        "project_list"
            | "project_connect"
            | "project_disconnect"
            | "scene_inspect"
            | "scene_create"
            | "scene_group_create"
            | "scene_rename"
            | "scene_reparent"
            | "scene_transform"
            | "scene_transform_many"
            | "scene_delete"
            | "scene_delete_many"
            | "scene_undo"
            | "scene_redo"
            | "scene_save"
            | "scene_persistence_inspect"
            | "scene_components_inspect"
            | "scene_components_edit"
            | "viewport_screenshot"
            | "viewport_frame"
            | "asset_inspect"
            | "asset_import"
            | "asset_refresh"
            | "scene_model_place"
            | "scene_prefab"
            | "scene_mesh"
            | "behavior_runtime_inspect"
            | "behavior_runtime_state"
            | "behavior_runtime_reset"
            | "behavior_runtime_play"
            | "behavior_runtime_pause"
            | "behavior_runtime_step"
            | "behavior_runtime_stop"
            | "rot_tools"
    )
}

/// Keep discovery and cached calls in sync with the editor's dispatch.
/// A platform handoff is local. It cannot consume approval or inspect a scene.
pub(super) fn platform_handoff(name: &str) -> Option<&'static str> {
    match name {
        "scene_persistence_inspect" if !cfg!(unix) => Some(
            "Ask the creator to check for unsaved changes in the editor. Apps cannot read scene save receipts on this desktop.",
        ),
        "scene_save" if !cfg!(unix) => Some(
            "Ask the creator to choose File → Save in the editor and confirm the result. Apps cannot save scenes or read save receipts on this desktop.",
        ),
        _ if cfg!(target_os = "linux") => None,
        "asset_import" => Some(
            "Ask the creator to use Assets → Import… in the editor. Read asset_inspect again before placing the asset.",
        ),
        "asset_refresh" => Some(
            "Ask the creator to choose Assets → Refresh or change sound settings in the Inspector. Then read asset_inspect again.",
        ),
        "asset_texture_settings" => Some(
            "Ask the creator to select the texture in Assets and change its import settings in the Inspector. Then read asset_inspect again.",
        ),
        "asset_import_scale" => Some(
            "Ask the creator to select the model in Assets and use Import Scale or LOD Count in the Inspector. Then read asset_inspect again.",
        ),
        _ => None,
    }
}

pub(super) fn available(name: &str, bound_to_editor: bool) -> bool {
    if platform_handoff(name).is_some() {
        return false;
    }
    match name {
        "project_list" | "project_connect" | "project_disconnect" => !bound_to_editor,
        super::project_start::NAME => !bound_to_editor && cfg!(any(target_os = "linux", windows)),
        _ => true,
    }
}

pub(super) fn definition() -> Value {
    json!({
        "name":"rot_tools",
        "inputSchema":object_schema(
            json!({
                "action":{"type":"string","enum":["list","describe","call"]},
                "name":{"type":"string"},
                "arguments":{"type":"object"}
            }),
            vec!["action"],
        )
    })
}

/// How component edits behave on an object of a placed prefab or of an
/// open Prefab Variant.
const PREFAB_PARTS: &str = concat!(
    "On an object of a placed prefab, or in a Prefab Variant opened with scene_prefab open, ",
    "scene_components_edit replace, add and remove work as on any object. The instance or variant ",
    "records each changed field, added component and removed base component as an override; ",
    "an unchanged field follows the prefab. Reordering base components is refused, as is adding or ",
    "removing child objects. scene_components_inspect lists them with property field, added ",
    "or removed. scene_prefab revert and plain apply take the earlier kinds only. ",
    "apply_to lists the prefabs that could own a value; scene_prefab apply with prefab_id takes ",
    "any kind."
);

fn describe_authoring_guides(args: &Map<String, Value>) -> Option<Value> {
    if !exact_keys(args, &["action", "name"], &["arguments"]) || args["action"] != "describe" {
        return None;
    }
    let query = match args.get("arguments") {
        None => "",
        Some(arguments) => {
            let arguments = arguments.as_object()?;
            if !exact_keys(arguments, &[], &["query"]) {
                return None;
            }
            arguments.get("query").map_or(Some(""), Value::as_str)?
        }
    };
    if query.chars().take(QUERY_LIMIT + 1).count() > QUERY_LIMIT {
        return None;
    }
    Some(json!({"ok":true,"result":{
        "name":AUTHORING_GUIDES_TOPIC,"format":"json","content":{"entries":search(query)}
    }}))
}

/// Search the guide and references the editor's Documentation window shows.
fn describe_docs(args: &Map<String, Value>) -> Option<Value> {
    if !exact_keys(args, &["action", "name", "arguments"], &[]) || args["action"] != "describe" {
        return None;
    }
    let arguments = args["arguments"].as_object()?;
    if !exact_keys(arguments, &["query"], &[]) {
        return None;
    }
    let query = arguments["query"]
        .as_str()
        .filter(|query| !query.trim().is_empty())?;
    if query.chars().take(QUERY_LIMIT + 1).count() > QUERY_LIMIT {
        return None;
    }
    let corpus = rot_support::docs::corpus();
    let entries: Vec<_> = corpus
        .search(query)
        .into_iter()
        .take(DOCS_MATCH_LIMIT)
        .map(|hit| {
            let section = &corpus.sections()[hit.section];
            json!({
                "page":rot_support::docs::PAGES[section.page].path,
                "page_title":corpus.page_title(section.page),
                "heading":section.title,
                "anchor":section.anchor,
                "snippet":hit.snippet,
            })
        })
        .collect();
    Some(json!({"ok":true,"result":{
        "name":DOCS_TOPIC,"format":"json","content":{"entries":entries}
    }}))
}

fn describe_components(args: &Map<String, Value>) -> Option<Value> {
    use rot_scene::component_catalog::{catalog, COMPONENT_TYPES};

    if args["action"] != "describe" || !exact_keys(args, &["action", "name"], &["arguments"]) {
        return None;
    }
    if let Some(arguments) = args.get("arguments") {
        let options = arguments.as_object()?;
        if !exact_keys(options, &["type"], &[]) {
            return None;
        }
        let kind = options["type"]
            .as_str()
            .filter(|kind| !kind.trim().is_empty())?;
        if !COMPONENT_TYPES.contains(&kind) {
            return Some(domain_error(
                "unknown_component_type",
                &format!(
                    "Choose an exact component type from this list. {}.",
                    COMPONENT_TYPES.join(", ")
                ),
            ));
        }
        let fields = catalog().as_object_mut()?.remove(kind)?;
        return Some(json!({"ok":true,"result":{
            "name":COMPONENT_TOPIC,"components":{(kind):fields},
            "prefab_parts":PREFAB_PARTS,
            "add":{
                "tool":"scene_components_edit",
                "arguments_template":{
                    "expected_session_token":"<session_token from scene_inspect>",
                    "expected_revision":"<revision from scene_inspect>",
                    "edits":[{
                        "operation":"add",
                        "object_id":"<target object ID>",
                        "component":{"id":"<new component ID>","enabled":true,"type":kind}
                    }]
                },
                "instructions":concat!(
                    "Fill the placeholders and required fields from this component's definition, then call the tool directly. ",
                    "For an imported asset reference, pass the current asset_inspect asset_revision as expected_asset_revision."
                )
            }
        }}));
    }
    Some(json!({"ok":true,"result":{
        "name":COMPONENT_TOPIC,"components":catalog(),
        "prefab_parts":PREFAB_PARTS,
        "object_fields":{
            "tags":{"kind":"array of unique names","default":[],"edit":"scene_components_edit set_tags"},
            "layer":{"kind":"collision layer name","default":"Default","edit":"scene_components_edit set_layer",
                     "choices":"scene_inspect project_physics.layer_names"}
        }
    }}))
}

fn lua_reference_sections() -> impl Iterator<Item = (&'static str, usize)> {
    let mut offset = 0;
    LUA_REFERENCE.split_inclusive('\n').filter_map(move |line| {
        let start = offset;
        offset += line.len();
        let title = line
            .strip_prefix("## ")
            .or_else(|| line.strip_prefix("### "))?;
        Some((title.trim_end(), start))
    })
}

fn describe_lua_reference(args: &Map<String, Value>) -> Option<Value> {
    if !exact_keys(args, &["action", "name"], &["arguments"]) || args["action"] != "describe" {
        return None;
    }
    let offset = match args.get("arguments") {
        None => 0,
        Some(arguments) => {
            let options = arguments
                .as_object()
                .filter(|options| exact_keys(options, &[], &["offset", "section"]))?;
            match (options.get("offset"), options.get("section")) {
                (None, None) => 0,
                (Some(value), None) => usize::try_from(value.as_u64()?).ok()?,
                (None, Some(value)) => {
                    let section = value.as_str()?.trim();
                    if section.is_empty() {
                        return None;
                    }
                    let offsets: Vec<_> = lua_reference_sections()
                        .filter_map(|(title, offset)| (title == section).then_some(offset))
                        .collect();
                    match offsets.as_slice() {
                        [offset] => *offset,
                        [] => return Some(domain_error(
                            "section_not_found",
                            "Use an exact title from sections in the first Lua reference page. Describe without arguments to see the index.",
                        )),
                        _ => {
                            let mut error = domain_error(
                                "ambiguous_section",
                                "More than one Lua section has that title. Choose one of the returned offsets and pass it as arguments.offset.",
                            );
                            error["error"]["offsets"] = json!(offsets);
                            return Some(error);
                        }
                    }
                }
                (Some(_), Some(_)) => return None,
            }
        }
    };
    if offset >= LUA_REFERENCE.len() || !LUA_REFERENCE.is_char_boundary(offset) {
        return None;
    }
    let mut end = (offset + LUA_PAGE_BYTES).min(LUA_REFERENCE.len());
    if end < LUA_REFERENCE.len() {
        while !LUA_REFERENCE.is_char_boundary(end) {
            end -= 1;
        }
        if let Some(newline) = LUA_REFERENCE[offset..end].rfind('\n') {
            end = offset + newline + 1;
        }
    }
    let mut result = json!({
        "name": LUA_TOPIC, "format": "markdown", "content": &LUA_REFERENCE[offset..end],
        "offset": offset, "next_offset": (end < LUA_REFERENCE.len()).then_some(end),
    });
    if offset == 0 {
        let sections: Vec<_> = lua_reference_sections()
            .map(|(title, offset)| json!({"title":title,"offset":offset}))
            .collect();
        result["sections"] = json!(sections);
    }
    Some(json!({"ok":true,"result":result}))
}

fn search_commands(arguments: &Value, bound_to_editor: bool) -> Option<Value> {
    fn words(text: &str) -> impl Iterator<Item = &str> {
        text.split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
    }

    let arguments = arguments.as_object()?;
    if !exact_keys(arguments, &["query"], &[]) {
        return None;
    }
    let query = arguments["query"].as_str()?;
    if query.chars().take(COMMAND_QUERY_LIMIT + 1).count() > COMMAND_QUERY_LIMIT {
        return None;
    }
    let query = query.trim().to_lowercase();
    let terms: Vec<_> = words(&query).collect();
    if terms.is_empty() {
        return None;
    }
    let matches = |word: &str, term: &str| {
        word == term
            || (term.len() > 2 && word.strip_suffix('s') == Some(term))
            || (word.len() > 2 && term.strip_suffix('s') == Some(word))
    };
    let mut ranked = Vec::new();
    for tool in tool_definitions() {
        let name = tool["name"].as_str().unwrap();
        if !available(name, bound_to_editor) {
            continue;
        }
        let description = tool_description(name);
        let name_matches = |term| words(name).any(|word| matches(word, term));
        let rank = if name == query {
            0
        } else if terms.iter().all(|&term| name_matches(term)) {
            1
        } else {
            let summary = description.to_lowercase();
            if !terms
                .iter()
                .all(|&term| name_matches(term) || words(&summary).any(|word| matches(word, term)))
            {
                continue;
            }
            2
        };
        ranked.push((rank, name, description));
    }
    ranked.sort_unstable();
    let tools: Vec<_> = ranked
        .iter()
        .take(COMMAND_MATCH_LIMIT)
        .map(|&(_, name, description)| {
            json!({"name":name,"description":description,"advertised":advertised(name)})
        })
        .collect();
    Some(json!({"ok":true,"result":{"tools":tools,"match_count":ranked.len()}}))
}

fn select_prefab_variant(schema: &mut Value, arguments: &Value) -> bool {
    if !arguments
        .as_object()
        .is_some_and(|options| exact_keys(options, &["action"], &[]))
        || arguments["action"] != "variant"
    {
        return false;
    }
    let properties = schema["properties"]
        .as_object_mut()
        .expect("prefab schema properties");
    properties.retain(|key, _| {
        matches!(key.as_str(), "action" | "asset_id" | "name")
            || SCENE_GUARDS.iter().any(|(guard, _)| key == *guard)
    });
    properties["action"] = json!({"const":"variant"});
    properties["asset_id"]["description"] =
        json!("Exact base prefab ID from asset_inspect's prefabs list, at most 128 UTF-8 bytes.");
    properties["name"]["description"] = json!("Optional variant name, at most 120 UTF-8 bytes.");
    schema["required"] = json!(["action", "asset_id"]);
    true
}

pub(super) fn handle(
    server: &mut Server,
    args: &Value,
    bridge: &mut impl FnMut(&str, &Value) -> Value,
) -> Value {
    let invalid = || {
        domain_error(
            "invalid_arguments",
            "Use list, describe with name, or call with name and arguments.",
        )
    };
    let Some(map) = args.as_object() else {
        return invalid();
    };
    if args["action"] == "list" && exact_keys(map, &["action"], &["arguments"]) {
        if let Some(arguments) = args.get("arguments") {
            return search_commands(arguments, server.bound_to_editor).unwrap_or_else(|| {
                domain_error(
                    "invalid_arguments",
                    &format!("Use list with arguments.query containing 1 to {COMMAND_QUERY_LIMIT} characters and at least one word."),
                )
            });
        }
        let entries: Vec<_> = tool_definitions()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .filter(|name| !advertised(name) && available(name, server.bound_to_editor))
            .map(|name| json!({"name":name, "description":tool_description(name)}))
            .collect();
        return json!({"ok":true,"result":{"tools":entries,"topics":[
            {"name":EDITOR_CONTEXT_TOPIC,"description":"Where to inspect selection, authored and live state, diagnostics and saved results during shared editing."},
            {"name":LUA_TOPIC,"description":"Lua callbacks, host API and handles. Describe with arguments.section for an exact heading or arguments.offset for a byte offset."},
            {"name":COMPONENT_TOPIC,"description":"Component wire types, fields, defaults and ranges. Pass arguments.type for one component."},
            {"name":VISUAL_SCRIPT_TOPIC,"description":".vscript events, actions and the source review workflow."},
            {"name":HARBOR_BELL_LIGHTING_TOPIC,"description":"Compare cool overcast and warm low sun in Harbor Bell, then tune stone roughness."},
            {"name":WALK_CONTROLLER_TOPIC,"description":"Create a Walk Controller in Basic 3D, then bind controls, fit collision and test a third-person route."},
            {"name":CAMERA_FRAMING_TOPIC,"description":"Follow-camera framings to try: arm distances, trade-offs and the guarded edit."},
            {"name":AUTHORING_GUIDES_TOPIC,"description":"Find guides for movement, camera framing and lighting. Describe with optional arguments.query."},
            {"name":DOCS_TOPIC,"description":"Search the user guide, Lua API and Visual Script references. Describe with arguments.query."}
        ]}});
    }
    let Some(name) = args["name"].as_str() else {
        return invalid();
    };
    if name == LUA_TOPIC {
        return describe_lua_reference(map).unwrap_or_else(|| {
            domain_error(
                "invalid_arguments",
                "Describe topic:lua_api with arguments.section as an exact heading or arguments.offset as a nonnegative byte offset. Use one selector at a time.",
            )
        });
    }
    if name == AUTHORING_GUIDES_TOPIC {
        return describe_authoring_guides(map).unwrap_or_else(|| {
            domain_error(
                "invalid_arguments",
                &format!("Use describe with an optional arguments.query string up to {QUERY_LIMIT} characters."),
            )
        });
    }
    if name == DOCS_TOPIC {
        return describe_docs(map).unwrap_or_else(|| {
            domain_error(
                "invalid_arguments",
                &format!(
                    "Describe topic:docs with arguments.query, 1 to {QUERY_LIMIT} characters."
                ),
            )
        });
    }
    if name == COMPONENT_TOPIC {
        return describe_components(map).unwrap_or_else(|| {
            domain_error(
                "invalid_arguments",
                "Describe topic:components with an optional arguments.type such as collider.",
            )
        });
    }
    if matches!(
        name,
        VISUAL_SCRIPT_TOPIC
            | EDITOR_CONTEXT_TOPIC
            | HARBOR_BELL_LIGHTING_TOPIC
            | WALK_CONTROLLER_TOPIC
            | CAMERA_FRAMING_TOPIC
    ) {
        if args["action"] != "describe" || !exact_keys(map, &["action", "name"], &[]) {
            return invalid();
        }
        let result = if name == VISUAL_SCRIPT_TOPIC {
            json!({"name":name,"format":"markdown","content":concat!(
                "To propose a change for review on Linux or Windows, find the asset ID with ",
                "`asset_inspect` and read its original JSON with `visual_script_source_inspect`. ",
                "Call `visual_script_source_propose` with the inspected session, scene revision, ",
                "asset revision and source digest. The creator can open **AI Connection → Review Visual ",
                "Script Change** to read the diff and decide whether to apply it.\n\n",
                // Generated from the compiler's table. A rot-assets test keeps it current.
                include_str!("../../../docs/VISUAL-SCRIPT.md")
            )})
        } else if name == CAMERA_FRAMING_TOPIC {
            json!({"name":name,"format":"json",
                "content":rot_scene::component_catalog::camera_framing_topic()})
        } else if name == EDITOR_CONTEXT_TOPIC {
            json!({"name":name,"format":"markdown",
                "content":include_str!("../../../docs/guide/agent-context.md")})
        } else if name == HARBOR_BELL_LIGHTING_TOPIC {
            json!({"name":name,"format":"markdown",
                "content":include_str!("../../../docs/guide/harbor-bell-lighting.md")})
        } else {
            json!({"name":name,"format":"markdown",
                "content":include_str!("../../../docs/guide/walk-controller.md")})
        };
        return json!({"ok":true,"result":result});
    }
    if let Some(message) = platform_handoff(name) {
        return domain_error("unsupported_platform", message);
    }
    let Some(tool) =
        tool_definition(name).filter(|_| !advertised(name) || args["action"] == "describe")
    else {
        return domain_error(
            "unknown_additional_tool",
            "Use rot_tools list for additional commands or call an advertised tool directly.",
        );
    };
    match args["action"].as_str() {
        Some("describe") => {
            let mut schema = tool["inputSchema"].clone();
            if name == "scene_components_edit" {
                let invalid_selector = || {
                    domain_error("invalid_arguments", "Pass arguments.operation with one exact scene_components_edit operation from tools/list, such as set_script_text. Omit arguments for every operation.")
                };
                if !exact_keys(map, &["action", "name"], &["arguments"]) {
                    return invalid_selector();
                }
                if let Some(arguments) = map.get("arguments") {
                    let Some(options) = arguments
                        .as_object()
                        .filter(|options| exact_keys(options, &[], &["operation"]))
                    else {
                        return invalid_selector();
                    };
                    if let Some(operation) = options.get("operation") {
                        let items = &mut schema["properties"]["edits"]["items"];
                        let Some(selected) = operation.as_str().and_then(|name| {
                            super::component_tools::describe_edit_items(items, name)
                        }) else {
                            return invalid_selector();
                        };
                        *items = selected;
                    }
                }
            } else if name == "scene_prefab" && map.contains_key("arguments") {
                if !exact_keys(map, &["action", "name", "arguments"], &[])
                    || !select_prefab_variant(&mut schema, &args["arguments"])
                {
                    return domain_error(
                        "invalid_arguments",
                        "Pass arguments.action set to variant for variant inputs. Omit arguments for the full scene_prefab schema.",
                    );
                }
            } else if !exact_keys(map, &["action", "name"], &[]) {
                return invalid();
            }
            if !explicit_scene_guards(name) {
                if let Some(required) = schema["required"].as_array_mut() {
                    required.retain(|key| !SCENE_GUARDS.iter().any(|(guard, _)| key == *guard));
                }
            }
            json!({"ok":true,"result":{
                "name":name,"description":tool_description(name),"inputSchema":schema,
                "annotations":tool["annotations"],
                "advertised":advertised(name) && available(name, server.bound_to_editor)
            }})
        }
        Some("call")
            if exact_keys(map, &["action", "name", "arguments"], &[])
                && args["arguments"].is_object() =>
        {
            server.call_tool(name, args["arguments"].clone(), bridge)
        }
        _ => invalid(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_heading_uses_the_same_page_as_its_offset() {
        let mut server = super::super::tests::ready();
        let mut no_editor = |_: &str, _: &Value| panic!("Lua lookup must not open a bridge");
        let mut describe = |arguments: Value| {
            handle(
                &mut server,
                &json!({"action":"describe", "name":LUA_TOPIC, "arguments":arguments}),
                &mut no_editor,
            )
        };
        let heading = "Scenes and time scale";
        let sections = describe(json!({}))["result"]["sections"].clone();
        let sections = sections.as_array().unwrap();
        let offset = sections
            .iter()
            .find(|section| section["title"] == heading)
            .unwrap()["offset"]
            .clone();
        let page = describe(json!({"section":heading}));
        assert_eq!(page["ok"], true);
        assert_eq!(page, describe(json!({"offset":offset})));
        let content = page["result"]["content"].as_str().unwrap();
        assert!(content.starts_with("### Scenes and time scale\n"));
        assert!(content.contains("`host.load_scene("));

        let save_offsets: Vec<_> = sections
            .iter()
            .filter(|section| section["title"] == "Save data")
            .map(|section| section["offset"].clone())
            .collect();
        assert_eq!(save_offsets.len(), 2);
        let ambiguous = describe(json!({"section":"Save data"}));
        assert_eq!(ambiguous["error"]["code"], "ambiguous_section");
        assert_eq!(ambiguous["error"]["offsets"], json!(save_offsets));
        assert_eq!(
            describe(json!({"section":"Unknown Lua heading"}))["error"]["code"],
            "section_not_found"
        );
        for arguments in [
            json!({"section":heading,"offset":0}),
            json!({"section":1}),
            json!({"section":" "}),
        ] {
            assert_eq!(describe(arguments)["error"]["code"], "invalid_arguments");
        }
    }

    #[test]
    fn lua_reference_is_complete_and_keeps_stdio_open() {
        let mut requests = vec![
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":super::super::PROTOCOL,"capabilities":{},
                "clientInfo":{"name":"Lua reference regression","version":"1"}
            }}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        ];
        let describe = |offset| {
            let mut args = json!({"action":"describe","name":LUA_TOPIC});
            if let Some(offset) = offset {
                args["arguments"] = json!({"offset":offset});
            }
            args
        };
        let mut offset = None;
        loop {
            let args = describe(offset);
            let page = describe_lua_reference(args.as_object().unwrap()).unwrap();
            requests.push(
                json!({"jsonrpc":"2.0","id":requests.len(),"method":"tools/call",
                "params":{"name":"rot_tools","arguments":args}}),
            );
            let next_offset = page["result"]["next_offset"].as_u64();
            if let Some(next) = next_offset {
                assert!(next > offset.unwrap_or(0) && next < LUA_REFERENCE.len() as u64);
            } else {
                break;
            }
            offset = next_offset;
        }
        let page_count = requests.len() - 2;
        let invalid_offset = LUA_REFERENCE
            .bytes()
            .position(|byte| byte & 0xc0 == 0x80)
            .unwrap() as u64;
        requests.push(json!({"jsonrpc":"2.0","id":500,"method":"tools/call",
            "params":{"name":"rot_tools","arguments":describe(Some(invalid_offset))}}));
        requests.push(json!({"jsonrpc":"2.0","id":501,"method":"ping"}));

        let input = requests
            .iter()
            .map(|request| format!("{request}\n"))
            .collect::<String>();
        let mut output = Vec::new();
        super::super::run(
            &mut std::io::Cursor::new(input),
            &mut output,
            None,
            super::super::Adapter::default(),
        )
        .unwrap();
        let replies: Vec<Value> = std::str::from_utf8(&output)
            .unwrap()
            .lines()
            .map(|frame| {
                assert!(frame.len() < super::super::MAX_OUTPUT);
                serde_json::from_str(frame).unwrap()
            })
            .collect();
        assert_eq!(replies.len(), page_count + 3);
        let reconstructed = replies[1..=page_count]
            .iter()
            .map(|reply| {
                let page = &reply["result"]["structuredContent"]["result"];
                let content = page["content"].as_str().unwrap();
                assert!(content.len() <= LUA_PAGE_BYTES);
                content
            })
            .collect::<String>();
        assert_eq!(reconstructed, LUA_REFERENCE);
        assert_eq!(
            replies[page_count + 1]["result"]["structuredContent"]["error"]["code"],
            "invalid_arguments"
        );
        assert_eq!(
            replies.last().unwrap(),
            &json!({"jsonrpc":"2.0","id":501,"result":{}})
        );
    }

    #[test]
    fn command_search_is_local_ranked_bounded_and_explicit_about_routes() {
        let mut server = super::super::tests::ready();
        let mut no_editor = |_: &str, _: &Value| panic!("catalog searches must not open a bridge");
        let mut search = |query: Value| {
            handle(
                &mut server,
                &json!({"action":"list","arguments":{"query":query}}),
                &mut no_editor,
            )
        };
        let direct = search(json!("  SCENE_PREFAB  "));
        assert_eq!(direct["result"]["tools"][0]["name"], "scene_prefab");
        assert_eq!(direct["result"]["tools"][0]["advertised"], true);
        let uses = search(json!("Prefab USES"));
        assert_eq!(uses["result"]["tools"][0]["name"], "asset_find_uses");
        assert_eq!(uses["result"]["tools"][0]["advertised"], false);
        let game = search(json!("game camera"));
        assert!(game["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "player_view_inspect"));

        for query in [
            "empty object",
            "point light",
            "create light",
            "box trigger",
            "create collider",
        ] {
            let matches = search(json!(query));
            assert_eq!(matches["result"]["tools"][0]["name"], "scene_group_create");
            assert_eq!(matches["result"]["tools"][0]["advertised"], true);
        }
        let cube = search(json!("create cube"));
        assert_eq!(cube["result"]["tools"][0]["name"], "scene_create");

        let broad = search(json!("scene"));
        assert_eq!(
            broad["result"]["tools"].as_array().unwrap().len(),
            COMMAND_MATCH_LIMIT
        );
        assert!(broad["result"]["match_count"].as_u64().unwrap() > COMMAND_MATCH_LIMIT as u64);
        assert_eq!(search(json!("Scene")), broad);
        assert_eq!(
            search(json!("scene no-such-rot-command"))["result"],
            json!({"tools":[],"match_count":0})
        );
        for invalid in [
            json!(" "),
            json!("---"),
            json!("a".repeat(COMMAND_QUERY_LIMIT + 1)),
            json!(23),
        ] {
            assert_eq!(search(invalid)["error"]["code"], "invalid_arguments");
        }
        for invalid in [json!({}), json!({"query":"prefab","offset":0}), Value::Null] {
            let response = handle(
                &mut server,
                &json!({"action":"list","arguments":invalid}),
                &mut no_editor,
            );
            assert_eq!(response["error"]["code"], "invalid_arguments");
        }
        let catalog = handle(&mut server, &json!({"action":"list"}), &mut no_editor);
        let tools = catalog["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|entry| entry["name"] == "asset_find_uses"));
        assert!(!tools.iter().any(|entry| entry["name"] == "scene_prefab"));
        assert!(catalog["result"]["topics"].is_array());
    }

    #[test]
    fn describes_advertised_component_inspection_without_calling_the_editor() {
        let mut server = super::super::tests::ready();
        let request = |action: &str| json!({"action":action,"name":"scene_components_inspect"});
        let mut local = |_: &str, _: &Value| panic!("component description needs no editor");
        let result = handle(&mut server, &request("describe"), &mut local);
        let definition = tool_definition("scene_components_inspect").unwrap();
        assert_eq!(result["result"]["inputSchema"], definition["inputSchema"]);
        assert_eq!(result["result"]["annotations"]["readOnlyHint"], true);
        assert!(result["result"]["description"]
            .as_str()
            .unwrap()
            .contains("Pass component_id for declared Lua settings."));

        let refused = handle(
            &mut server,
            &json!({"action":"call","name":"scene_components_inspect","arguments":{"object_id":"walker"}}),
            &mut local,
        );
        assert_eq!(refused["error"]["code"], "unknown_additional_tool");
    }

    #[test]
    fn variant_description_selects_the_direct_prefab_fields_locally() {
        let mut server = super::super::tests::ready();
        let name = "scene_prefab";
        let mut local = |_: &str, _: &Value| panic!("prefab descriptions never call the editor");
        let full = handle(
            &mut server,
            &json!({"action":"describe","name":name}),
            &mut local,
        );
        let result = handle(
            &mut server,
            &json!({"action":"describe","name":name,"arguments":{"action":"variant"}}),
            &mut local,
        );
        assert_eq!(result["result"]["advertised"], true);
        let schema = &result["result"]["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["action", "asset_id"]));
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(properties.len(), 5);
        assert_eq!(properties["action"], json!({"const":"variant"}));
        assert_eq!(properties["asset_id"]["maxLength"], 128);
        assert!(properties["asset_id"]["description"]
            .as_str()
            .unwrap()
            .contains("asset_inspect"));
        assert_eq!(properties["name"]["maxLength"], 120);
        for (guard, _) in SCENE_GUARDS {
            assert_eq!(
                properties[guard],
                full["result"]["inputSchema"]["properties"][guard]
            );
        }
        assert_eq!(full["result"]["inputSchema"]["required"], json!(["action"]));
        assert!(full["result"]["inputSchema"]["properties"]["object_id"].is_object());
        assert!(result.to_string().len() < full.to_string().len() / 2);
        for selector in [
            json!(null),
            json!([]),
            json!({}),
            json!({"action":1}),
            json!({"action":"place"}),
            json!({"action":"variant","name":"Night Light"}),
        ] {
            let invalid = handle(
                &mut server,
                &json!({"action":"describe","name":name,"arguments":selector}),
                &mut local,
            );
            assert_eq!(invalid["error"]["code"], "invalid_arguments");
            assert!(invalid["error"]["message"]
                .as_str()
                .unwrap()
                .contains("arguments.action"));
        }
        let refused = handle(
            &mut server,
            &json!({"action":"call","name":name,"arguments":{"action":"variant","asset_id":"lantern"}}),
            &mut local,
        );
        assert_eq!(refused["error"]["code"], "unknown_additional_tool");
    }

    #[test]
    fn variant_description_does_not_change_direct_guard_handling() {
        let mut server = super::super::tests::ready();
        server.observe_guards(&json!({"session_token":"scene", "revision":"9"}));
        let request = json!({"action":"variant", "asset_id":"lantern", "name":"Night Light"});
        let mut checked = false;
        let result = invoke(&mut server, "scene_prefab", request, &mut |name, sent| {
            checked = true;
            assert_eq!(name, "scene_prefab");
            assert_eq!(
                sent,
                &json!({"action":"variant", "asset_id":"lantern", "name":"Night Light",
                "expected_session_token":"scene", "expected_revision":"9"})
            );
            json!({"ok":false,"error":{"code":"approval_required"}})
        });
        assert!(checked);
        assert_eq!(result["error"]["code"], "approval_required");
    }

    #[test]
    fn direct_creation_and_save_describe_the_actual_inputs_without_an_editor() {
        let mut server = super::super::tests::ready();
        let mut local = |_: &str, _: &Value| panic!("a description must stay local");
        let mut describe = |name| {
            handle(
                &mut server,
                &json!({"action":"describe","name":name}),
                &mut local,
            )
        };
        let primitive = describe("scene_create");
        assert_eq!(primitive["result"]["advertised"], true);
        let schema = &primitive["result"]["inputSchema"];
        assert_eq!(schema["required"], json!(["object_id", "name"]));
        assert!(schema["properties"]["primitive"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("cylinder")));
        let group = describe("scene_group_create");
        let schema = &group["result"]["inputSchema"];
        assert_eq!(schema["required"], json!(["object_id", "name"]));
        assert_eq!(schema["properties"]["member_ids"]["type"], "array");
        if cfg!(unix) {
            let save = describe("scene_save");
            let schema = &save["result"]["inputSchema"];
            assert_eq!(
                schema["required"],
                json!([
                    "expected_session_token",
                    "expected_revision",
                    "expected_persistence_token"
                ])
            );
        } else {
            assert_eq!(
                describe("scene_save")["error"]["code"],
                "unsupported_platform"
            );
        }
        assert_eq!(
            describe("no_such_command")["error"]["code"],
            "unknown_additional_tool"
        );

        let refused = handle(
            &mut server,
            &json!({"action":"call","name":"scene_group_create","arguments":{
                "object_id":"lamp","name":"Lamp"
            }}),
            &mut local,
        );
        assert_eq!(refused["error"]["code"], "unknown_additional_tool");
    }

    #[test]
    fn project_player_profile_discovery_rejects_missing_guards_and_invalid_values() {
        let mut server = super::super::tests::ready();
        let mut calls = 0;
        let mut bridge = |_: &str, _: &Value| {
            calls += 1;
            json!({"ok":true,"result":{}})
        };
        let describe = handle(
            &mut server,
            &json!({"action":"describe","name":"project_player_edit"}),
            &mut bridge,
        );
        assert_eq!(
            describe["result"]["inputSchema"]["required"],
            json!([
                "expected_session_token",
                "expected_revision",
                "expected_player_fingerprint",
                "profile"
            ])
        );
        let call = |arguments: Value| json!({"action":"call","name":"project_player_edit","arguments":arguments});
        let valid = json!({
            "expected_session_token":"session",
            "expected_revision":"1",
            "expected_player_fingerprint":"a".repeat(64),
            "profile":{"initial_size":{"width":800,"height":620},"quality":"medium","render_scale":0.5,
                "quality_levels":{"low":{"anti_aliasing":1,"render_scale":0.6,"shadow_resolution":256,"lod_bias":0.5,"light_shafts":"off","screen_reflections":"off"}},
                "pixel_size":{"width":320,"height":180},"saves":{"version":3,"notice_edits":true,"key":"blue"}}
        });
        assert_eq!(
            describe["result"]["inputSchema"]["properties"]["profile"]["properties"]["pixel_size"]
                ["properties"]["width"]["minimum"],
            16
        );
        for (key, malformed) in [
            ("expected_session_token", Value::Null),
            ("expected_player_fingerprint", Value::Null),
            ("profile", json!({"title":null})),
            ("profile", json!({"unknown":true})),
            ("profile", json!({"quality":"ultra"})),
            ("profile", json!({"render_scale":0.4})),
            ("profile", json!({"render_scale":"half"})),
            ("profile", json!({"quality_levels":{"ultra":{}}})),
            (
                "profile",
                json!({"quality_levels":{"low":{"anti_aliasing":3}}}),
            ),
            (
                "profile",
                json!({"quality_levels":{"low":{"shadow_resolution":300}}}),
            ),
            ("profile", json!({"quality_levels":{"high":{"lod_bias":9}}})),
            (
                "profile",
                json!({"quality_levels":{"high":{"light_shafts":"ultra"}}}),
            ),
            (
                "profile",
                json!({"quality_levels":{"high":{"screen_reflections":1}}}),
            ),
            ("profile", json!({"pixel_size":{"width":8,"height":180}})),
            ("profile", json!({"pixel_size":{"width":320,"height":2161}})),
            ("profile", json!({"pixel_size":{"width":320}})),
            ("profile", json!({"pixel_size":[320,180]})),
            ("profile", json!({"saves":{"version":0}})),
            ("profile", json!({"saves":{"version":1.5}})),
            ("profile", json!({"saves":{"versions":2}})),
            ("profile", json!({"saves":{"key":"a\nb"}})),
            ("profile", json!({"saves":{"notice_edits":"yes"}})),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = malformed;
            assert_eq!(
                handle(&mut server, &call(invalid), &mut bridge)["error"]["code"],
                "invalid_arguments"
            );
        }
        assert_eq!(handle(&mut server, &call(valid), &mut bridge)["ok"], true);
        assert_eq!(calls, 1);
    }

    #[test]
    fn project_audio_is_discoverable_and_requires_explicit_guards() {
        let mut server = super::super::tests::ready();
        let listed = handle(
            &mut server,
            &json!({"action":"list"}),
            &mut |_, _| unreachable!(),
        );
        assert!(listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "project_audio_edit"));
        let described = handle(
            &mut server,
            &json!({"action":"describe","name":"project_audio_edit"}),
            &mut |_, _| unreachable!(),
        );
        assert!(described["result"]["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("expected_session_token")));
        // Capturing a snapshot offers `effects`, and does not require it.
        let edits = &described["result"]["inputSchema"]["properties"]["edit"]["oneOf"];
        let capture = edits
            .as_array()
            .unwrap()
            .iter()
            .find(|edit| edit["properties"]["action"]["const"] == "capture_snapshot")
            .unwrap();
        assert_eq!(capture["properties"]["effects"]["type"], "boolean");
        assert_eq!(capture["required"], json!(["action", "name"]));
        let mut args = json!({
            "expected_revision":"0",
            "expected_audio_fingerprint":"a".repeat(64),
            "edit":{"action":"set_volume","bus_id":"music","volume":0.5},
        });
        let call =
            |args: &Value| json!({"action":"call","name":"project_audio_edit","arguments":args});
        let refused = handle(&mut server, &call(&args), &mut |_, _| unreachable!());
        assert_eq!(refused["error"]["code"], "invalid_arguments");
        args["expected_session_token"] = json!("session");
        let forwarded = handle(&mut server, &call(&args), &mut |name, actual| {
            assert_eq!(name, "project_audio_edit");
            assert_eq!(actual, &args);
            json!({"ok":true,"result":{}})
        });
        assert_eq!(forwarded["ok"], true);
    }
    fn invoke(
        server: &mut Server,
        name: &str,
        arguments: Value,
        mut bridge: &mut dyn FnMut(&str, &Value) -> Value,
    ) -> Value {
        let request = json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":name,"arguments":arguments}
        });
        server
            .handle(&serde_json::to_vec(&request).unwrap(), &mut bridge)
            .unwrap()["result"]["structuredContent"]
            .clone()
    }

    #[test]
    fn discovery_topics_are_described_without_an_editor_connection() {
        let mut server = super::super::tests::ready();
        let mut catalog = |args| {
            invoke(&mut server, "rot_tools", args, &mut |_, _| {
                panic!("discovery topics must stay local")
            })
        };
        let listing = catalog(json!({"action":"list"}));
        let topics = listing["result"]["topics"].as_array().unwrap();
        for name in [
            LUA_TOPIC,
            COMPONENT_TOPIC,
            VISUAL_SCRIPT_TOPIC,
            EDITOR_CONTEXT_TOPIC,
            HARBOR_BELL_LIGHTING_TOPIC,
            WALK_CONTROLLER_TOPIC,
            CAMERA_FRAMING_TOPIC,
            AUTHORING_GUIDES_TOPIC,
            DOCS_TOPIC,
        ] {
            assert!(topics.iter().any(|topic| topic["name"] == name));
            let refused = catalog(json!({"action":"call","name":name,"arguments":{}}));
            assert_eq!(refused["error"]["code"], "invalid_arguments");
        }
        let docs = catalog(json!({"action":"describe","name":DOCS_TOPIC,
            "arguments":{"query":"rigid body"}}));
        let first = &docs["result"]["content"]["entries"][0];
        assert_eq!(first["page"], "docs/guide/components.md");
        assert_eq!(first["anchor"], "rigid-body");
        assert!(!first["snippet"].as_str().unwrap().is_empty());
        for refused in [
            json!({"action":"describe","name":DOCS_TOPIC}),
            json!({"action":"describe","name":DOCS_TOPIC,"arguments":{"query":" "}}),
            json!({"action":"describe","name":DOCS_TOPIC,"arguments":{"page":"x"}}),
        ] {
            assert_eq!(catalog(refused)["error"]["code"], "invalid_arguments");
        }
        let context = catalog(json!({"action":"describe","name":EDITOR_CONTEXT_TOPIC}));
        assert_eq!(context["result"]["format"], "markdown");
        assert!(context["result"]["content"]
            .as_str()
            .unwrap()
            .contains("scene_inspect"));
        let lighting = catalog(json!({"action":"describe","name":HARBOR_BELL_LIGHTING_TOPIC}));
        assert_eq!(lighting["result"]["format"], "markdown");
        let guide = lighting["result"]["content"].as_str().unwrap();
        assert!(guide.contains("Cool overcast coast") && guide.contains("Warm low sun"));
        let components = catalog(json!({"action":"describe","name":COMPONENT_TOPIC}));
        let layer = &components["result"]["object_fields"]["layer"];
        assert_eq!(layer["default"], "Default");
        assert_eq!(layer["edit"], "scene_components_edit set_layer");
        let visual = catalog(json!({"action":"describe","name":VISUAL_SCRIPT_TOPIC}));
        assert_eq!(visual["result"]["format"], "markdown");
        let visual = visual["result"]["content"].as_str().unwrap();
        assert!(visual.contains("`do: rotate`") && visual.contains("`on: trigger_enter`"));
        assert!(
            visual.contains("`visual_script_source_propose`") && visual.contains("AI Connection")
        );
        let lua = catalog(json!({"action":"describe","name":LUA_TOPIC}));
        assert_eq!(lua["result"]["format"], "markdown");
        let sections = lua["result"]["sections"].as_array().unwrap();
        let section = |title: &str| {
            sections
                .iter()
                .find(|section| section["title"] == title)
                .unwrap()["offset"]
                .clone()
        };
        let scene_api = catalog(json!({"action":"describe","name":LUA_TOPIC,
            "arguments":{"offset":section("Scenes and time scale")}}));
        assert!(scene_api["result"]["content"]
            .as_str()
            .unwrap()
            .contains("`host.load_scene("));
        let attach_api = catalog(json!({"action":"describe","name":LUA_TOPIC,
            "arguments":{"offset":section("Attach a file through MCP")}}));
        let reference = attach_api["result"]["content"].as_str().unwrap();
        let (_, example) = reference.split_once("```json\n").unwrap();
        let (example, _) = example.split_once("\n```").unwrap();
        let attach: Value = serde_json::from_str(example).unwrap();
        assert!(super::super::component_tools::valid(
            "scene_components_edit",
            &json!({
                "expected_session_token":"owner", "expected_revision":"2", "edits":[attach]
            })
        ));
        let edit = catalog(json!({"action":"describe","name":"scene_components_edit"}));
        let properties = &edit["result"]["inputSchema"]["properties"]["edits"]["items"]["oneOf"][0]
            ["properties"]["component"]["properties"];
        assert_eq!(
            properties["start_playback"]["oneOf"][1]["required"],
            json!(["type", "action_id"])
        );
        let state = &properties["state_machine"]["properties"]["states"]["items"];
        assert_eq!(state["anyOf"][0]["required"], json!(["clip"]));
        let blend = &state["properties"]["blend"]["anyOf"][0]["properties"];
        assert_eq!(blend["children"]["minItems"], 2);
        assert_eq!(
            blend["children"]["items"]["required"],
            json!(["clip", "threshold"])
        );
        let events = &state["properties"]["events"]["items"];
        assert_eq!(events["required"], json!(["name", "time"]));
        assert_eq!(events["properties"]["time"]["maximum"], 1);

        let components = catalog(json!({"action":"describe","name":COMPONENT_TOPIC}));
        assert!(components["result"]["components"]["rigid_body"].is_object());
        assert_eq!(
            components["result"]["components"]["particle_system"]["shape"]["types"],
            json!(["cone", "sphere", "box"])
        );
        assert!(super::super::component_tools::valid(
            "scene_components_edit",
            &json!({
                "expected_session_token":"owner", "expected_revision":"2", "edits":[{
                    "operation":"add", "object_id":"emitter", "component":{
                        "id":"sparks", "enabled":true, "type":"particle_system",
                        "shape":{"type":"sphere","radius":0.5}, "start_speed":[1.0,3.0]
                    }
                }]
            })
        ));
    }

    #[test]
    fn describes_one_component_from_the_same_local_catalog() {
        let mut server = super::super::tests::ready();
        let mut local = |_: &str, _: &Value| panic!("the component reference must stay local");
        let full = handle(
            &mut server,
            &json!({"action":"describe","name":COMPONENT_TOPIC}),
            &mut local,
        );
        assert!(full["result"]["object_fields"]["layer"].is_object());
        let mut scoped = |arguments: Value| {
            handle(
                &mut server,
                &json!({"action":"describe","name":COMPONENT_TOPIC,"arguments":arguments}),
                &mut local,
            )
        };
        for kind in ["collider", "light", "camera"] {
            let result = scoped(json!({"type":kind}));
            let fields = &full["result"]["components"][kind];
            assert!(fields.is_object());
            assert_eq!(result["ok"], true);
            assert_eq!(result["result"]["name"], COMPONENT_TOPIC);
            assert_eq!(result["result"]["components"], json!({(kind):fields}));
            let add = &result["result"]["add"];
            assert_eq!(add["tool"], "scene_components_edit");
            assert_eq!(add["arguments_template"]["edits"][0]["operation"], "add");
            assert_eq!(
                add["arguments_template"]["edits"][0]["component"]["type"],
                kind
            );
        }
        assert!(full["result"].get("add").is_none());

        let collider = scoped(json!({"type":"collider"}));
        let mut arguments = collider["result"]["add"]["arguments_template"].clone();
        arguments["expected_session_token"] = json!("project-scene");
        arguments["expected_revision"] = json!("7");
        arguments["edits"][0]["object_id"] = json!("gate-trigger");
        let component = arguments["edits"][0]["component"].as_object_mut().unwrap();
        component.insert("id".into(), json!("gate-sensor"));
        component.insert("role".into(), json!("sensor"));
        component.insert("offset".into(), json!([0, 1, 0]));
        component.insert(
            "shape".into(),
            json!({"type":"box","half_extents":[1, 1, 0.5]}),
        );
        assert!(super::super::component_tools::valid(
            "scene_components_edit",
            &arguments
        ));

        let unknown = scoped(json!({"type":"box_collider"}));
        assert_eq!(unknown["error"]["code"], "unknown_component_type");
        assert!(unknown["error"]["message"]
            .as_str()
            .unwrap()
            .contains("collider"));
        for malformed in [
            json!({}),
            json!({"type":" "}),
            json!({"type":3}),
            json!({"type":"collider","offset":0}),
        ] {
            assert_eq!(scoped(malformed)["error"]["code"], "invalid_arguments");
        }
    }

    #[test]
    fn authoring_guide_describe_searches_the_shared_index_without_editor_access() {
        let mut server = super::super::tests::ready();
        let mut catalog = |args| {
            invoke(&mut server, "rot_tools", args, &mut |_, _| {
                panic!("the authoring index must stay local")
            })
        };
        let describe = |arguments: Value| json!({"action":"describe","name":AUTHORING_GUIDES_TOPIC,"arguments":arguments});
        let all = catalog(json!({"action":"describe","name":AUTHORING_GUIDES_TOPIC}));
        assert_eq!(all["ok"], true);
        assert_eq!(all["result"]["format"], "json");
        assert_eq!(all["result"]["content"]["entries"], json!(search("")));
        assert_eq!(catalog(describe(json!({}))), all);
        assert_eq!(catalog(describe(json!({"query":" \t"}))), all);

        let query = "MOVEMENT and camera";
        let matches = catalog(describe(json!({"query":query})));
        let entries = &matches["result"]["content"]["entries"];
        assert_eq!(entries, &json!(search(query)));
        assert_eq!(entries[0]["topic"], WALK_CONTROLLER_TOPIC);
        assert_eq!(entries[1]["topic"], CAMERA_FRAMING_TOPIC);
        assert_eq!(entries.as_array().unwrap().len(), 2);
        assert!(entries[0].get("terms").is_none());
        let unknown = catalog(describe(json!({"query":"fireworks"})));
        assert_eq!(unknown["result"]["content"]["entries"], json!([]));

        for malformed in [
            describe(Value::Null),
            describe(json!({"query":22})),
            describe(json!({"query":"movement","scene":"example"})),
            describe(json!({"query":"é".repeat(QUERY_LIMIT + 1)})),
            json!({"name":AUTHORING_GUIDES_TOPIC}),
            json!({"action":"describe","name":AUTHORING_GUIDES_TOPIC,"query":"movement"}),
            json!({"action":"describe","name":WALK_CONTROLLER_TOPIC,"arguments":{"query":"move"}}),
        ] {
            assert_eq!(catalog(malformed)["error"]["code"], "invalid_arguments");
        }
    }

    #[test]
    fn component_edit_describe_selects_every_advertised_operation_without_editor_access() {
        let mut server = super::super::tests::ready();
        let mut describe = |args| {
            invoke(&mut server, "rot_tools", args, &mut |_, _| {
                panic!("component edit descriptions must stay local")
            })
        };
        let name = "scene_components_edit";
        let full = describe(json!({"action":"describe","name":name}));
        assert_eq!(full["ok"], true);
        assert_eq!(
            full,
            describe(json!({"action":"describe","name":name,"arguments":{}}))
        );
        let schema = &full["result"]["inputSchema"];
        let variants = schema["properties"]["edits"]["items"]["oneOf"]
            .as_array()
            .unwrap();
        let mut names = Vec::new();
        for variant in variants {
            let operation = &variant["properties"]["operation"];
            let operations = operation["enum"]
                .as_array()
                .map_or_else(|| std::slice::from_ref(&operation["const"]), Vec::as_slice);
            for operation in operations {
                names.push(operation.clone());
                let selected = describe(json!({"action":"describe","name":name,
                    "arguments":{"operation":operation}}));
                let mut expected = full.clone();
                let items = &mut expected["result"]["inputSchema"]["properties"]["edits"]["items"];
                *items = variant.clone();
                items["properties"]["operation"] = json!({"const":operation});
                assert_eq!(selected, expected, "{operation}");
            }
        }
        let listed = super::super::listed(false);
        let edit = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap();
        assert_eq!(
            edit["inputSchema"]["properties"]["edits"]["items"]["properties"]["operation"]["enum"],
            json!(names)
        );
        for invalid in [
            json!(null),
            json!([]),
            json!({"operation":42}),
            json!({"operation":""}),
            json!({"operation":"unknown"}),
            json!({"op":"set_script_text"}),
            json!({"operation":"set_script_text","editor":"current"}),
        ] {
            let reply = describe(json!({"action":"describe","name":name,"arguments":invalid}));
            assert_eq!(reply["error"]["code"], "invalid_arguments");
            assert!(reply["error"]["message"]
                .as_str()
                .unwrap()
                .contains("arguments.operation"));
        }
    }

    #[test]
    fn script_text_and_text_list_use_the_same_guarded_write_route() {
        let mut server = super::super::tests::ready();
        for (operation, value, invalid) in [
            ("set_script_text", json!("medium"), json!(["medium"])),
            (
                "set_script_text_list",
                json!(["medium", "high"]),
                json!(["medium", 1]),
            ),
        ] {
            let mut args = json!({"expected_session_token":"project-scene","expected_revision":7,
                "expected_asset_revision":9,"edits":[{"operation":operation,"object_id":"low",
                "component_id":"low-script","name":"level","value":value}]});
            let mut expected = args.clone();
            expected["expected_revision"] = json!("7");
            expected["expected_asset_revision"] = json!("9");
            let receipt = json!({"ok":false,"error":{"code":"approval_required"}});
            let reply = invoke(
                &mut server,
                "scene_components_edit",
                args.clone(),
                &mut |name, sent| {
                    assert_eq!(name, "scene_components_edit");
                    assert_eq!(sent, &expected);
                    receipt.clone()
                },
            );
            assert_eq!(reply, receipt);
            args["edits"][0]["value"] = invalid;
            let refused = invoke(&mut server, "scene_components_edit", args, &mut |_, _| {
                panic!("wrong value type must be rejected before forwarding")
            });
            assert_eq!(refused["error"]["code"], "invalid_arguments");
        }
    }

    #[test]
    fn camera_framing_topic_serves_the_shared_examples_and_a_valid_replacement() {
        use rot_scene::component_scene::ThirdPersonFollowView;
        let mut server = super::super::tests::ready();
        let topic = invoke(
            &mut server,
            "rot_tools",
            json!({"action":"describe","name":CAMERA_FRAMING_TOPIC}),
            &mut |_, _| panic!("a discovery topic reads no project data"),
        );
        let content = &topic["result"]["content"];
        assert_eq!(content["field"], "view.arm_distance");
        let examples = content["examples"].as_array().unwrap();
        assert_eq!(
            examples.len(),
            ThirdPersonFollowView::FRAMING_EXAMPLES.len()
        );
        for (served, shared) in examples.iter().zip(ThirdPersonFollowView::FRAMING_EXAMPLES) {
            assert_eq!(served["name"], shared.name);
            assert_eq!(served["arm_distance"], json!(shared.arm_distance));
        }
        let route = content["route"].to_string();
        for step in [
            "scene_components_inspect",
            "scene_components_edit",
            "stale_revision",
        ] {
            assert!(route.contains(step), "{step}");
        }
        // The route's replacement keeps every other field of a populated camera.
        let component = json!({
            "id":"chase-view","enabled":true,"type":"camera","priority":7,
            "output":{"type":"viewport","rect":[0.0,0.0,0.5,1.0],"primary":true,"order":0},
            "view":{"type":"third_person_follow","target":"cart","pivot_height":1.25,
                "arm_distance":examples[1]["arm_distance"],"elevation_degrees":0.0,
                "vertical_fov_degrees":55.0,"probe_radius":0.25,"recovery_speed":3.0,
                "look_yaw_action":"look_x","look_pitch_action":"look_y"}
        });
        assert!(super::super::component_tools::valid(
            "scene_components_edit",
            &json!({"expected_session_token":"owner","expected_revision":"2","edits":[
                {"operation":"replace","object_id":"chase","component":component}
            ]})
        ));
    }

    #[test]
    fn additional_commands_share_direct_call_validation_and_authority_path() {
        let mut server = super::super::tests::ready();
        let mut local = |_: &str, _: &Value| panic!("catalog must stay local");
        let list = invoke(
            &mut server,
            "rot_tools",
            json!({"action":"list"}),
            &mut local,
        );
        let names = list["result"]["tools"].as_array().unwrap();
        assert!(names.iter().any(|tool| tool["name"] == "scene_display_set"));
        assert!(names
            .iter()
            .all(|tool| !advertised(tool["name"].as_str().unwrap())));
        let description = invoke(
            &mut server,
            "rot_tools",
            json!({"action":"describe","name":"scene_display_set"}),
            &mut local,
        );
        assert_eq!(description["result"]["inputSchema"]["required"], json!([]));
        assert_eq!(description["result"]["advertised"], false);
        let primitive = invoke(
            &mut server,
            "rot_tools",
            json!({"action":"describe","name":"scene_primitive"}),
            &mut local,
        );
        assert!(primitive["result"]["description"]
            .as_str()
            .unwrap()
            .contains("radius 0.5 and height 2 along +Y"));
        let mut args = json!({
            "expected_session_token":"owner","expected_revision":2,
            "display":{"type":"legacy_sdr"}
        });
        let response = json!({"ok":false,"error":{"code":"approval_required"}});
        let mut bridge = |name: &str, forwarded: &Value| {
            assert_eq!(name, "scene_display_set");
            assert_eq!(forwarded["expected_revision"], "2");
            assert_eq!(forwarded["display"], json!({"type":"legacy_sdr"}));
            response.clone()
        };
        assert_eq!(
            invoke(&mut server, "scene_display_set", args.clone(), &mut bridge),
            response
        );
        assert_eq!(
            invoke(
                &mut server,
                "rot_tools",
                json!({"action":"call","name":"scene_display_set","arguments":args}),
                &mut bridge,
            ),
            response
        );
        args["display"] = json!({"type":"surface_hdr","exposure_stops":99});
        let refusal = invoke(
            &mut server,
            "rot_tools",
            json!({"action":"call","name":"scene_display_set","arguments":args}),
            &mut local,
        );
        assert_eq!(refusal["error"]["code"], "invalid_arguments");
    }
}
