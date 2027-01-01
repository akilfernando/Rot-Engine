use std::collections::BTreeSet;

use mlua::{HookTriggers, VmState};

use super::component_edits::{ColliderHandle, DecalHandle};
use super::lens_flare::LensFlareHandle;
use super::light_2d::Light2dHandle;
use super::*;

const REFERENCE: &str = include_str!("../../../docs/LUA-API.md");

#[test]
fn registered_lua_api_members_are_documented() -> mlua::Result<()> {
    let lua = Lua::new();
    let members = Rc::new(RefCell::new(BTreeSet::new()));
    let captured = Rc::clone(&members);
    // The public host proxy and mlua userdata use closures for lookup. Read
    // their registration tables while the generators still have them as locals.
    lua.set_hook(HookTriggers::ON_RETURNS, move |_, frame| {
        let keys = match frame.source().source.as_deref() {
            Some("=rot_component_host_index") => &["backing"][..],
            Some("=__mlua_index") => &["field_getters", "__index", "methods"][..],
            Some("=__mlua_newindex") => &["field_setters"][..],
            _ => return Ok(VmState::Continue),
        };
        for index in 1.. {
            let Some((name, value)) = frame.local(index)? else {
                break;
            };
            let Value::Table(table) = value else {
                continue;
            };
            if !keys.contains(&name.as_str()) {
                continue;
            }
            let separator = if matches!(name.as_str(), "__index" | "methods") {
                ':'
            } else {
                '.'
            };
            for entry in table.pairs::<String, Value>() {
                let (key, _) = entry?;
                captured.borrow_mut().insert((separator, key));
            }
        }
        Ok(VmState::Continue)
    })?;

    let check = |prefix| {
        let captured = std::mem::take(&mut *members.borrow_mut());
        assert!(!captured.is_empty(), "no registered members for {prefix}");
        for (separator, key) in captured {
            let end = if separator == ':'
                || prefix == "host"
                    && !matches!(
                        key.as_str(),
                        "self"
                            | "ui"
                            | "globals"
                            | "audio"
                            | "save"
                            | "locale"
                            | "net"
                            | "quality"
                            | "window"
                            | "post"
                            | "wind"
                            | "shader"
                            | "debug"
                            | "profile"
                            | "commands"
                            | "nav"
                            | "ai"
                            | "vars"
                            | "assets"
                    ) {
                '('
            } else {
                '`'
            };
            assert!(
                REFERENCE.contains(&format!("| `{prefix}{separator}{key}{end}")),
                "docs/LUA-API.md needs a signature for {prefix}{separator}{key}"
            );
        }
    };

    let cache = ComponentEngineCache::new(&lua)?;
    let outside_callback = cache
        .host_table(true, true)
        .get::<Value>("self")
        .unwrap_err();
    assert!(outside_callback
        .to_string()
        .contains("host access requires an active Script callback"));
    members.borrow_mut().insert(('.', "self".into()));
    assert!(cache
        .host_table(true, true)
        .get::<Value>("globals")
        .is_err());
    members.borrow_mut().insert(('.', "globals".into()));
    check("host");
    for namespace in [
        "ui", "audio", "save", "locale", "net", "quality", "debug", "nav", "ai", "window", "wind",
        "shader", "vars", "assets",
    ] {
        let table: Table = cache.host_table(true, true).get(namespace)?;
        let backing: Table = table.metatable().unwrap().raw_get("__index")?;
        for entry in backing.pairs::<String, Value>() {
            let (key, value) = entry?;
            // A value such as `host.net.play_player` is documented without
            // parentheses.
            let end = if matches!(value, Value::Function(_)) {
                '('
            } else {
                '`'
            };
            assert!(
                REFERENCE.contains(&format!("| `host.{namespace}.{key}{end}")),
                "docs/LUA-API.md needs a row for host.{namespace}.{key}"
            );
        }
    }

    let check_userdata = |handle: AnyUserData, name: &'static str| -> mlua::Result<()> {
        if let Value::Table(methods) = handle.metatable()?.get("__index")? {
            for entry in methods.pairs::<String, Value>() {
                let (key, _) = entry?;
                members.borrow_mut().insert((':', key));
            }
        }
        check(name);
        Ok(())
    };
    each_handle(&lua, check_userdata)?;
    // An AnimationPlayer is a Timeline handle: each documented Timeline
    // member has its AnimationPlayer row.
    for line in REFERENCE.lines() {
        if let Some(rest) = line.strip_prefix("| `Timeline") {
            let member = rest.split('`').next().unwrap_or_default();
            assert!(
                REFERENCE.contains(&format!("| `AnimationPlayer{member}`")),
                "docs/LUA-API.md needs a signature for AnimationPlayer{member}"
            );
        }
    }
    Ok(())
}

/// Create one of every handle Lua scripts get, in turn, with its name.
fn each_handle(
    lua: &Lua,
    mut each: impl FnMut(AnyUserData, &'static str) -> mlua::Result<()>,
) -> mlua::Result<()> {
    macro_rules! check_handle {
        ($handle:ident, $name:literal) => {
            each(
                lua.create_userdata($handle {
                    session: Weak::new(),
                    id: String::new(),
                })?,
                $name,
            )?
        };
    }
    macro_rules! check_removable {
        ($handle:ident, $name:literal) => {
            each(
                lua.create_userdata($handle {
                    session: Weak::new(),
                    id: String::new(),
                    owner: String::new(),
                })?,
                $name,
            )?
        };
    }
    check_handle!(ObjectHandle, "Object");
    check_removable!(LightHandle, "Light");
    check_removable!(MeshRendererHandle, "MeshRenderer");
    check_removable!(ColliderHandle, "Collider");
    check_removable!(DecalHandle, "Decal");
    check_removable!(LensFlareHandle, "LensFlare");
    check_removable!(Light2dHandle, "Light2D");
    check_handle!(CameraHandle, "Camera");
    check_removable!(RigidBodyHandle, "RigidBody");
    check_handle!(CharacterControllerHandle, "CharacterController");
    check_handle!(AnimatorHandle, "Animator");
    check_handle!(NavAgentHandle, "NavAgent");
    check_handle!(TimelineHandle, "Timeline");
    check_handle!(JointHandle, "Joint");
    each(
        lua.create_userdata(crate::lua_gamepad::GamepadHandle { slot: 0 })?,
        "Gamepad",
    )?;
    each(
        lua.create_userdata(super::source_audio::AudioSourceHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "AudioSource",
    )?;
    each(
        lua.create_userdata(super::particles::ParticleHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "ParticleSystem",
    )?;
    each(
        lua.create_userdata(super::ribbons::LineHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "LineRenderer",
    )?;
    each(
        lua.create_userdata(super::ribbons::TrailHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "TrailRenderer",
    )?;
    each(
        lua.create_userdata(super::sprites::SpriteHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "SpriteRenderer",
    )?;
    each(
        lua.create_userdata(super::tilemap::TilemapHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "Tilemap",
    )?;
    each(
        lua.create_userdata(super::water::WaterHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "Water",
    )?;
    each(
        lua.create_userdata(super::force_volume::handle_for_docs())?,
        "ForceVolume",
    )?;
    each(
        lua.create_userdata(super::breaks::breakable_for_docs())?,
        "Breakable",
    )?;
    each(lua.create_userdata(super::path::handle_for_docs())?, "Path")?;
    each(
        lua.create_userdata(super::target_group::handle_for_docs())?,
        "TargetGroup",
    )?;
    each(
        lua.create_userdata(super::two_bone_ik::TwoBoneIkHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "TwoBoneIk",
    )?;
    each(
        lua.create_userdata(super::look_at::LookAtHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "LookAt",
    )?;
    each(
        lua.create_userdata(super::behavior_tree::BehaviorTreeHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "BehaviorTree",
    )?;
    each(
        lua.create_userdata(super::nav_area::handle_for_docs())?,
        "NavArea",
    )?;
    each(
        lua.create_userdata(super::nav_area::obstacle_for_docs())?,
        "NavObstacle",
    )?;
    each(
        lua.create_userdata(super::vehicle::VehicleHandle {
            session: Weak::new(),
            id: String::new(),
        })?,
        "Vehicle",
    )?;
    each(
        lua.create_userdata(super::script_calls::ScriptHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
            name: String::new(),
            object_name: String::new(),
        })?,
        "Script",
    )?;
    each(
        lua.create_userdata(crate::lua_assets::handle_for_docs())?,
        "Asset",
    )?;
    each(
        lua.create_userdata(crate::lua_curve::CurveHandle(
            rot_scene::CurvePreset::Linear.curve(),
        ))?,
        "Curve",
    )?;
    for kind in [
        "UiText",
        "UiImage",
        "UiButton",
        "UiSlider",
        "UiToggle",
        "UiInputField",
        "UiLayout",
        "UiDropdown",
        "UiRect",
    ] {
        each(super::game_ui::documentation_handle(lua, kind)?, kind)?;
    }
    Ok(())
}

/// The runtime field table against the Lua API: every entry's getter and
/// setter is registered on its handle, and every setter a component handle
/// registers either has an entry or is on the explained `NOT_FIELDS` list.
#[test]
fn every_lua_setter_has_a_runtime_field_or_a_reason() -> mlua::Result<()> {
    use rot_assets::runtime_fields::{Setter, NOT_FIELDS, RUNTIME_FIELDS};
    let lua = Lua::new();
    // (getter '.', method ':', assigned '=') per member, as the docs test reads them.
    let members = Rc::new(RefCell::new(BTreeSet::new()));
    let captured = Rc::clone(&members);
    lua.set_hook(HookTriggers::ON_RETURNS, move |_, frame| {
        let keys: &[(&str, char)] = match frame.source().source.as_deref() {
            Some("=__mlua_index") => &[("field_getters", '.'), ("__index", ':'), ("methods", ':')],
            Some("=__mlua_newindex") => &[("field_setters", '=')],
            _ => return Ok(VmState::Continue),
        };
        for index in 1.. {
            let Some((name, value)) = frame.local(index)? else {
                break;
            };
            let Value::Table(table) = value else {
                continue;
            };
            let Some((_, mark)) = keys.iter().find(|(key, _)| *key == name.as_str()) else {
                continue;
            };
            for entry in table.pairs::<String, Value>() {
                let (key, _) = entry?;
                captured.borrow_mut().insert((*mark, key));
            }
        }
        Ok(VmState::Continue)
    })?;
    let mut handles: BTreeMap<&'static str, BTreeSet<(char, String)>> = BTreeMap::new();
    each_handle(&lua, |handle, name| {
        if let Value::Table(methods) = handle.metatable()?.get("__index")? {
            for entry in methods.pairs::<String, Value>() {
                let (key, _) = entry?;
                members.borrow_mut().insert((':', key));
            }
        }
        handles.insert(name, std::mem::take(&mut *members.borrow_mut()));
        Ok(())
    })?;
    // An Animation Player is a Timeline handle.
    let timeline = handles["Timeline"].clone();
    handles.insert("AnimationPlayer", timeline);

    for entry in RUNTIME_FIELDS {
        let at = format!("{}.{}", entry.component, entry.field);
        let members = handles
            .get(entry.lua_kind)
            .unwrap_or_else(|| panic!("{at}: no Lua handle {}", entry.lua_kind));
        assert!(
            members.contains(&('.', entry.read.to_owned())),
            "{at}: {}.{} is not a getter",
            entry.lua_kind,
            entry.read
        );
        let setter = match entry.write {
            Setter::Method(method) => (':', method.to_owned()),
            Setter::Assign => ('=', entry.read.to_owned()),
        };
        assert!(
            members.contains(&setter),
            "{at}: {setter:?} is not a setter"
        );
    }
    // Object, Script, Gamepad and Curve are not components.
    for (kind, members) in &handles {
        if matches!(*kind, "Object" | "Script" | "Gamepad" | "Curve") {
            continue;
        }
        for (mark, name) in members {
            let assigned = match mark {
                ':' if name.starts_with("set") => false,
                '=' => true,
                _ => continue,
            };
            let covered = RUNTIME_FIELDS.iter().any(|entry| {
                entry.lua_kind == *kind
                    && match entry.write {
                        Setter::Method(method) => !assigned && method == name,
                        Setter::Assign => assigned && entry.read == name,
                    }
            });
            let excused = NOT_FIELDS
                .iter()
                .any(|(known, setter, _)| known == kind && setter == name);
            assert!(
                covered != excused,
                "{kind} {name}: needs a runtime field or a NOT_FIELDS reason, not both or neither"
            );
        }
    }
    // Every reason names a setter that exists.
    for (kind, setter, _) in NOT_FIELDS {
        let members = &handles[kind];
        assert!(
            members.contains(&(':', (*setter).to_owned()))
                || members.contains(&('=', (*setter).to_owned())),
            "NOT_FIELDS names {kind} {setter}, which Lua does not have"
        );
    }
    Ok(())
}
