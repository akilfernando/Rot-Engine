//! A scene that holds an addressed asset itself, or a scene that another one
//! follows, changes nothing between editor Play and a build.
use super::addressed_play_test::{build, in_a_build, in_the_editor};
use super::addressed_test::{ogre_project, set_address};
use super::scene_part_test::{empty, object, script};
use super::*;
use crate::scene_editor::PlayAddressed;
use rot_app::creation::AddressedGame;
use rot_behavior::part_assets::AssetFiles;
use rot_behavior::{Engine, Limits, LoadedState, SceneSession};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
};
use rot_scene::PropertyValue;

/// An object that draws the mesh `asset`.
pub(super) fn draws(id: &str, asset: &str) -> ObjectNode {
    let geometry = Geometry::Imported {
        asset: asset.into(),
    };
    let mesh = Component::MeshRenderer {
        geometry,
        tint: [1.0; 4],
        material: None,
        lod_levels: Vec::new(),
        cross_fade: false,
        shapes: Default::default(),
        cast_shadows: Default::default(),
        is_static: false,
    };
    let mesh = ComponentInstance {
        id: format!("{id}-drawn"),
        enabled: true,
        kind: mesh,
    };
    object(id, id, vec![mesh])
}

/// A scene, as a run reads it, whose one script runs `code` on tick 1.
pub(super) fn scripted(id: &str, code: &str) -> ComponentScene {
    let mut scene = empty(id);
    let mut director = script("director", "director", BTreeMap::new());
    if let Component::Script { source_kind, .. } = &mut director.kind {
        *source_kind = None;
    }
    let director = object("director", "Director", vec![director]);
    scene.objects.push(director);
    let file = rot_scene::component_scene::ScriptFile {
        asset_id: "director".into(),
        path: "Assets/Director.lua".into(),
        text: format!(
            "return {{ on_update = function(_, _, _, host)
                if host.frame() == 1 then {code} end
            end }}"
        ),
    };
    scene.script_files.insert("director".into(), file);
    scene
}

/// The ogre with the rock it throws, and the floor, in the scene itself.
pub(super) fn standing() -> [ObjectNode; 2] {
    let mut ogre = draws("own-ogre", "ogre-mesh");
    let rock = PropertyValue::PrefabRef(Some("rock".into()));
    let throws = BTreeMap::from([("rock".to_owned(), rock)]);
    let throws = script("own-ogre", "ogre-script", throws);
    ogre.components.push(throws);
    [ogre, draws("own-floor", "room-mesh")]
}

fn project_with(root: &Path, script_text: &str, objects: &[ObjectNode]) -> ComponentScene {
    ogre_project(root);
    fs::write(root.join("Assets/Director.lua"), script_text).unwrap();
    let sidecar = root.join("Assets/Director.lua.rotmeta");
    fs::write(sidecar, r#"{"id":"director"}"#).unwrap();
    set_address(root, "Ogre.prefab", "enemies/ogre");
    set_address(root, "Floor.obj", "room/floor");
    let mut stage = empty("stage");
    let director = script("director", "director", BTreeMap::new());
    stage
        .objects
        .push(object("director", "Director", vec![director]));
    stage.objects.extend_from_slice(objects);
    fs::remove_file(root.join("scene.json")).unwrap();
    stage.save_new(root.join("scene.json")).unwrap();
    stage
}

#[test]
fn a_scene_with_the_assets_in_it_is_told_on_the_same_ticks() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    let code = r#"
    local AT = { translation = { 1, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } }
    return { on_update = function(_, _, _, host)
        local function load(address)
            host.assets.load(address, function(asset)
                host.log(host.frame() .. " " .. address)
                if asset.kind == "prefab" then host.spawn(asset.prefab, AT) end
                asset:release()
            end)
        end
        local tick = host.frame()
        if tick == 1 or tick == 50 then
            load("enemies/ogre")
            load("room/floor")
        end
    end }"#;
    let stage = project_with(&root, code, &standing());
    let (store, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let (editor, most) = in_the_editor(&stage, &store, 90);
    let (game, in_build) = in_a_build(&build(&root), 90);
    for (tick, (editor, game)) in editor.iter().zip(&game).enumerate() {
        assert_eq!(editor, game, "tick {}", tick + 1);
    }
    let said: Vec<_> = editor.iter().flat_map(|(logs, _, _)| logs).collect();
    let expected = [
        "31 enemies/ogre",
        "31 room/floor",
        "51 enemies/ogre",
        "51 room/floor",
    ];
    assert_eq!(said, expected);
    // A build reads neither file again, so a load adds nothing.
    assert!(most > 0 && in_build == 0, "{most} and {in_build} bytes");
}

/// An asset a script keeps is there with the next tick of the next scene,
/// whichever of the two scenes holds its files itself.
#[test]
fn a_kept_asset_is_told_on_the_same_tick_whichever_scene_has_its_files() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    project_with(&root, "return { on_update = function() end }", &standing());
    let (store, _) = AssetStore::open_project(&root).unwrap();
    let play = PlayAddressed::capture(&store).unwrap().unwrap();
    let game = AddressedGame::load(&rot_app::ResourceRoot::new(build(&root)).unwrap());
    let game = game.unwrap().unwrap();
    let all = store.mesh_snapshots();
    let first = scripted(
        "stage",
        "host.assets.load('enemies/ogre', function(asset) asset:keep() end, { ticks = 1 })",
    );
    let next = scripted(
        "next",
        "host.assets.load('enemies/ogre', function() host.log(host.frame()) end)",
    );
    let engine = |own: Option<&[&str]>| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let (meshes, assets) = match own {
            None => (all.clone(), Arc::clone(&play.assets)),
            Some(own) => {
                let mut meshes = all.clone();
                meshes.retain(|id, _| own.contains(&id.as_str()));
                let own = AssetFiles {
                    meshes: meshes.keys().cloned().collect(),
                    ..AssetFiles::default()
                };
                (meshes, game.for_scene(own))
            }
        };
        engine.set_collision_meshes(Arc::new(meshes));
        engine.set_addressed(Some(assets));
        engine
    };
    let run = |here: Option<&[&str]>, there: Option<&[&str]>| {
        let files = ["stage", "next"].map(|id| (format!("{id}.scene.json"), id.to_owned()));
        let session = SceneSession::new(files.into(), "stage.scene.json".into());
        let mut before = engine(here);
        let mut run = before
            .reset_component_with_session(&first, 0, false, session)
            .unwrap();
        (0..5).for_each(|_| before.step(&mut run).unwrap());
        let session = run.scene_session_for("next.scene.json".into());
        let mut after = engine(there);
        let mut run = after
            .reset_component_with_session(&next, 0, false, session)
            .unwrap();
        let state = run.loaded_assets().first().map(|asset| asset.state);
        assert_eq!(state, Some(LoadedState::Held));
        let mut told = Vec::new();
        for _ in 0..40 {
            after.step(&mut run).unwrap();
            told.extend(run.take_script_logs().into_iter().map(|log| log.message));
        }
        assert!(run.meshes().unwrap().contains_key("ogre-mesh"));
        assert!(run.meshes().unwrap().contains_key("rock-mesh"));
        told
    };
    assert_eq!(run(None, None), ["2"], "in the editor");
    let (some, none): (&[&str], &[&str]) = (&["ogre-mesh"], &[]);
    for (here, there) in [(none, none), (some, none), (none, some), (some, some)] {
        assert_eq!(run(Some(here), Some(there)), ["2"], "{here:?} {there:?}");
    }
}
