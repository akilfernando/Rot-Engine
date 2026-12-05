use super::tests::{built_scene, executable_fixture};
use super::*;
use crate::scene_editor::component_workspace::lua_completion;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::sync::atomic::AtomicBool;

fn files(root: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
}

fn contains(bytes: &[u8], marker: &str) -> bool {
    bytes
        .windows(marker.len())
        .any(|window| window == marker.as_bytes())
}

/// The completion files sit at the project root for the creator's code
/// editor. Neither a build nor an asset package carries them.
#[test]
fn builds_and_packages_leave_out_the_lua_completion_files() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/P5B-150/completion_build");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("Assets")).unwrap();
    fs::write(
        root.join("Assets/Mover.lua"),
        "return { on_update = function() end }\n",
    )
    .unwrap();
    assert_eq!(
        lua_completion::write(&root, false).unwrap(),
        lua_completion::Outcome::Written
    );
    let markers = [lua_completion::LUARC_MARK, lua_completion::ANNOTATIONS_MARK];
    let (assets, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(
        assets.infos().all(|info| !info.source.contains("luarc")
            && !info.source.contains(lua_completion::ANNOTATIONS_FILE)),
        "the completion files are not assets"
    );

    let path = root.join("scene.json");
    let mut legacy = Scene::empty("completion");
    legacy.objects.push(rot_scene::Object::cube("cube", None));
    ComponentScene::from_legacy(&Session::new(legacy).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let player = root.join(PLAYER);
    fs::write(&player, b"dummy player").unwrap();
    executable_fixture(&player, 0o755);
    let session = ComponentSession::open(&path).unwrap();
    let destination = root.join("built");
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&destination, &player, &AtomicBool::new(false))
        .unwrap();
    let _ = built_scene(&destination);
    let mut found = Vec::new();
    files(&destination, &mut found);
    assert!(!found.is_empty());
    for (path, bytes) in &found {
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(
            name != lua_completion::LUARC_FILE && name != lua_completion::ANNOTATIONS_FILE,
            "{} is in the build",
            path.display()
        );
        for marker in markers {
            assert!(
                !contains(bytes, marker),
                "{} holds {marker}",
                path.display()
            );
        }
    }

    // A package of the whole of Assets, the widest one there is.
    let package = root.join("whole.rotpackage");
    crate::scene_editor::asset_packages::export(&root, Path::new("Assets"), &package).unwrap();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(
        fs::File::open(&package).unwrap(),
    ));
    let mut names = Vec::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        names.push(entry.path().unwrap().to_string_lossy().into_owned());
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        for marker in markers {
            assert!(
                !contains(&bytes, marker),
                "{} holds {marker}",
                names.last().unwrap()
            );
        }
    }
    assert!(
        names.iter().any(|name| name.ends_with("Mover.lua")),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .all(|name| !name.contains("luarc") && !name.contains("rot-lua-api")),
        "{names:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}
