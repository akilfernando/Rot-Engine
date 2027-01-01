//! What an object of an addressed asset can still draw and place after the
//! scripts let the asset go.
use std::collections::BTreeMap;
use std::sync::Arc;

use rot_assets::AddressKind;
use rot_scene::component_scene::{scene_part, scene_part_key, ObjectNode, RuntimePrefab};
use rot_scene::PropertyValue;
use serde_json::json;

use crate::addressed::{Addressed, AddressedAsset};
use crate::addressed_tests::{stage, Disk, Game};
use crate::lua_component_tests::{attach_file_script, simple_object};
use crate::physics::tests::base_scene;
use crate::LoadedState;

const YARD: &str = "yard.scene.json";

fn with(mut object: ObjectNode, component: serde_json::Value) -> ObjectNode {
    object
        .components
        .push(serde_json::from_value(component).unwrap());
    object
}

/// An object that draws the mesh `{name}-mesh`, and `{name}-far` from afar.
fn drawn(name: &str) -> ObjectNode {
    let imported = |id: String| json!({"type": "imported", "asset": id});
    with(
        simple_object(name, None),
        json!({"id": format!("{name}-drawn"), "enabled": true, "type": "mesh_renderer",
            "geometry": imported(format!("{name}-mesh")), "material": null,
            "tint": [1.0, 1.0, 1.0, 1.0],
            "lod_levels": [{"screen_height": 0.1, "geometry": imported(format!("{name}-far"))}]}),
    )
}

/// A hall with a yard beyond it as a World Part, and an ogre whose script
/// throws a rock on every twentieth tick and takes it away ten ticks later.
fn hall_and_ogre(disk: &Arc<Disk>) -> Arc<Addressed> {
    let mut documents = base_scene();
    let mut asset = |address: &str, prefabs: &[(&str, RuntimePrefab)], meshes: &[&str]| {
        let id = prefabs[0].0.to_owned();
        let mut asset = AddressedAsset::new(address.into(), AddressKind::Prefab, id);
        for (key, prefab) in prefabs {
            asset.prefabs.insert((*key).into());
            let there = &mut documents.runtime_prefabs;
            there.insert((*key).into(), prefab.clone());
        }
        let both = meshes
            .iter()
            .flat_map(|name| [format!("{name}-mesh"), format!("{name}-far")]);
        asset.files.meshes.extend(both);
        asset
    };
    let prefab = |id: &str, object: ObjectNode| {
        let mut scene = base_scene();
        scene.id = id.into();
        scene.objects.push(object);
        scene
    };
    let part = json!({"id": "yard-part", "enabled": true, "type": "world_part",
        "scene": YARD, "size": [10.0, 10.0, 10.0], "load_distance": 10.0,
        "unload_distance": 20.0, "from": "visitor"});
    let mut hall = prefab("hall", with(drawn("hall"), part));
    let mut visitor = simple_object("visitor", Some("hall"));
    visitor.transform.translation = [500.0, 0.0, 0.0];
    hall.objects.push(visitor);
    attach_file_script(
        &mut hall,
        "visitor",
        "visitor-script",
        "visitor-src",
        "Assets/Visitor.lua",
        "return { on_update = function(pose, _, _, host)
            if host.frame() == 40 then pose.translation[1] = 0 end
        end }",
        BTreeMap::new(),
    );
    let hall = RuntimePrefab::new("hall", hall).unwrap();
    let yard = scene_part(YARD, prefab("yard", drawn("hut"))).unwrap();
    let key = scene_part_key(YARD);
    let mut ogre = prefab("ogre", drawn("ogre"));
    attach_file_script(
        &mut ogre,
        "ogre",
        "ogre-script",
        "ogre-src",
        "Assets/Ogre.lua",
        "local thrown
        return {
            properties = { rock = 'prefab' },
            on_update = function(pose, props, _, host)
                if host.frame() % 10 ~= 5 then return end
                if thrown then host.destroy(thrown) thrown = nil return end
                thrown = host.spawn(props.rock, pose)
            end,
        }",
        BTreeMap::from([(
            "rock".to_owned(),
            PropertyValue::PrefabRef(Some("rock".into())),
        )]),
    );
    let ogre = RuntimePrefab::new("ogre", ogre).unwrap();
    let rock = RuntimePrefab::new("rock", prefab("rock", drawn("rock"))).unwrap();
    let assets = [
        asset(
            "places/hall",
            &[("hall", hall), (&key, yard)],
            &["hall", "hut"],
        ),
        asset(
            "enemies/ogre",
            &[("ogre", ogre), ("rock", rock)],
            &["ogre", "rock"],
        ),
    ];
    let documents = Arc::new(documents);
    Arc::new(Addressed::new(
        assets,
        BTreeMap::new(),
        documents,
        disk.clone(),
    ))
}

fn play(code: &str) -> Game {
    let scene = stage("stage", code);
    Game::of(&scene, Disk::default(), None, hall_and_ogre)
}

const HALL_FILES: [&str; 4] = ["hall-far", "hall-mesh", "hut-far", "hut-mesh"];
const OGRE_FILES: [&str; 4] = ["ogre-far", "ogre-mesh", "rock-far", "rock-mesh"];

/// The yard is far until the visitor of the hall comes back on tick 40.
#[test]
fn a_world_part_of_a_released_prefab_comes_with_its_files() {
    let mut game = play(
        "local hall
        function tick(host, f)
            if f == 1 then
                host.assets.load('places/hall', function(asset)
                    hall = host.spawn(asset.prefab, AT)
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 140 then host.destroy(hall) end
        end",
    );
    game.steps(39);
    assert_eq!(game.disk.in_memory(), HALL_FILES, "the yard can still come");
    let logs = game.steps(100);
    assert_eq!(logs, [""; 0]);
    let scene = game.run.component_scene().unwrap();
    assert!(scene.objects.iter().any(|object| object.name == "hut"));
    let meshes = game.run.meshes().unwrap();
    assert!(meshes.contains_key("hut-mesh"));
    assert_eq!(game.disk.reads().len(), 4, "each is read once");
    game.steps(20);
    assert_eq!(game.disk.in_memory(), [""; 0]);
}

/// One that is placed after its files went brings those of the part too, in
/// the tick that places it, as a restored save does.
#[test]
fn a_prefab_placed_after_its_files_went_reads_those_of_its_part() {
    let mut game = play(
        "local hall
        function tick(host, f)
            if f == 1 then
                host.assets.load('places/hall', function(asset)
                    hall = asset.prefab
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 30 then host.spawn(hall, AT) end
        end",
    );
    game.steps(29);
    assert_eq!(game.disk.in_memory(), [""; 0]);
    game.disk.reads();
    game.steps(1);
    assert_eq!(game.disk.in_memory(), HALL_FILES);
    assert_eq!(game.steps(110), [""; 0]);
    let scene = game.run.component_scene().unwrap();
    assert!(scene.objects.iter().any(|object| object.name == "hut"));
    assert_eq!(game.disk.reads().len(), 4);
}

/// Its files stay while it lives, though no rock is in the air.
#[test]
fn a_released_prefab_keeps_what_its_script_can_place() {
    let mut game = play(
        "local model
        function tick(host, f)
            if f == 1 then
                host.assets.load('enemies/ogre', function(asset)
                    model = host.spawn(asset.prefab, AT)
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 200 then host.destroy(model) end
        end",
    );
    game.steps(12);
    assert_eq!(game.disk.reads().len(), 4);
    for _ in 0..180 {
        game.steps(1);
        assert_eq!(game.disk.in_memory(), OGRE_FILES);
        assert_eq!(game.disk.reads(), [""; 0], "nothing is read in a tick");
    }
    let ogre = ("enemies/ogre".to_owned(), LoadedState::InUse, 400);
    assert_eq!(game.loaded(), [ogre]);
    game.steps(8 + 30);
    // A rock may still fly.
    let left = game.disk.in_memory();
    assert!(!left.contains(&"ogre-mesh".to_owned()), "{left:?}");
}

/// All of it is still there, levels of detail too.
#[test]
fn a_released_asset_in_use_answers_a_new_load_with_the_next_tick() {
    let mut game = play(
        "function tick(host, f)
            if f == 1 then
                host.assets.load('enemies/ogre', function(asset)
                    host.spawn(asset.prefab, AT)
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 60 then host.assets.load('enemies/ogre', say(host, 'again')) end
        end",
    );
    assert_eq!(game.steps(100), ["61 again enemies/ogre"]);
}

#[test]
fn a_keep_is_the_handles_own() {
    let next = stage("next", "function tick() end");
    // Another script's load takes nothing from it.
    let mut game = play(
        "function tick(host, f)
            if f == 1 then
                host.assets.load('enemies/ogre', function(asset)
                    asset:keep()
                    host.assets.load('enemies/ogre', say(host, 'other'))
                end, { ticks = 1 })
            end
        end",
    );
    assert_eq!(game.steps(20), ["3 other enemies/ogre"]);
    game.change_to(&next);
    assert_eq!(game.loaded().len(), 1, "the first script kept it");

    // A released handle keeps nothing, whoever else holds the asset.
    let mut game = play(
        "local first
        function tick(host, f)
            if f == 1 then
                first = host.assets.load('enemies/ogre', function(asset) asset:keep() end, { ticks = 1 })
                host.assets.load('enemies/ogre', say(host, 'other'), { ticks = 1 })
            end
            if f == 10 then first:release() end
        end",
    );
    assert_eq!(game.steps(20), ["2 other enemies/ogre"]);
    assert_eq!(game.loaded().len(), 1);
    game.change_to(&next);
    assert_eq!(game.loaded(), []);
    assert_eq!(game.disk.in_memory(), [""; 0]);
}

/// A material that a living object draws is in the game, whoever released it.
#[test]
fn a_material_that_an_object_draws_can_be_given_after_the_release() {
    let mut scene = stage(
        "stage",
        "local function gild(host)
            host.find('ball'):component('MeshRenderer'):set_material('gold')
        end
        function tick(host, f)
            if f == 1 then
                host.assets.load('props/gold', function(gold)
                    gild(host)
                    gold:release()
                end, { ticks = 1 })
            end
            if f == 60 then
                gild(host)
                host.self:add_component('MeshRenderer',
                    { geometry = { type = 'cube' }, material = 'gold' })
                host.find('ball'):component('MeshRenderer'):set_material('plain')
            end
            if f == 70 then host.self:remove_component('MeshRenderer') end
            if f == 90 then
                local given, problem = pcall(gild, host)
                host.log(tostring(given) .. ' ' .. tostring(problem))
            end
        end",
    );
    scene.materials.insert("plain".into(), Default::default());
    let mut game = Game::with(&scene, Disk::default(), None);
    game.steps(89);
    assert_eq!(game.loaded(), []);
    let logs = game.steps(1);
    assert!(
        logs[0].starts_with("false") && logs[0].contains("is not loaded"),
        "{logs:?}"
    );
}
