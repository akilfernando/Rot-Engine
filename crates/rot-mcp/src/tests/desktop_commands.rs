//! Check both kinds of client against the editor's platform-specific dispatch.
use super::*;

const COMMANDS: [(&str, bool, bool); 9] = [
    ("scene_save", true, cfg!(unix)),
    ("scene_persistence_inspect", true, cfg!(unix)),
    ("asset_import", true, cfg!(target_os = "linux")),
    ("asset_refresh", true, cfg!(target_os = "linux")),
    ("asset_texture_settings", false, cfg!(target_os = "linux")),
    ("asset_import_scale", false, cfg!(target_os = "linux")),
    (
        "terrain_create",
        false,
        cfg!(any(target_os = "linux", windows)),
    ),
    (
        "terrain_sculpt",
        false,
        cfg!(any(target_os = "linux", windows)),
    ),
    (
        "terrain_settings",
        false,
        cfg!(any(target_os = "linux", windows)),
    ),
];

fn catalog(server: &mut Server, args: Value) -> Value {
    request(
        server,
        "tools/call",
        json!({"name":"rot_tools","arguments":args}),
    )["result"]["structuredContent"]
        .take()
}

fn contains(list: &Value, name: &str) -> bool {
    list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["name"] == name)
}

#[test]
fn listings_search_and_describe_match_this_editor() {
    for bound in [true, false] {
        let mut server = ready();
        server.bound_to_editor = bound;
        let root = request(&mut server, "tools/list", json!({}));
        let extra = catalog(&mut server, json!({"action":"list"}));
        for (name, direct, supported) in COMMANDS.into_iter().chain([
            ("asset_inspect", true, true),
            ("scene_mesh", true, true),
            ("scene_model_place", true, true),
            ("scene_undo", true, true),
            ("asset_find_uses", false, true),
            ("creation_build_request", false, true),
        ]) {
            assert_eq!(
                contains(&root["result"], name),
                supported && direct,
                "{name} direct"
            );
            assert_eq!(
                contains(&extra["result"], name),
                supported && !direct,
                "{name} additional"
            );
            let search = catalog(
                &mut server,
                json!({"action":"list","arguments":{"query":name}}),
            );
            assert_eq!(
                contains(&search["result"], name),
                supported,
                "{name} search"
            );
            let info = catalog(&mut server, json!({"action":"describe","name":name}));
            if supported {
                assert_eq!(info["result"]["advertised"], direct, "{name} {info}");
                assert!(info["result"]["inputSchema"].is_object());
            } else {
                assert_eq!(
                    info["error"]["code"], "unsupported_platform",
                    "{name} {info}"
                );
                assert!(info["result"].is_null());
            }
        }
    }
}

#[test]
#[cfg(not(target_os = "linux"))]
fn cached_commands_hand_off_locally_and_leave_the_next_edit_pinned() {
    for bound in [true, false] {
        let mut server = ready();
        server.bound_to_editor = bound;
        let original = [json!("session"), json!("8")];
        for (name, _, supported) in COMMANDS {
            if supported {
                continue;
            }
            for pins in [None, Some(original.clone())] {
                server.scene_guards.clone_from(&pins);
                // request() panics on bridge access, including automatic scene inspection.
                let direct = request(
                    &mut server,
                    "tools/call",
                    json!({"name":name,"arguments":{}}),
                );
                let response = &direct["result"]["structuredContent"];
                assert_eq!(
                    response["error"]["code"], "unsupported_platform",
                    "{name}: {response}"
                );
                assert_eq!(response["ok"], false);
                assert!(response["error"]["message"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty()));
                for args in [
                    json!({"action":"describe","name":name}),
                    json!({"action":"call","name":name,"arguments":{}}),
                ] {
                    assert_eq!(catalog(&mut server, args), *response, "{name}");
                }
                assert_eq!(server.scene_guards, pins);
            }
        }
        let result = server.call_tool("scene_undo", json!({}), &mut |op, args| {
            assert_eq!(op, "scene_undo");
            assert_eq!(
                args,
                &json!({"expected_session_token":"session","expected_revision":"8"})
            );
            json!({"ok":true,"result":{"session_token":"session","revision":"9"}})
        });
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(server.scene_guards, Some([json!("session"), json!("9")]));
    }
}
