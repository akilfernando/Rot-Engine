//! Every limit of a tick holds by itself for a game's own code and for the
//! code that runs for messages: neither uses up the other's.
use std::collections::BTreeMap;

use rot_scene::component_scene::{ComponentInstance, ComponentScene, RuntimePrefab};
use rot_scene::{PropertyValue, SoundRef};
use serde_json::{json, Value as Json};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetEvent, FOR_OTHERS};
use crate::net_share::Limit;
use crate::net_spawn_tests::Game;

/// Runs ONE as often as "net:ask" says: `m` times for the message and `o`
/// times from `on_update`, in the same tick. It logs in the next one, or a
/// log would count.
const ASKED: &str = r#"
local kept = {}
local pose = {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
local own, done, refused
local function one(h, p, i, who) ONE end
local function run(h, p, n, who)
  for i = 1, n do
    local ok, got = pcall(one, h, p, i, who)
    if not ok or got == false then refused = who .. i .. ": " .. tostring(got) end
  end
end
return {
  on_start = function(_, p, h)
    h.on("net:ask", function(e, h) own = e.data.o run(h, p, e.data.m, "m") end)
  end,
  on_update = function(_, p, _, h)
    if done then
      h.log(refused and "refused " .. refused or "all done")
      done = nil
    elseif own then
      run(h, p, own, "o")
      own, done = nil, true
    else
      SETUP
    end
  end,
}"#;

struct Row {
    /// What counts once.
    one: &'static str,
    whole: usize,
    /// What `on_update` does in the ticks before.
    setup: &'static str,
}

/// A limit without a row does not compile.
fn row(limit: Limit) -> Row {
    let row = |one, whole| Row {
        one,
        whole,
        setup: "",
    };
    match limit {
        Limit::NetCalls => row("h.net.send('some', i)", crate::net::MAX_COMMANDS_PER_TICK),
        Limit::ValueSets => row(
            "h.net.set_value(h.find('synced-' .. (i - 1) // 16), who .. i, 1)",
            crate::net::MAX_VALUE_SETS_PER_TICK,
        ),
        Limit::Spawns => row("h.net.spawn(p.ball, pose)", crate::net::MAX_SPAWNS_PER_TICK),
        Limit::Despawns => Row {
            setup: "for _ = 1, 64 do kept[#kept + 1] = h.net.spawn(p.ball, pose) end",
            ..row(
                "h.destroy(table.remove(kept))",
                crate::net::MAX_SPAWNS_PER_TICK,
            )
        },
        Limit::Cues => row("h.play_sound('beep')", crate::MAX_AUDIO_REQUESTS_PER_STEP),
        Limit::Sounds => row(
            "h.self:component('AudioSource'):play()",
            crate::MAX_AUDIO_REQUESTS_PER_STEP,
        ),
        Limit::Particles => row(
            "h.self:component('ParticleSystem'):emit(1)",
            crate::particles::MAX_PARTICLE_COMMANDS,
        ),
        Limit::Sprites => row(
            "h.find('sprite'):component('SpriteRenderer'):set_frame(1)",
            crate::sprite_animation::MAX_SPRITE_COMMANDS,
        ),
        Limit::Tiles => row(
            "h.find('map'):component('Tilemap'):set_cell(i % 8, 0, 1)",
            4_096,
        ),
        Limit::Adds => row(
            "local c = h.self:add_component('Light') if not c then return false end c:remove()",
            crate::component_changes::MAX_ADDS_PER_TICK,
        ),
        Limit::Noises => row("h.ai.noise({0, 0, 0}, 1)", crate::hearing::MAX_NOISES),
        Limit::Logs => row("h.log('line')", 64),
        Limit::Queries => row("h.raycast({0, 50, 0}, {0, 1, 0}, 1)", 1_024),
    }
}

fn with(id: &str, kinds: &[Json]) -> rot_scene::component_scene::ObjectNode {
    let mut object = simple_object(id, None);
    for (at, kind) in kinds.iter().enumerate() {
        let mut component = json!({"id": format!("{id}-{at}"), "enabled": true});
        let fields = component.as_object_mut().unwrap();
        fields.extend(kind.as_object().unwrap().clone());
        let component: ComponentInstance = serde_json::from_value(component).unwrap();
        object.components.push(component);
    }
    object
}

/// A host with one player and `script` on "game".
fn game(script: &str) -> Game {
    let sync = json!({"type": "net_sync"});
    let mut ball = empty_component_scene("ball");
    ball.objects.push(with("ball", std::slice::from_ref(&sync)));
    let mut heap = empty_component_scene("heap");
    heap.objects.push(simple_object("heap", None));
    heap.objects
        .extend((1..3_000).map(|n| simple_object(&format!("heap-{n}"), Some("heap"))));
    let mut scene = empty_component_scene("shares");
    let beep = SoundRef {
        asset_id: Some("beep".into()),
        gain: 1.0,
        playback: Default::default(),
    };
    scene.objects.extend([
        with(
            "game",
            &[
                json!({"type": "particle_system", "play_on_start": false, "emission_rate": 0.0}),
                json!({"type": "audio_source", "clip": "beep", "play_on_start": false}),
            ],
        ),
        with(
            "sprite",
            &[json!({"type": "sprite_renderer", "columns": 2, "rows": 2})],
        ),
        with(
            "map",
            &[json!({"type": "tilemap", "columns": 2, "rows": 2, "width": 8, "height": 1})],
        ),
    ]);
    let synced = (0..=16).map(|n| with(&format!("synced-{n}"), std::slice::from_ref(&sync)));
    scene.objects.extend(synced);
    attach_file_script(
        &mut scene,
        "game",
        "game-script",
        "game",
        "Assets/game.lua",
        script,
        BTreeMap::from([
            ("ball".into(), PropertyValue::PrefabRef(Some("ball".into()))),
            ("heap".into(), PropertyValue::PrefabRef(Some("heap".into()))),
            ("beep".into(), PropertyValue::SoundRef(beep)),
        ]),
    );
    for (name, prefab) in [("ball", ball), ("heap", heap)] {
        let prefab = RuntimePrefab::new(name, prefab).unwrap();
        scene.runtime_prefabs.insert(name.into(), prefab);
    }
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
    let mut game = Game::new(&scene, 1);
    game.connect(&[2]);
    game
}

fn ask(game: &mut Game, data: Json) {
    game.inbox.push(NetEvent::Message {
        from: 2,
        name: "ask".into(),
        payload: data,
    });
}

/// What was refused when a message and `on_update` do so much in one tick.
fn refused(limit: Limit, message: usize, own: usize) -> Option<String> {
    let Row { one, setup, .. } = row(limit);
    let mut game = game(&ASKED.replace("ONE", one).replace("SETUP", setup));
    for _ in 0..4 {
        game.step();
    }
    ask(&mut game, json!({"m": message, "o": own}));
    game.step();
    let lines = game.logs();
    let said = lines.iter().filter(|line| *line == "line").count();
    if matches!(limit, Limit::Logs) && said < message + own {
        return Some(format!("{said} lines"));
    }
    // A noise too many is left out with a warning.
    if let Some(warning) = lines.iter().find(|line| line.contains("at most")) {
        return Some(warning.clone());
    }
    game.step();
    let report = game.logs().join("");
    match report.strip_prefix("refused ") {
        Some(what) => Some(what.into()),
        None if report == "all done" => None,
        None => panic!("{limit:?} said {report:?}"),
    }
}

#[test]
fn every_limit_is_kept_apart() {
    for &limit in Limit::ALL {
        let whole = row(limit).whole;
        // Both do as much as either may, in the same tick.
        assert_eq!(refused(limit, whole, whole), None, "{limit:?}");
        // And neither more than that.
        assert!(refused(limit, whole + 1, 0).is_some(), "{limit:?}");
        assert!(refused(limit, 0, whole + 1).is_some(), "{limit:?}");
    }
}

/// Components that handlers add count to the 100,000 objects and components
/// of other games' doing, wherever they are.
#[test]
fn components_added_for_messages_leave_the_game_its_rows() {
    let mut game = game(
        r#"
local pose = {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
local own
return {
  on_start = function(_, p, h)
    h.on("net:ask", function(e, h)
      own = true
      if e.data == "few" then
        for _ = 1, 3 do h.self:add_component("Light"):remove() h.self:add_component("AudioSource") end
        return
      end
      local heaps = {}
      while true do
        local ok, heap = pcall(h.spawn, p.heap, pose)
        if not ok then break end
        heaps[#heaps + 1] = heap
      end
      local added = 0
      while pcall(h.self.add_component, h.self, "AudioSource") do added = added + 1 end
      h.log("heaps " .. #heaps .. " added " .. added)
      for _, heap in ipairs(heaps) do h.destroy(heap) end
    end)
  end,
  on_update = function(_, p, _, h)
    if own then
      h.self:add_component("AudioSource")
      h.log("own")
      own = nil
    end
  end,
}"#,
    );
    game.step();
    ask(&mut game, json!("few"));
    game.step();
    assert_eq!(rows(&game), [1, 3]);
    // 33 heaps of 3,000 objects leave 997, less than a tick may add.
    ask(&mut game, json!("all"));
    game.step();
    assert_eq!(game.logs(), ["heaps 33 added 997", "own"]);
    assert_eq!(rows(&game), [2, 1_000]);
}

/// A key is in the part of whoever added it, whoever changes it later in
/// the tick. Only one that was removed can change its part.
#[test]
fn a_value_stays_in_the_part_of_whoever_added_it() {
    let mut game = game(
        r#"
local own
local function set(h, key, value) h.net.set_value(h.find("synced-0"), key, value) end
return {
  on_start = function(_, _, h)
    h.on("net:ask", function(e, h)
      if e.data == "first" then set(h, "theirs", 1) set(h, "back", 1) end
      own = e.data
    end)
  end,
  on_update = function(_, _, _, h)
    if own == "first" then
      set(h, "own", 1)
      set(h, "theirs", 2)
      set(h, "back", nil)
      set(h, "back", 2)
    elseif own then
      set(h, "theirs", 3)
      set(h, "own", nil)
      set(h, "own", 2)
    end
    own = nil
  end,
}"#,
    );
    game.step();
    for data in ["first", "second"] {
        ask(&mut game, json!(data));
        game.step();
        let state = game.runtime.scene_flow.net.state();
        let parts: Vec<_> = state.values["synced-0"]
            .iter()
            .map(|(key, (_, part))| (key.as_str(), *part))
            .collect();
        let expected = [("back", 1), ("own", 1), ("theirs", FOR_OTHERS)];
        assert_eq!(parts, expected, "{data}");
    }
}

/// What scripts made: of the game's own accord, and for other games.
fn rows(game: &Game) -> [usize; 2] {
    game.runtime
        .component_world
        .as_ref()
        .unwrap()
        .runtime_rows()
}
