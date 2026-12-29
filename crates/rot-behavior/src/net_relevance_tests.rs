//! `host.net.set_visible`'s errors, and what the host decides. Whole games
//! in a session are tested with the driver, in `rot-app`.
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::net_sync::{NetSync, SendTo};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::NetCommand;
use crate::net_spawn_tests::Game;

const CALLS: &str = r#"return {
  on_start = function(_, _, h)
    h.on("net:do", function(e, h)
      local object = h.find(e.data.id)
      local ok, error = pcall(h.net.set_visible, object, e.data.peer, e.data.on)
      h.log(ok and "ok" or tostring(error))
    end)
  end,
}"#;

fn synced(scene: &mut ComponentScene, id: &str, parent: Option<&str>, x: f32, sync: NetSync) {
    let mut object = simple_object(id, parent);
    object.transform.translation[0] = x;
    object.components.push(ComponentInstance {
        id: format!("{id}-sync"),
        enabled: true,
        kind: Component::NetSync(sync),
    });
    scene.objects.push(object);
}

fn near(near_distance: f32) -> NetSync {
    NetSync {
        send_to: SendTo::Near,
        near_distance,
        ..NetSync::default()
    }
}

/// A boat at 100 sent within 10 units, a rider on it at 0 (100 in the
/// world) that is not limited, a lamp on the rider within 200, and a plain
/// object.
fn scene() -> ComponentScene {
    let mut scene = empty_component_scene("near");
    scene.objects.push(simple_object("plain", None));
    synced(&mut scene, "boat", None, 100.0, near(10.0));
    synced(&mut scene, "rider", Some("boat"), 0.0, NetSync::default());
    synced(&mut scene, "lamp", Some("rider"), 0.0, near(200.0));
    synced(&mut scene, "hero", None, 0.0, NetSync::default());
    attach_file_script(
        &mut scene,
        "plain",
        "calls",
        "calls",
        "Assets/calls.lua",
        CALLS,
        Default::default(),
    );
    scene
}

/// What the host last told peer 2 about each object: `true` for a Show.
fn told(commands: &[NetCommand]) -> Vec<(String, bool)> {
    let mut told = Vec::new();
    for command in commands {
        match command {
            NetCommand::Show { peer: 2, shown } => {
                told.extend(shown.iter().map(|shown| (shown.pose.object.clone(), true)));
            }
            NetCommand::Hide { peer: 2, objects } => {
                told.extend(objects.iter().map(|object| (object.clone(), false)));
            }
            _ => {}
        }
    }
    told.sort();
    told
}

fn hero_to(host: &mut Game, peer: u32) {
    host.inbox.push(crate::net::NetEvent::Owner {
        object: "hero".into(),
        peer,
    });
}

#[test]
fn set_visible_names_what_is_wrong() {
    let mut host = Game::new(&scene(), 1);
    let call = |host: &mut Game, data: serde_json::Value| {
        host.order(data);
        host.step();
        host.logs().pop().unwrap()
    };
    let crate_for = |peer: u32| json!({"id": "boat", "peer": peer, "on": true});
    let refused = |log: String, part: &str| assert!(log.contains(part), "{log}");
    refused(
        call(&mut host, crate_for(2)),
        "only the host can call host.net.set_visible",
    );
    host.connect(&[2]);
    host.step();
    assert_eq!(call(&mut host, crate_for(2)), "ok");
    refused(
        call(&mut host, crate_for(1)),
        "the host always has every object",
    );
    refused(
        call(&mut host, crate_for(3)),
        "peer 3 is not in the session",
    );
    refused(
        call(&mut host, json!({"id": "plain", "peer": 2, "on": true})),
        "requires an object with Net Sync",
    );
    refused(
        call(&mut host, json!({"id": "boat", "peer": 2, "on": "no"})),
        "takes true, false or nil",
    );
    refused(
        call(&mut host, json!({"id": "boat", "peer": "two", "on": true})),
        "peer must be a peer id",
    );
    let mut client = Game::new(&scene(), 2);
    client.connect(&[1]);
    client.step();
    refused(
        call(&mut client, crate_for(1)),
        "only the host can call host.net.set_visible",
    );
}

#[test]
fn a_parent_goes_with_what_hangs_from_it() {
    let mut host = Game::new(&scene(), 1);
    host.connect(&[2]);
    let first = host.step();
    assert!(
        matches!(&first[..], [NetCommand::Limit { objects }, ..]
            if objects[..] == ["boat".to_owned(), "lamp".to_owned()]),
        "{first:?}"
    );
    // Peer 2 controls nothing: it gets what it starts without.
    assert_eq!(told(&first), [("boat".into(), true), ("lamp".into(), true)]);
    // With the hero at 0 the lamp at 100 is near enough, and the boat and
    // the rider it hangs from come with it.
    hero_to(&mut host, 2);
    let mut commands = Vec::new();
    for _ in 0..15 {
        commands.extend(host.step());
    }
    assert_eq!(told(&commands), []);
    // Left out by name, the boat takes all of it along.
    host.order(json!({"id": "boat", "peer": 2, "on": false}));
    let away = |on| ["boat", "lamp", "rider"].map(|id| (id.to_owned(), on));
    let sent = host.step();
    assert_eq!(told(&sent), away(false));
    assert!(!sent
        .iter()
        .any(|command| matches!(command, NetCommand::SetVisible { .. })));
    // Control of the rider brings all of it back.
    host.inbox.push(crate::net::NetEvent::Owner {
        object: "rider".into(),
        peer: 2,
    });
    let sent = host.step();
    let back = told(&sent);
    assert!(back.contains(&("boat".into(), true)) && back.contains(&("rider".into(), true)));
}
