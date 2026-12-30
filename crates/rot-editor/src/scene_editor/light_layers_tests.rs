//! A Light's Affects Layers in the Inspector and through
//! `scene_components_edit`: one tick per named layer, each change one Undo
//! step that survives save and reopen, and a replace that omits the field
//! keeps it.
use super::Rig;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::component_shadows::affects_tick;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::AFFECTS_ALL_LAYERS;
use serde_json::json;

const HERO: u8 = 3;

fn light_rig(add: AddComponent) -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(add.instance("rim".into()));
    });
    let observed = rig.editor.observed_physics().unwrap();
    let before = rig.editor.physics_settings.clone();
    let mut after = before.clone();
    after.set_layer_name(HERO, Some("Hero".into())).unwrap();
    rig.editor
        .publish_physics_edit(&observed, &before, after, Text::PhysicsLayers)
        .unwrap();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn affects(rig: &Rig) -> u32 {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Light { affects_layers, .. } => *affects_layers,
        _ => unreachable!(),
    }
}

fn press(rig: &mut Rig, layer: u8) {
    let id = affects_tick(&rig.ctx, layer).expect("the tick was drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

fn saved(rig: &mut Rig) -> String {
    assert!(rig.editor.save());
    std::fs::read_to_string(&rig.editor.path).unwrap()
}

#[test]
fn every_kind_of_light_has_a_tick_per_named_layer_and_each_change_is_one_undo_step() {
    for add in [
        AddComponent::Light,
        AddComponent::SpotLight,
        AddComponent::AreaLight,
        AddComponent::DirectionalLight,
    ] {
        let mut rig = light_rig(add);
        assert!(affects_tick(&rig.ctx, 0).is_some(), "Default is listed");
        assert!(affects_tick(&rig.ctx, HERO).is_some(), "Hero is listed");
        assert!(affects_tick(&rig.ctx, 5).is_none(), "unnamed slots are not");
        assert_eq!(affects(&rig), AFFECTS_ALL_LAYERS);
        let file = saved(&mut rig);
        assert!(!file.contains("affects_layers"), "{file}");
        let named = rig.editor.session.history_position();
        let before = rig.editor.session.scene().clone();

        press(&mut rig, 0);
        assert_eq!(affects(&rig), !1);
        assert_eq!(rig.editor.session.history_position().0, named.0 + 1);
        assert_eq!(
            rig.editor.session.history_label(true),
            Some(Text::LightAffectsLayers.plain())
        );
        let one = rig.editor.session.scene().clone();
        press(&mut rig, HERO);
        assert_eq!(affects(&rig), !(1 | 1 << HERO));
        press(&mut rig, HERO);
        assert_eq!(affects(&rig), !1);

        let file = saved(&mut rig);
        assert!(file.contains("\"affects_layers\": 4294967294"), "{file}");
        assert_eq!(
            ComponentSession::open(&rig.editor.path).unwrap().scene(),
            rig.editor.session.scene()
        );
        rig.editor.command(Action::Undo);
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &one);
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &before);
        rig.editor.command(Action::Redo);
        assert_eq!(rig.editor.session.scene(), &one);
        rig.editor.command(Action::Undo);
        let file = saved(&mut rig);
        assert!(!file.contains("affects_layers"), "{file}");
    }
}

#[test]
fn mcp_sets_affects_layers_and_a_replace_without_them_keeps_them() {
    let mut rig = light_rig(AddComponent::Light);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let edit = |rig: &mut Rig, component: serde_json::Value| {
        let revision = rig.editor.session.revision().to_string();
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":object,"component":component}]
            }),
        )
    };
    let light = |intensity: f64| {
        json!({
            "id":"rim","enabled":true,"type":"light","color":[1.0,1.0,1.0],
            "intensity":intensity,"kind":{"type":"point","range":6.0}
        })
    };
    let mut named = light(2.0);
    for bad in [json!(-1), json!(4_294_967_296_u64), json!("Hero")] {
        named["affects_layers"] = bad.clone();
        let refused = edit(&mut rig, named.clone());
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    named["affects_layers"] = json!(1 << HERO);
    let reply = edit(&mut rig, named.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(affects(&rig), 1 << HERO, "set when named");

    let reply = edit(&mut rig, light(3.0));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(affects(&rig), 1 << HERO, "kept when omitted");
    let read = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":object, "component_id":"rim"}),
    );
    let component = &read["result"]["component"];
    assert_eq!(component["affects_layers"], 1 << HERO, "{read}");
    assert_eq!(component["intensity"], 3.0, "{read}");

    named["affects_layers"] = json!(AFFECTS_ALL_LAYERS);
    let reply = edit(&mut rig, named);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(affects(&rig), AFFECTS_ALL_LAYERS);
    rig.editor.command(Action::Undo);
    assert_eq!(affects(&rig), 1 << HERO, "one Undo step");
}

#[test]
fn an_ai_app_turns_light_shafts_on_and_a_file_holds_them_only_then() {
    let mut rig = light_rig(AddComponent::Light);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let send = |rig: &mut Rig, tool: &str, mut args: serde_json::Value| {
        args["expected_session_token"] = json!("scene");
        args["expected_revision"] = json!(rig.editor.session.revision().to_string());
        let reply = rig.editor.ai_command("scene", tool, &args);
        assert_eq!(reply["ok"], true, "{reply}");
        reply
    };
    let fog = json!({"fog": {"color": [0.02, 0.02, 0.03], "density": 0.05}});
    send(&mut rig, "scene_display_set", fog);
    let off = saved(&mut rig);
    assert!(!off.contains("light_shafts"), "{off}");

    let lamp = json!({"edits": [{"operation": "replace", "object_id": object, "component": {
        "id": "rim", "enabled": true, "type": "light", "color": [1.0, 1.0, 1.0],
        "intensity": 2.0, "kind": {"type": "point", "range": 6.0}, "light_shafts": true
    }}]});
    send(&mut rig, "scene_components_edit", lamp);
    let fog = json!({"fog": {"color": [0.02, 0.02, 0.03], "density": 0.05,
        "light_shafts": {"enabled": true, "quality": "high"}}});
    let reply = send(&mut rig, "scene_display_set", fog);
    let shafts = &reply["result"]["fog"]["light_shafts"];
    assert_eq!(shafts["quality"], "high", "{reply}");
    let on = saved(&mut rig);
    assert!(on.contains("\"light_shafts\": true"), "{on}");
    let opened = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(opened.scene(), rig.editor.session.scene());
    let lighting = opened.scene().fog.unwrap().light_shafts;
    assert!(lighting.enabled && lighting.strength == 1.0);

    // Each was one Undo step, and off again the file is as it was.
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert!(!saved(&mut rig).contains("light_shafts"));
}

#[test]
fn mcp_keeps_a_cookie_it_does_not_name_and_null_takes_it_off() {
    let mut rig = Rig::new(|scene| {
        let mut light = AddComponent::DirectionalLight.instance("sun".into());
        if let Component::Light { cookie, .. } = &mut light.kind {
            *cookie = Some(rot_scene::LightCookie {
                size: 3.0,
                ..rot_scene::LightCookie::new("leaves")
            });
        }
        scene.objects[0].components.push(light);
    });
    let object = rig.editor.session.scene().objects[0].id.clone();
    let cookie = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Light { cookie, .. } => cookie.clone(),
        _ => unreachable!(),
    };
    let replace = |rig: &mut Rig, kind: serde_json::Value, extra: serde_json::Value| {
        let mut component = json!({"id":"sun","enabled":true,"type":"light",
            "color":[1.0,1.0,1.0],"intensity":2.0,"kind":kind});
        for (key, value) in extra.as_object().unwrap() {
            component[key] = value.clone();
        }
        let revision = rig.editor.session.revision().to_string();
        let reply = rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({"expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":object,"component":component}]}),
        );
        assert_eq!(reply["ok"], true, "{reply}");
    };
    let uses = rig.editor.ai_command(
        "scene",
        "asset_inspect",
        &json!({"usage_asset_id":"leaves"}),
    );
    assert_eq!(uses["result"]["uses"][0]["slot"], "light_cookie", "{uses}");

    replace(&mut rig, json!({"type":"directional"}), json!({}));
    assert_eq!(cookie(&rig).unwrap().size, 3.0, "kept when omitted");
    // A Point Light has no cookie to keep.
    replace(&mut rig, json!({"type":"point","range":4.0}), json!({}));
    assert_eq!(cookie(&rig), None);
    rig.editor.command(Action::Undo);
    replace(
        &mut rig,
        json!({"type":"directional"}),
        json!({"cookie":null}),
    );
    assert_eq!(cookie(&rig), None);
}
