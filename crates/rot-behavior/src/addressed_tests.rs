//! Assets loaded by address: when a script is told, what the scene holds,
//! and when that goes.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rot_assets::{AddressKind, Mesh};
use rot_scene::component_scene::{ComponentScene, RuntimePrefab};
use rot_support::save_data::SaveStore;

use crate::addressed::{Addressed, AddressedAsset, AddressedFiles};
use crate::lua_component_tests::{attach_file_script, simple_object};
use crate::part_assets::{AssetFiles, PartContent};
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, LoadedState, Runtime, SceneSession};

/// Stands for a host that reads files: counts the reads, takes its time and
/// knows which files are in memory.
#[derive(Default)]
pub(super) struct Disk {
    delay: Duration,
    damaged: BTreeSet<String>,
    held: Mutex<BTreeMap<String, Weak<Mesh>>>,
    reads: Mutex<Vec<String>>,
}

impl Disk {
    pub(super) fn slow(milliseconds: u64) -> Self {
        Self {
            delay: Duration::from_millis(milliseconds),
            ..Self::default()
        }
    }

    /// With one file that cannot be read.
    pub(super) fn damaged(id: &str) -> Self {
        Self {
            damaged: BTreeSet::from([id.to_owned()]),
            ..Self::default()
        }
    }

    pub(super) fn in_memory(&self) -> Vec<String> {
        let held = self.held.lock().unwrap();
        let held = held.iter().filter(|(_, mesh)| mesh.strong_count() > 0);
        held.map(|(id, _)| id.clone()).collect()
    }

    pub(super) fn reads(&self) -> Vec<String> {
        std::mem::take(&mut *self.reads.lock().unwrap())
    }
}

impl AddressedFiles for Disk {
    fn load(&self, files: &AssetFiles) -> Result<Arc<PartContent>, String> {
        let mut meshes = BTreeMap::new();
        for id in &files.meshes {
            if self.damaged.contains(id) {
                return Err(format!("{id} is damaged"));
            }
            let shared = self.held.lock().unwrap().get(id).and_then(Weak::upgrade);
            let mesh = shared.unwrap_or_else(|| {
                std::thread::sleep(self.delay);
                self.reads.lock().unwrap().push(id.clone());
                let mesh = Arc::new(ramp());
                let held = Arc::downgrade(&mesh);
                self.held.lock().unwrap().insert(id.clone(), held);
                mesh
            });
            meshes.insert(id.clone(), mesh);
        }
        Ok(Arc::new(PartContent {
            files: files.clone(),
            bytes: 100 * files.ids().count() as u64,
            meshes,
            ..PartContent::default()
        }))
    }
}

/// A slope, so that a ball on it shows which collider it has.
fn ramp() -> Mesh {
    let mut ramp = rot_scene::builtin_cube().clone();
    for vertex in &mut ramp.vertices {
        vertex.position[0] *= 8.0;
        vertex.position[1] = vertex.position[1] * 0.5 + vertex.position[0] * 0.2;
        vertex.position[2] *= 8.0;
    }
    ramp
}

/// A model with its own mesh as its collider.
fn model(name: &str) -> RuntimePrefab {
    let mut scene = base_scene();
    scene.id = name.into();
    let mut object = simple_object(name, None);
    object.tags = vec!["model".into()];
    let mesh = format!("{name}-mesh");
    for component in [
        serde_json::json!({"id": "mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": mesh}, "material": null,
            "tint": [1.0, 1.0, 1.0, 1.0]}),
        serde_json::json!({"id": "collider", "enabled": true, "type": "collider",
            "role": "blocker", "offset": [0.0, 0.0, 0.0],
            "shape": {"type": "mesh", "convex": false}}),
    ] {
        let component = serde_json::from_value(component).unwrap();
        object.components.push(component);
    }
    scene.objects.push(object);
    RuntimePrefab::new(name, scene).unwrap()
}

const MODELS: [&str; 3] = ["ogre", "rat", "wasp"];

/// Three prefabs with a mesh each, and a mesh and a material by themselves.
fn addressed(disk: &Arc<Disk>) -> Arc<Addressed> {
    let mut documents = base_scene();
    let mut assets = Vec::new();
    for name in MODELS {
        documents.runtime_prefabs.insert(name.into(), model(name));
        let address = format!("Enemies/{name}");
        let mut asset = AddressedAsset::new(address, AddressKind::Prefab, name.into());
        asset.prefabs.insert(name.into());
        asset.files.meshes.insert(format!("{name}-mesh"));
        assets.push(asset);
    }
    let mut rock = AddressedAsset::new("props/rock".into(), AddressKind::Mesh, "rock-mesh".into());
    rock.files.meshes.insert("rock-mesh".into());
    assets.push(rock);
    let gold = AddressedAsset::new("props/gold".into(), AddressKind::Material, "gold".into());
    assets.push(gold);
    documents
        .materials
        .insert("gold".into(), Default::default());
    let problems = BTreeMap::from([(
        "props/broken".to_owned(),
        "Assets/Broken.prefab cannot be read.".to_owned(),
    )]);
    let documents = Arc::new(documents);
    Arc::new(Addressed::new(assets, problems, documents, disk.clone()))
}

/// A scene whose one script runs `code` as `tick(host, frame)`.
pub(super) fn stage(id: &str, code: &str) -> ComponentScene {
    let mut scene = base_scene();
    scene.id = id.into();
    scene.gravity = Some([0.0, -9.81, 0.0]);
    scene.objects.push(simple_object("director", None));
    scene.objects.push(box_object(
        "ball",
        [0.0, 4.0, 0.0],
        [0.25; 3],
        Some(rb_component("ball-rb", rot_scene::RigidBodyType::Dynamic)),
    ));
    attach_file_script(
        &mut scene,
        "director",
        "director-script",
        "director-src",
        "Assets/Director.lua",
        &format!(
            "local ogre, seen
            local AT = {{ translation = {{ 0, 0, 0 }}, rotation = {{ 0, 0, 0 }}, scale = {{ 1, 1, 1 }} }}
            local function say(host, name)
                return function(asset, err)
                    seen = asset
                    host.log(host.frame() .. ' ' .. name .. ' ' .. (err or asset.address))
                end
            end
            {code}
            return {{ on_update = function(_, _, _, host) tick(host, host.frame()) end }}"
        ),
        BTreeMap::new(),
    );
    scene
}

pub(super) struct Game {
    pub(super) engine: Engine,
    pub(super) run: Runtime,
    pub(super) disk: Arc<Disk>,
    all: fn(&Arc<Disk>) -> Arc<Addressed>,
}

impl Game {
    fn new(code: &str) -> Self {
        Self::with(&stage("stage", code), Disk::default(), None)
    }

    pub(super) fn with(scene: &ComponentScene, disk: Disk, store: Option<&SaveStore>) -> Self {
        Self::of(scene, disk, store, addressed)
    }

    /// With the assets that `all` gives.
    pub(super) fn of(
        scene: &ComponentScene,
        disk: Disk,
        store: Option<&SaveStore>,
        all: fn(&Arc<Disk>) -> Arc<Addressed>,
    ) -> Self {
        let disk = Arc::new(disk);
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_addressed(Some(all(&disk)));
        let entries = ["stage", "next"].map(|id| (format!("{id}.scene.json"), id.to_owned()));
        let mut session = SceneSession::new(entries.into(), "stage.scene.json".into());
        if let Some(store) = store {
            session = session.with_save_store(store.clone());
        }
        let run = engine.reset_component_with_session(scene, 0, false, session);
        let run = run.unwrap();
        Self {
            engine,
            run,
            disk,
            all,
        }
    }

    /// The next scene, as a host starts it.
    pub(super) fn change_to(&mut self, scene: &ComponentScene) {
        let kept = self.run.kept_objects().unwrap();
        let mut scene = scene.clone();
        let arrival = kept.map(|kept| kept.carry_into(&mut scene).unwrap());
        let session = self.run.scene_session_for("next.scene.json".into());
        let session = session.with_kept(arrival);
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_addressed(Some((self.all)(&self.disk)));
        self.run = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        self.engine = engine;
    }

    pub(super) fn steps(&mut self, count: u64) -> Vec<String> {
        let mut logs = Vec::new();
        for _ in 0..count {
            self.engine.step(&mut self.run).unwrap();
            logs.extend(self.run.take_script_logs());
        }
        logs.into_iter().map(|log| log.message).collect()
    }

    pub(super) fn objects(&self) -> usize {
        self.run.component_scene().unwrap().objects.len()
    }

    fn ball(&self) -> [f64; 3] {
        let scene = self.run.component_scene().unwrap();
        let ball = scene.objects.iter().position(|object| object.id == "ball");
        self.run.component_world.as_ref().unwrap().world_matrices[ball.unwrap()]
            .w_axis
            .truncate()
            .to_array()
    }

    pub(super) fn loaded(&self) -> Vec<(String, LoadedState, u64)> {
        let loaded = self.run.loaded_assets().into_iter();
        loaded.map(|a| (a.address, a.state, a.bytes)).collect()
    }
}

const SPAWN_ON_DONE: &str = "
    function tick(host, f)
        if f == 5 then
            ogre = host.assets.load('enemies/OGRE', function(asset, err)
                host.log(host.frame() .. ' ' .. asset.kind .. ' ' .. tostring(asset.ready))
                host.spawn(asset.prefab, AT)
            end)
            host.log(tostring(ogre.ready) .. ' ' .. tostring(ogre.prefab))
        end
    end";

#[test]
fn a_script_is_told_on_a_fixed_tick_whatever_the_disk_does() {
    let run = |disk: Disk| {
        let mut game = Game::with(&stage("stage", SPAWN_ON_DONE), disk, None);
        let mut seen = vec![(Vec::new(), 0, [0.0; 3])];
        for _ in 0..120 {
            seen.push((game.steps(1), game.objects(), game.ball()));
        }
        seen
    };
    let quick = run(Disk::default());
    assert_eq!(quick[5].0, ["false nil"]);
    assert_eq!(quick[35].0, ["35 prefab true"]);
    assert_eq!((quick[34].1, quick[35].1), (2, 3));
    assert!(quick[120].2[0].abs() > 0.05, "the ball rolls down the ogre");
    // Slower than thirty ticks take here.
    assert_eq!(run(Disk::slow(150)), quick);
}

#[test]
fn a_load_can_come_sooner_and_one_that_is_there_comes_with_the_next_tick() {
    let mut game = Game::new(
        "function tick(host, f)
            if f == 1 then ogre = host.assets.load('enemies/ogre', say(host, 'one'), { ticks = 4 }) end
            if f == 2 then host.assets.load('enemies/ogre', say(host, 'two')) end
            if f == 10 then host.assets.load('enemies/ogre', say(host, 'three')) end
            if f == 12 then host.assets.load('enemies/ogre', function() end, { ticks = 0 }) end
        end",
    );
    assert_eq!(
        game.steps(11),
        [
            "5 one enemies/ogre",
            "5 two enemies/ogre",
            "11 three enemies/ogre"
        ]
    );
    assert_eq!(game.disk.reads(), ["ogre-mesh"], "read once");
    let error = game.engine.step(&mut game.run).unwrap_err();
    assert!(
        error
            .message
            .contains("ticks must be a whole number from 1 to 36000"),
        "{}",
        error.message
    );
}

#[test]
fn a_missing_address_and_a_damaged_file_are_told_to_the_script() {
    let disk = Disk::damaged("rat-mesh");
    let scene = stage(
        "stage",
        "function tick(host, f)
            if f == 1 then
                for _, name in ipairs({ 'enemies/rat', 'enemies/orc', '', 'props/broken', 'enemies/ogre' }) do
                    host.assets.load(name, say(host, '-'))
                end
            end
        end",
    );
    let mut game = Game::with(&scene, disk, None);
    let mut told = game.steps(40);
    told.sort();
    assert_eq!(
        told,
        [
            "2 - Assets/Broken.prefab cannot be read.",
            "2 - No asset has the address \"\".",
            "2 - No asset has the address \"enemies/orc\".",
            "31 - enemies/ogre",
            "31 - rat-mesh is damaged",
        ]
    );
    assert_eq!(game.loaded().len(), 1, "the damaged one is not held");
}

#[test]
fn a_release_while_the_load_runs_tells_nothing_and_holds_nothing() {
    let scene = stage(
        "stage",
        "function tick(host, f)
            if f == 1 then ogre = host.assets.load('enemies/ogre', say(host, 'one')) end
            if f == 10 then ogre:release() ogre:release() end
            if f == 12 then ogre = host.assets.load('enemies/ogre', say(host, 'two')) end
            if f == 60 then
                ogre = host.assets.load('enemies/rat', say(host, 'three'))
                ogre:release()
            end
        end",
    );
    let mut game = Game::with(&scene, Disk::slow(20), None);
    game.steps(9);
    assert_eq!(
        game.loaded(),
        [("Enemies/ogre".to_owned(), LoadedState::Loading, 0)]
    );
    game.steps(2);
    assert_eq!(game.loaded(), []);
    assert_eq!(game.steps(100), ["42 two enemies/ogre"]);
    assert_eq!(game.disk.in_memory(), ["ogre-mesh"]);
}

#[test]
fn an_asset_in_use_goes_when_its_last_object_does() {
    let mut game = Game::new(
        "local model
        function tick(host, f)
            if f == 1 then
                ogre = host.assets.load('enemies/ogre', function(asset)
                    model = host.spawn(asset.prefab, AT)
                    asset:release()
                    host.log(tostring(asset.ready))
                end, { ticks = 1 })
                host.assets.load('enemies/rat', say(host, 'rat'), { ticks = 1 })
            end
            if f == 60 then host.destroy(model) end
        end",
    );
    assert_eq!(game.steps(50).len(), 2);
    let rat = ("Enemies/rat".to_owned(), LoadedState::Held, 100);
    let ogre = ("Enemies/ogre".to_owned(), LoadedState::InUse, 100);
    assert_eq!(game.loaded(), [ogre, rat.clone()]);
    assert_eq!(game.disk.in_memory(), ["ogre-mesh", "rat-mesh"]);
    game.steps(9 + 1 + 15);
    assert_eq!(game.loaded(), [rat]);
    assert_eq!(
        game.disk.in_memory(),
        ["rat-mesh"],
        "the ogre's memory is back"
    );
}

#[test]
fn a_load_goes_with_the_script_that_asked() {
    for (destroy, name) in [(5, "while it loads"), (31, "in the tick it comes")] {
        let mut scene = stage(
            "stage",
            &format!("function tick(host, f) if f == {destroy} then host.destroy(host.find('asker')) end end"),
        );
        scene.objects.push(simple_object("asker", None));
        attach_file_script(
            &mut scene,
            "asker",
            "asker-script",
            "asker-src",
            "Assets/Asker.lua",
            "return { on_start = function(_, _, host)
                host.assets.load('enemies/ogre', function() host.log('told') end)
            end }",
            BTreeMap::new(),
        );
        let mut game = Game::with(&scene, Disk::default(), None);
        game.steps(60);
        assert_eq!(game.loaded().len(), usize::from(destroy == 31), "{name}");
        let told = destroy == 31;
        assert_eq!(!game.disk.in_memory().is_empty(), told, "{name}");
    }
}

#[test]
fn what_is_not_loaded_cannot_be_named() {
    let mut game = Game::new(
        "local function try(host, call)
            local ok, err = pcall(call)
            host.log(host.frame() .. ' ' .. (ok and 'ok' or err))
        end
        function tick(host, f)
            local ball = host.find('ball')
            if f == 1 or f == 40 then
                try(host, function()
                    ball:component('MeshRenderer'):set_material('gold')
                end)
                try(host, function()
                    host.self:add_component('MeshRenderer', { geometry = { type = 'imported', asset = 'rock-mesh' } })
                end)
            end
            if f == 2 then
                host.assets.load('props/rock', function(rock) assert(rock.id == 'rock-mesh') end)
                host.assets.load('props/gold', function(gold) assert(gold.id == 'gold') end)
            end
        end",
    );
    let logs = game.steps(41);
    assert!(logs[0].contains("is not loaded"), "{logs:?}");
    assert!(
        logs[1].contains("mesh \"rock-mesh\" is not loaded"),
        "{logs:?}"
    );
    assert_eq!(logs[2..], ["40 ok", "40 ok"]);
}

#[test]
fn addresses_are_listed_by_how_they_begin() {
    let mut game = Game::new(
        "function tick(host, f)
            if f > 1 then return end
            host.log(table.concat(host.assets.list('ENEMIES/'), ' '))
            host.log(#host.assets.list() .. ' ' .. #host.assets.list('none'))
        end",
    );
    assert_eq!(
        game.steps(1),
        ["Enemies/ogre Enemies/rat Enemies/wasp", "5 0"]
    );
}

const LOAD_TWO: &str = "function tick(host, f)
        if f == 1 then
            host.assets.load('enemies/ogre', function(asset) asset:keep() end, { ticks = 1 })
            host.assets.load('enemies/rat', say(host, 'rat'), { ticks = 1 })
            host.assets.load('enemies/wasp', say(host, 'wasp'))
        end
    end";

#[test]
fn a_scene_that_ends_lets_go_of_all_but_what_is_kept() {
    let mut game = Game::with(&stage("stage", LOAD_TWO), Disk::slow(5), None);
    assert_eq!(game.steps(20), ["2 rat enemies/rat"]);
    game.disk.reads();
    game.change_to(&stage(
        "next",
        "function tick(host, f)
            if f == 50 then ogre = host.assets.load('enemies/ogre', say(host, 'ogre')) end
            if f == 60 then ogre:release() end
        end",
    ));
    let ogre = |state| [("Enemies/ogre".to_owned(), state, 100)];
    assert_eq!(game.loaded(), ogre(LoadedState::Held));
    // A read that had begun may end after its scene.
    while game.disk.in_memory().len() > 1 {
        std::thread::yield_now();
    }
    assert_eq!(
        game.steps(55),
        ["51 ogre enemies/ogre"],
        "the wasp tells nobody"
    );
    assert!(!game.disk.reads().contains(&"ogre-mesh".to_owned()));
    game.steps(20);
    assert_eq!(game.loaded(), []);
    assert_eq!(game.disk.in_memory(), [""; 0]);
}

#[test]
fn what_is_kept_and_not_loaded_again_goes_with_the_next_scene() {
    let mut game = Game::new(LOAD_TWO);
    game.steps(20);
    for left in [1, 0] {
        game.change_to(&stage("next", "function tick() end"));
        game.steps(20);
        assert_eq!(game.loaded().len(), left);
    }
    assert_eq!(game.disk.in_memory(), [""; 0]);
}

#[test]
fn an_object_that_goes_along_takes_its_files() {
    let mut game = Game::new(
        "function tick(host, f)
            if f ~= 1 then return end
            for _, name in ipairs({ 'ogre', 'rat' }) do
                host.assets.load('enemies/' .. name, function(asset)
                    local model = host.spawn(asset.prefab, AT)
                    if name == 'ogre' then host.keep(model) end
                end, { ticks = 1 })
            end
        end",
    );
    game.steps(20);
    let next = "function tick(host, f)
            if f == 90 then host.destroy(host.find('ogre')) end
        end";
    game.change_to(&stage("next", next));
    let ogre = ("Enemies/ogre".to_owned(), LoadedState::InUse, 100);
    game.steps(80);
    assert_eq!(game.loaded(), [ogre]);
    assert!(game.ball()[0].abs() > 0.01, "the ogre is solid here too");
    game.steps(30);
    assert_eq!(game.loaded(), []);
    assert_eq!(game.disk.in_memory(), [""; 0]);
}

#[test]
fn a_restored_model_brings_its_files_in_the_tick_it_comes() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Models").unwrap();
    let saves = stage(
        "stage",
        "function tick(host, f)
            if f == 1 then
                host.assets.load('enemies/ogre', function(asset)
                    host.spawn(asset.prefab, AT)
                end, { ticks = 1 })
            end
            if f == 10 then host.save.objects('models', 'model') end
        end",
    );
    let mut game = Game::with(&saves, Disk::default(), Some(&store));
    game.steps(12);
    game.run.finish_saves(|problem| panic!("{problem}"));
    let restore = stage(
        "stage",
        "function tick(host, f)
            if f == 3 then assert(host.save.restore('models')) end
        end",
    );
    let run = |disk: Disk| {
        let mut game = Game::with(&restore, disk, Some(&store));
        game.steps(2);
        assert_eq!((game.objects(), game.loaded()), (2, Vec::new()));
        game.steps(2);
        assert_eq!(game.objects(), 3);
        let ogre = ("Enemies/ogre".to_owned(), LoadedState::InUse, 100);
        assert_eq!(game.loaded(), [ogre]);
        game.steps(100);
        game.ball()
    };
    let quick = run(Disk::default());
    assert!(
        quick[0].abs() > 0.05,
        "the ball rolls down the ogre: {quick:?}"
    );
    assert_eq!(run(Disk::slow(50)), quick);
}

#[test]
fn a_prefab_whose_files_went_reads_them_again() {
    let mut game = Game::new(
        "local prefab
        function tick(host, f)
            if f == 1 then
                ogre = host.assets.load('enemies/ogre', function(asset)
                    prefab = asset.prefab
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 30 then host.spawn(prefab, AT) end
        end",
    );
    game.steps(29);
    assert_eq!((game.loaded(), game.disk.reads().len()), (Vec::new(), 1));
    game.steps(1);
    assert_eq!(game.objects(), 3);
    assert_eq!(game.disk.in_memory(), ["ogre-mesh"]);
    assert!(game.run.meshes().unwrap().contains_key("ogre-mesh"));
}

#[test]
fn the_number_of_handles_has_a_limit_that_is_told() {
    let mut game = Game::new(
        "function tick(host, f)
            if f > 1 then return end
            for _ = 1, 4096 do host.assets.load('enemies/ogre', function() end) end
            local ok, err = pcall(host.assets.load, 'enemies/ogre', function() end)
            host.log(tostring(ok) .. ' ' .. err)
        end",
    );
    let logs = game.steps(1);
    assert!(
        logs[0].contains("a scene can hold 4096 loaded assets"),
        "{logs:?}"
    );
}

/// Another player's spawn of a prefab this game has not loaded, and of one
/// whose file is damaged here.
#[test]
fn a_spawn_from_another_player_brings_its_files() {
    use crate::net_spawn_tests::{deliver, Game as Player};
    let spawns = stage(
        "stage",
        "function tick(host, f)
            if f ~= 1 then return end
            for _, name in ipairs({ 'rat', 'ogre' }) do
                host.assets.load('enemies/' .. name, function(asset)
                    host.net.spawn(asset.prefab, AT)
                end, { ticks = 3 })
            end
        end",
    );
    let watches = stage("stage", "function tick() end");
    let damaged = Disk::damaged("rat-mesh");
    let disks = [Disk::default(), damaged].map(Arc::new);
    let mut players = [(1, &spawns), (2, &watches)].map(|(id, scene)| {
        let mut player = Player::new(&base_scene(), id);
        let disk = &disks[id as usize - 1];
        player.engine.set_addressed(Some(addressed(disk)));
        player.runtime = player.engine.reset_component(scene, 0).unwrap();
        player.connect(&[3 - id]);
        player
    });
    let mut said = Vec::new();
    for _ in 0..8 {
        let [host, client] = &mut players;
        let sent = host.step();
        client.inbox.extend(deliver(1, &sent));
        let back = client.step();
        said.extend(client.logs());
        host.inbox.extend(deliver(2, &back));
    }
    let [host, client] = &players;
    assert!(host.has("rot-net-1-1") && host.has("rot-net-1-2"));
    assert!(client.has("rot-net-1-2") || client.has("rot-net-1-1"));
    let loaded = client.runtime.loaded_assets();
    let loaded: Vec<_> = loaded.iter().map(|a| (&*a.address, a.state)).collect();
    assert_eq!(loaded, [("Enemies/ogre", LoadedState::InUse)]);
    assert_eq!(disks[1].in_memory(), ["ogre-mesh"]);
    assert!(
        said.iter().any(|line| line.contains("rat-mesh is damaged")),
        "{said:?}"
    );
}
