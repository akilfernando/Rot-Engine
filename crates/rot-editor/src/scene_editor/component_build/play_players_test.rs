//! P5B-242: Play with several players cooks the net-session sample once
//! into `.rot-cache/play-players/`, reuses it while nothing changes, and
//! cooks again when a scene does.
use super::play_players::{PlayCook, FOLDER};
use super::*;
use crate::scene_editor::project_startup::ProjectDirectory;

/// Every project file outside `.rot-cache`, with its bytes. The empty
/// `.*.rot-lock` files Build's capture takes to read a scene are left out:
/// they are ignored by git and hold no project data.
fn project_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_name() == ".rot-cache"
                || entry.file_name().to_string_lossy().ends_with(".rot-lock")
            {
                continue;
            }
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
            } else {
                files.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    files
}

pub(in crate::scene_editor) fn net_session_copy() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("play-players-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/net-session"),
        project.path(),
    );
    project
}

pub(in crate::scene_editor) fn unassigned_net_session_copy() -> tempfile::TempDir {
    let project = net_session_copy();
    let file = project.path().join(".rot-project.json");
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings
        .as_object_mut()
        .unwrap()
        .remove("game_identity")
        .unwrap();
    fs::write(&file, serde_json::to_vec(&settings).unwrap()).unwrap();
    project
}

#[test]
fn play_players_cook_without_an_id_and_refresh_discovery_after_a_fork() {
    use crate::scene_editor::project_startup::GameIdentity;
    let project = unassigned_net_session_copy();
    let root = project.path().canonicalize().unwrap();
    let directory = ProjectDirectory::capture(&root).unwrap();
    let (assets, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let scene = "session.scene.json";
    let session = ComponentSession::open(root.join(scene)).unwrap();
    let cook = || {
        let cooked = PlayCook::capture(&directory, &session, scene, Some(&assets))
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(cooked.descriptor).unwrap()).unwrap();
        (cooked.reused, manifest["game_name"].clone())
    };
    let before = project_files(&root);
    assert_eq!(cook(), (false, serde_json::Value::Null));
    assert_eq!(cook(), (true, serde_json::Value::Null));
    assert_eq!(project_files(&root), before);
    for _ in 0..2 {
        let id = GameIdentity::fresh().unwrap();
        let key = serde_json::Value::String(id.raw_key());
        directory.observe().unwrap().set_game_identity(id).unwrap();
        assert_eq!(cook(), (false, key.clone()));
        assert_eq!(cook(), (true, key));
    }
}

#[test]
fn play_players_cook_once_reuse_the_folder_and_cook_again_after_a_change() {
    let project = net_session_copy();
    let root = project.path().canonicalize().unwrap();
    let directory = ProjectDirectory::capture(&root).unwrap();
    let (assets, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let before = project_files(&root);
    let cook = |file: &str| {
        let session = ComponentSession::open(root.join(file)).unwrap();
        let cooked = PlayCook::capture(&directory, &session, file, Some(&assets))
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        assert!(!session.is_dirty());
        cooked
    };

    let first = cook("session.scene.json");
    assert!(!first.reused);
    assert_eq!(
        first.descriptor,
        root.join(FOLDER).join("game").join(DESCRIPTOR_NAME)
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&first.descriptor).unwrap()).unwrap();
    // The display title is project-wide; the packed scene, not the title,
    // identifies which room starts the cooked game.
    assert_eq!(manifest["title"], "Net Session");
    let game_name = manifest["game_name"].as_str().unwrap().to_owned();
    let resources = rot_app::ResourceRoot::new(first.descriptor.parent().unwrap()).unwrap();
    let creation = CreationManifest::load(&resources).unwrap();
    assert_eq!(
        creation.load_runtime_scene(&resources).unwrap().scene().id,
        "net-session"
    );
    let catalog: serde_json::Value = serde_json::from_slice(
        &fs::read(first.descriptor.with_file_name(SCENE_CATALOG_NAME)).unwrap(),
    )
    .unwrap();
    let ids: Vec<_> = catalog["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scene| scene["scene_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["net-session", "net-session-room"]);
    // The extra players run the editor's own rot-player: nothing is copied.
    assert!(!first.descriptor.with_file_name(APPLICATION).exists());

    // Nothing changed: the same folder, not cooked again.
    let written = fs::metadata(&first.descriptor).unwrap().modified().unwrap();
    let second = cook("session.scene.json");
    assert!(second.reused);
    assert_eq!(second.descriptor, first.descriptor);
    assert_eq!(
        fs::metadata(&second.descriptor)
            .unwrap()
            .modified()
            .unwrap(),
        written
    );

    // A saved change to another scene in Build cooks again.
    let room = root.join("room.scene.json");
    let text = fs::read_to_string(&room).unwrap();
    fs::write(&room, text.replacen("\"Floor\"", "\"Floor 2\"", 1)).unwrap();
    assert_ne!(fs::read_to_string(&room).unwrap(), text);
    let third = cook("session.scene.json");
    assert!(!third.reused);
    fs::write(&room, &text).unwrap();

    // Starting from the other scene puts it first.
    let fourth = cook("room.scene.json");
    assert!(!fourth.reused);
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&fourth.descriptor).unwrap()).unwrap();
    assert_eq!(manifest["title"], "Net Session");
    assert_eq!(manifest["game_name"], game_name);
    let resources = rot_app::ResourceRoot::new(fourth.descriptor.parent().unwrap()).unwrap();
    let creation = CreationManifest::load(&resources).unwrap();
    assert_eq!(
        creation.load_runtime_scene(&resources).unwrap().scene().id,
        "net-session-room"
    );

    // Cooking wrote only inside .rot-cache.
    assert_eq!(project_files(&root), before);
}
