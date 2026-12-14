use std::collections::BTreeSet;

use mlua::{HookTriggers, VmState};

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
                            | "debug"
                            | "nav"
                            | "vars"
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
        "ui", "audio", "save", "locale", "net", "quality", "debug", "nav", "window", "wind", "vars",
    ] {
        let table: Table = cache.host_table(true, true).get(namespace)?;
        let backing: Table = table.metatable().unwrap().raw_get("__index")?;
        for entry in backing.pairs::<String, Value>() {
            let (key, _) = entry?;
            assert!(REFERENCE.contains(&format!("| `host.{namespace}.{key}(")));
        }
    }

    let check_userdata = |handle: AnyUserData, name| -> mlua::Result<()> {
        if let Value::Table(methods) = handle.metatable()?.get("__index")? {
            for entry in methods.pairs::<String, Value>() {
                let (key, _) = entry?;
                members.borrow_mut().insert((':', key));
            }
        }
        check(name);
        Ok(())
    };
    macro_rules! check_handle {
        ($handle:ident, $name:literal) => {
            check_userdata(
                lua.create_userdata($handle {
                    session: Weak::new(),
                    id: String::new(),
                })?,
                $name,
            )?
        };
    }
    check_handle!(ObjectHandle, "Object");
    check_handle!(LightHandle, "Light");
    check_handle!(MeshRendererHandle, "MeshRenderer");
    check_handle!(CameraHandle, "Camera");
    check_handle!(RigidBodyHandle, "RigidBody");
    check_handle!(CharacterControllerHandle, "CharacterController");
    check_handle!(AnimatorHandle, "Animator");
    check_handle!(NavAgentHandle, "NavAgent");
    check_handle!(TimelineHandle, "Timeline");
    check_handle!(JointHandle, "Joint");
    check_userdata(
        lua.create_userdata(crate::lua_gamepad::GamepadHandle { slot: 0 })?,
        "Gamepad",
    )?;
    check_userdata(
        lua.create_userdata(super::source_audio::AudioSourceHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "AudioSource",
    )?;
    check_userdata(
        lua.create_userdata(super::particles::ParticleHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "ParticleSystem",
    )?;
    check_userdata(
        lua.create_userdata(super::ribbons::LineHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "LineRenderer",
    )?;
    check_userdata(
        lua.create_userdata(super::ribbons::TrailHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "TrailRenderer",
    )?;
    check_userdata(
        lua.create_userdata(super::sprites::SpriteHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "SpriteRenderer",
    )?;
    check_userdata(
        lua.create_userdata(super::tilemap::TilemapHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "Tilemap",
    )?;
    check_userdata(
        lua.create_userdata(super::water::WaterHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "Water",
    )?;
    check_userdata(
        lua.create_userdata(super::two_bone_ik::TwoBoneIkHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "TwoBoneIk",
    )?;
    check_userdata(
        lua.create_userdata(super::behavior_tree::BehaviorTreeHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
        })?,
        "BehaviorTree",
    )?;
    check_userdata(
        lua.create_userdata(super::nav_area::handle_for_docs())?,
        "NavArea",
    )?;
    check_userdata(
        lua.create_userdata(super::nav_area::obstacle_for_docs())?,
        "NavObstacle",
    )?;
    check_userdata(
        lua.create_userdata(super::vehicle::VehicleHandle {
            session: Weak::new(),
            id: String::new(),
        })?,
        "Vehicle",
    )?;
    check_userdata(
        lua.create_userdata(super::script_calls::ScriptHandle {
            session: Weak::new(),
            id: String::new(),
            owner: String::new(),
            name: String::new(),
            object_name: String::new(),
        })?,
        "Script",
    )?;
    check_userdata(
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
        check_userdata(super::game_ui::documentation_handle(&lua, kind)?, kind)?;
    }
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
