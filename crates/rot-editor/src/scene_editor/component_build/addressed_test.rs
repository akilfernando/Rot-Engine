//! A build with addresses holds each addressed asset once with what it uses
//! and says what that adds. A build without them is what it was before.
use super::cli_build_test::{headless, player_fixture, tree};
use super::scene_part_test::{empty, object, project, script};
use super::*;
use crate::build_size::SizeReport;
use rot_app::creation::{AddressedList, ADDRESSED_DOCUMENTS, ADDRESSED_LIST};
use rot_app::ResourceRoot;
use rot_scene::component_scene::{Component, ComponentInstance, Geometry, PrefabSource};
use rot_scene::PropertyValue;

/// Write or take away the address in an asset's sidecar, as the Inspector
/// does.
pub(super) fn set_address(root: &Path, source: &str, address: &str) {
    let sidecar = root.join(format!("Assets/{source}.rotmeta"));
    let mut entry: serde_json::Value =
        serde_json::from_slice(&fs::read(&sidecar).unwrap()).unwrap();
    let entry_fields = entry.as_object_mut().expect("one asset in the file");
    if address.is_empty() {
        entry_fields.remove("address");
    } else {
        entry_fields.insert("address".into(), address.into());
    }
    fs::write(sidecar, serde_json::to_vec_pretty(&entry).unwrap()).unwrap();
}

/// Every file of a build but the list of its addressed assets and theirs.
fn scenes_of(build: &Path) -> BTreeMap<PathBuf, (Vec<u8>, bool)> {
    let mut files = tree(build);
    files.retain(|path, _| !path.starts_with(rot_app::creation::ADDRESSED_DIRECTORY));
    files
}

fn assert_same(
    left: &BTreeMap<PathBuf, (Vec<u8>, bool)>,
    right: &BTreeMap<PathBuf, (Vec<u8>, bool)>,
) {
    assert_eq!(
        left.keys().collect::<Vec<_>>(),
        right.keys().collect::<Vec<_>>()
    );
    for (path, file) in left {
        assert!(right[path] == *file, "{} differs", path.display());
    }
}

#[test]
fn a_project_without_addresses_builds_the_same_files() {
    let scratch = tempfile::tempdir().unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let project = scratch.path().join("Canopy Crossing");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let player = player_fixture(scratch.path());
    let build = |name: &str| {
        let out = scratch.path().join(name);
        headless(&project, &out, false, &player).unwrap();
        out
    };
    let never = tree(&build("Never"));
    assert!(never
        .keys()
        .all(|path| !path.starts_with(rot_app::creation::ADDRESSED_DIRECTORY)));

    set_address(&project, "Coin.prefab", "props/coin");
    set_address(&project, "Coin Chime.wav", "sounds/chime");
    let with = build("With");
    assert!(with.join(ADDRESSED_LIST).is_file());
    // An address changes nothing in the scenes either.
    assert_same(&scenes_of(&with), &never);

    set_address(&project, "Coin.prefab", "");
    set_address(&project, "Coin Chime.wav", "");
    assert_same(&tree(&build("Again")), &never);
}

/// The hub project of the scene parts, whose build has the hub, the room,
/// the coin and the floor; with an ogre that only an address brings. Its
/// script throws a rock, which nothing else names.
pub(super) fn ogre_project(root: &Path) {
    project(root);
    fs::rename(root.join("hub.scene.json"), root.join("scene.json")).unwrap();
    super::tests::keep_previous_saves(root, "Ogres");
    let assets = root.join("Assets");
    let triangle = |size: u32| {
        format!("v 0 0 0\nv {size} 0 0\nv 0 0 {size}\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n")
    };
    let ogre = "return { properties = { rock = \"prefab\" }, on_start = function() end }";
    for (file, id, body) in [
        ("Ogre.obj", "ogre-mesh", triangle(3)),
        ("Rock.obj", "rock-mesh", triangle(2)),
        ("Lone.obj", "lone-mesh", triangle(5)),
        ("Ogre.lua", "ogre-script", ogre.to_owned()),
    ] {
        fs::write(assets.join(file), body).unwrap();
        let entry = format!(r#"{{"id":"{id}"}}"#);
        fs::write(assets.join(format!("{file}.rotmeta")), entry).unwrap();
    }
    let mesh = |id: &str, asset: &str| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Imported {
                asset: asset.into(),
            },
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    };
    let publish = |name: &str, id: &str, components: Vec<ComponentInstance>| {
        let mut scene = empty(id);
        scene.objects.push(object(id, name, components));
        let bytes = PrefabSource::from_selection(&scene, id)
            .unwrap()
            .bytes()
            .unwrap();
        let source = format!("Assets/{name}.prefab");
        rot_assets::publish_project_prefab(root, &source, id, None, Some(&bytes)).unwrap();
    };
    publish("Rock", "rock", vec![mesh("rock-mesh-part", "rock-mesh")]);
    publish(
        "Ogre",
        "ogre",
        vec![
            mesh("ogre-mesh-part", "ogre-mesh"),
            script(
                "ogre",
                "ogre-script",
                BTreeMap::from([("rock".into(), PropertyValue::PrefabRef(Some("rock".into())))]),
            ),
        ],
    );
}

#[test]
fn a_build_holds_each_addressed_asset_once_and_names_its_size() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    ogre_project(&root);
    let player = player_fixture(scratch.path());
    let without = scratch.path().join("Without");
    headless(&root, &without, false, &player).unwrap();

    set_address(&root, "Ogre.prefab", "enemies/Ogre");
    set_address(&root, "Rock.prefab", "props/rock");
    set_address(&root, "Floor.obj", "room/floor");
    set_address(&root, "Floor.png", "room/floor-picture");
    let with = scratch.path().join("With");
    headless(&root, &with, false, &player).unwrap();
    assert_same(&scenes_of(&with), &tree(&without));

    let files = tree(&with);
    let own: Vec<_> = files
        .keys()
        .filter(|path| path.starts_with(rot_app::creation::ADDRESSED_DIRECTORY))
        .map(|path| path.to_str().unwrap().replace('\\', "/"))
        .collect();
    // The floor is in the scene's own files, and the rock is there once for
    // the ogre and for itself. The lone mesh has no address.
    assert_eq!(
        own,
        [
            ADDRESSED_DOCUMENTS,
            ADDRESSED_LIST,
            "addressed/ogre-mesh.rotmesh",
            "addressed/rock-mesh.rotmesh",
        ]
    );
    let resources = ResourceRoot::new(&with).unwrap();
    let list = AddressedList::load(&resources).unwrap().unwrap();
    let ogre = list
        .assets
        .iter()
        .find(|asset| asset.address == "enemies/Ogre")
        .unwrap();
    assert_eq!(ogre.prefabs, BTreeSet::from(["ogre".into(), "rock".into()]));
    let documents = list.load_documents(&resources).unwrap();
    assert!(documents.runtime_prefabs.contains_key("rock"));
    assert!(!documents.runtime_prefabs["ogre"]
        .scene()
        .script_files
        .is_empty());

    let report = SizeReport::read(&with, false).unwrap().addressed.unwrap();
    let size = |path: &str| files[Path::new(path)].0.len() as u64;
    let (ogre, rock) = (
        size("addressed/ogre-mesh.rotmesh"),
        size("addressed/rock-mesh.rotmesh"),
    );
    assert_eq!(
        report.assets,
        [
            ("enemies/Ogre".to_owned(), ogre + rock),
            ("props/rock".to_owned(), rock)
        ]
    );
    let own = own.iter().map(|path| size(path));
    assert_eq!((report.files, report.bytes), (4, own.sum()));
    assert!(SizeReport::read(&without, false)
        .unwrap()
        .addressed
        .is_none());
    #[cfg(target_os = "linux")]
    {
        let archive = scratch.path().join("Ogres.tar.gz");
        headless(&root, &archive, true, &player).unwrap();
        let packed = SizeReport::read(&archive, true).unwrap().addressed;
        assert_eq!(packed, Some(report));
    }
}

#[test]
fn an_address_that_cannot_be_loaded_stops_the_build_with_its_path() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    ogre_project(&root);
    let player = player_fixture(scratch.path());
    let refused = |name: &str| {
        let out = scratch.path().join(name);
        let error = headless(&root, &out, false, &player).unwrap_err();
        assert!(!out.exists());
        error.message
    };
    set_address(&root, "Ogre.prefab", "enemies/ogre");
    set_address(&root, "Rock.prefab", "Enemies/Ogre");
    let message = refused("Shared");
    assert!(
        message.contains("Assets/Ogre.prefab") && message.contains("Assets/Rock.prefab"),
        "{message}"
    );

    // One that is broken takes nothing from the other in the editor.
    set_address(&root, "Rock.prefab", "props/rock");
    fs::write(root.join("Assets/Rock.prefab"), "{}").unwrap();
    set_address(&root, "Floor.obj", "room/floor");
    let message = refused("Broken");
    assert!(message.contains("Assets/Rock.prefab"), "{message}");
    let (store, _) = AssetStore::open_project(&root).unwrap();
    let found = crate::scene_editor::addressed_assets::ProjectAddressed::capture(&store);
    let found = found.unwrap().unwrap();
    let addresses: Vec<_> = found.assets.iter().map(|asset| &asset.address).collect();
    assert_eq!(addresses, ["room/floor"]);
    assert!(found.problems.contains_key("props/rock"));
}
