use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, ColliderShape};

use super::tests::{base_scene, box_object};
use crate::{Engine, Limits};

const FAR: u8 = 31;

fn settings() -> PhysicsSettings {
    let mut settings = PhysicsSettings::default();
    settings.set_layer_name(FAR, Some("Far".into())).unwrap();
    settings
}

/// `a` on Default, `b` on Far and the sensor `zone`, in a line along Z at
/// X = 3; `away` far off; 257 pebbles in a row at Y = 10; and the caster,
/// last, at the origin with `text` as its script.
fn scene(text: &str) -> ComponentScene {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    scene
        .objects
        .push(box_object("a", [3.0, 0.0, 0.0], [0.5; 3], None));
    let mut b = box_object("b", [3.0, 0.0, 2.0], [0.5; 3], None);
    b.set_layer_assignment(settings().assignment(FAR).unwrap());
    scene.objects.push(b);
    let mut zone = box_object("zone", [3.0, 0.0, -2.0], [0.5; 3], None);
    if let Component::Collider { role, .. } = &mut zone.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.push(zone);
    scene
        .objects
        .push(box_object("away", [20.0, 0.0, 0.0], [0.5; 3], None));
    for n in 0..257 {
        scene.objects.push(box_object(
            &format!("pebble-{n:03}"),
            [n as f32, 10.0, 0.0],
            [0.1; 3],
            None,
        ));
    }
    let mut caster = box_object("caster", [0.0; 3], [0.2; 3], None);
    if let Component::Collider { shape, .. } = &mut caster.components[1].kind {
        *shape = ColliderShape::Sphere { radius: 0.2 };
    }
    scene.script_files.insert(
        "overlap".into(),
        ScriptFile {
            asset_id: "overlap".into(),
            path: "Scripts/overlap.lua".into(),
            text: text.into(),
        },
    );
    caster.components.push(ComponentInstance {
        id: "caster-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("caster".into()),
                source_id: "overlap".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene.objects.push(caster);
    scene
}

/// The script's logs over `ticks` steps, stopping at the first error,
/// whose message comes back too.
fn run_until_error(text: &str, ticks: usize) -> (Vec<String>, Option<String>) {
    let scene = scene(text);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session =
        crate::SceneSession::new(vec![], scene.id.clone()).with_physics_settings(settings());
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let mut logs = Vec::new();
    for _ in 0..ticks {
        if let Err(error) = engine.step(&mut runtime) {
            return (logs, Some(error.message));
        }
        logs.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
    }
    (logs, None)
}

fn run(text: &str, ticks: usize) -> Vec<String> {
    let (logs, error) = run_until_error(text, ticks);
    assert_eq!(error, None);
    logs
}

const LIST: &str = r#"
local function ids(list)
    local names = {}
    for i, hit in ipairs(list) do
        assert(hit.object.id == hit.object_id)
        names[i] = hit.object_id .. (hit.is_sensor and "*" or "")
    end
    return table.concat(names, ",")
end
"#;

#[test]
fn overlap_all_lists_each_shape_filters_layers_sensors_and_self_in_scene_order() {
    let text = format!(
        r#"{LIST}
return {{
    on_update = function(o, props, dt, host)
        if host.frame() ~= 1 then return end
        local at = {{3, 0, 0}}
        host.log("sphere " .. ids(host.overlap_all({{type = "sphere", radius = 0.6}}, at)))
        local long = {{type = "box", half_extents = {{0.6, 0.6, 2.6}}}}
        host.log("box " .. ids(host.overlap_all(long, at)))
        host.log("sensors " .. ids(host.overlap_all(long, at, {{include_sensors = true}})))
        host.log("far " .. ids(host.overlap_all(long, at, {{layers = {{"Far"}}}})))
        host.log("mask " .. ids(host.overlap_all(long, at, {{layers = host.layer_mask({{"Default"}})}})))
        host.log("exclude " .. ids(host.overlap_all(long, at, {{exclude = "a"}})))
        local upright = {{type = "capsule", radius = 0.6, half_height = 2}}
        host.log("capsule " .. ids(host.overlap_all(upright, at)))
        local lying = {{type = "capsule", radius = 0.6, height = 5.2, rotation = {{math.pi / 2, 0, 0}}}}
        host.log("lying " .. ids(host.overlap_all(lying, at, {{include_sensors = true}})))
        local turned = {{type = "box", half_extents = {{0.6, 0.6, 2.6}}, rotation = {{0, math.pi / 2, 0}}}}
        host.log("turned " .. ids(host.overlap_all(turned, at)))
        local here = {{type = "sphere", radius = 0.5}}
        host.log("self " .. ids(host.overlap_all(here, {{0, 0, 0}})))
        host.log("with self " .. ids(host.overlap_all(here, {{0, 0, 0}}, {{exclude_self = false}})))
        host.log("empty " .. ids(host.overlap_all(long, {{50, 50, 50}})))
    end,
}}"#
    );
    let logs = run(&text, 1);
    assert_eq!(
        logs,
        [
            "sphere a",
            "box a,b",
            "sensors a,b,zone*",
            "far b",
            "mask a",
            "exclude b",
            "capsule a",
            "lying a,b,zone*",
            "turned a",
            "self ",
            "with self caster",
            "empty ",
        ],
    );
}

#[test]
fn overlap_all_gives_the_same_order_every_run_and_errors_past_the_cap() {
    let text = format!(
        r#"{LIST}
return {{
    on_update = function(o, props, dt, host)
        local row = {{type = "box", half_extents = {{127.65, 0.5, 0.5}}}}
        if host.frame() == 1 then
            local all = host.overlap_all(row, {{127.5, 10, 0}})
            assert(#all == 256, #all)
            local first = ids(all)
            assert(first == ids(host.overlap_all(row, {{127.5, 10, 0}})))
            for i, hit in ipairs(all) do
                assert(hit.object_id == string.format("pebble-%03d", i - 1), hit.object_id)
            end
            host.log(#all .. " in Hierarchy order")
        else
            host.overlap_all({{type = "box", half_extents = {{200, 0.5, 0.5}}}}, {{128, 10, 0}})
        end
    end,
}}"#
    );
    let (logs, error) = run_until_error(&text, 2);
    assert_eq!(logs, ["256 in Hierarchy order"]);
    assert!(
        error.as_deref().is_some_and(|message| message.contains(
            "overlap_all found more than 256 objects; use a smaller shape or a layer mask"
        )),
        "{error:?}"
    );
    // A second Play lists the same objects in the same order.
    assert_eq!(run(&text, 1), logs);
}

#[test]
fn overlap_all_counts_against_the_query_budget() {
    let text = r#"
return {
    on_update = function(o, props, dt, host)
        local tiny = {type = "sphere", radius = 0.1}
        local calls = host.frame() == 1 and 1000 or 1024
        for _ = 1, calls do
            host.overlap_all(tiny, {50, 50, 50})
        end
        host.raycast({50, 50, 50}, {1, 0, 0}, 1)
        host.log("calls " .. calls)
    end,
}"#;
    let (logs, error) = run_until_error(text, 2);
    assert_eq!(logs, ["calls 1000"]);
    assert!(
        error.as_deref().is_some_and(
            |message| message.contains("physics queries exceeded per-tick budget (1024)")
        ),
        "{error:?}"
    );
}
