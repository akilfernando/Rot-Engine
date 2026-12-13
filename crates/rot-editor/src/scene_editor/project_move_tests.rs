//! Regression checks for Move to Folder in the live asset worker.
use super::*;

#[cfg(windows)]
#[path = "project_move_windows_tests.rs"]
mod windows;

fn try_move(
    root: &Path,
    before: &Snapshot,
    id: &str,
    source: &str,
    active: impl Fn() -> bool,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return move_linux::move_to_folder(
        &before.store,
        &fs::File::open(root).unwrap(),
        id,
        Path::new(source),
        Path::new(ARCHIVE),
        active,
    )
    .map(drop);
    #[cfg(windows)]
    request(before, id, source)
        .publish(
            &crate::scene_editor::project_startup::ProjectDirectory::capture(root).unwrap(),
            &before.store,
            active,
        )
        .map(drop)
}

const ARCHIVE: &str = "Assets/Archive";
const OBJ: &[u8] = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

fn source_pair(root: &Path, source: &str, id: &str, bytes: &[u8]) {
    put(root, source, bytes);
    put(
        root,
        &format!("{source}.rotmeta"),
        format!(r#"{{"id":"{id}"}}"#).as_bytes(),
    );
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[200; 48])
        .unwrap();
    bytes
}

fn next(worker: &ProjectAssets) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(update) = worker.take_update() {
            return update.unwrap();
        }
        assert!(Instant::now() < deadline, "no asset update");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn start(root: &Path) -> (ProjectAssets, Snapshot) {
    fs::create_dir_all(root.join(ARCHIVE)).unwrap();
    let worker = ProjectAssets::start(root.to_owned(), &Context::default()).unwrap();
    let snapshot = next(&worker);
    (worker, snapshot)
}

#[cfg(target_os = "linux")]
fn run(worker: &ProjectAssets, before: &Snapshot, action: FileAction) -> Vec<String> {
    let result = worker
        .file_action(action, before.store.state_identity())
        .unwrap()
        .recv_timeout(Duration::from_secs(12))
        .unwrap();
    assert!(!result.cancelled, "{result:?}");
    result.errors
}

#[cfg(windows)]
fn request(before: &Snapshot, id: &str, source: &str) -> MoveRequest {
    let store = &before.store;
    let hash = movable_identity(store, id, Path::new(source))
        .unwrap()
        .unwrap_or_else(|| {
            format!(
                "{:x}",
                Sha256::digest(fs::read(store.root().join(source)).unwrap())
            )
        });
    MoveRequest {
        id: id.into(),
        source: source.into(),
        hash,
        folder: ARCHIVE.into(),
        origin_id: before.folder_ids[Path::new(source).parent().unwrap()],
        destination_id: before.folder_ids[Path::new(ARCHIVE)],
        catalog: store.state_identity(),
    }
}

#[cfg(windows)]
fn run(worker: &ProjectAssets, before: &Snapshot, (id, source): (&str, &str)) -> Vec<String> {
    worker
        .move_to_folder(request(before, id, source))
        .unwrap()
        .recv_timeout(Duration::from_secs(12))
        .unwrap()
        .errors
}

#[cfg(windows)]
fn move_to<'a>(id: &'a str, source: &'a str) -> (&'a str, &'a str) {
    (id, source)
}

#[cfg(target_os = "linux")]
fn move_to(id: &str, source: &str) -> FileAction {
    FileAction::Move {
        id: id.into(),
        source: source.into(),
        folder: ARCHIVE.into(),
    }
}

fn refused(
    root: &Path,
    worker: &ProjectAssets,
    before: &Snapshot,
    id: &str,
    source: &str,
    consumer: &str,
) {
    let destination = root
        .join(ARCHIVE)
        .join(Path::new(source).file_name().unwrap());
    let original = fs::read(root.join(source)).unwrap();
    let settings = fs::read(root.join(format!("{source}.rotmeta"))).unwrap();
    let errors = run(worker, before, move_to(id, source));
    assert!(
        errors.iter().any(|error| error.contains(consumer)),
        "{source} moved or did not name {consumer}: {errors:?}"
    );
    assert_eq!(fs::read(root.join(source)).unwrap(), original);
    assert_eq!(
        fs::read(root.join(format!("{source}.rotmeta"))).unwrap(),
        settings
    );
    assert!(!destination.exists());
    assert!(!destination.with_added_extension("rotmeta").exists());
}

#[test]
fn move_to_folder_protects_assets_relative_editor_read_and_write() {
    for (script, statement) in [
        (
            "Editor/tool.lua",
            r#"editor.read_asset("Scripts/helper.lua")"#,
        ),
        (
            "Editor/.helper.lua",
            r#"editor.write_asset([=[Scripts/helper.lua]=], "text")"#,
        ),
        (
            "Editor/tool.lua",
            r#"editor.read_asset('Scripts\x2Fhel\x70er.lua')"#,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        source_pair(root, "Assets/Scripts/helper.lua", "helper", b"return {}\n");
        put(
            root,
            script,
            format!("return {{ run = function(editor) {statement} end }}\n").as_bytes(),
        );
        let (worker, snapshot) = start(root);
        assert_eq!(
            snapshot.store.asset_info("helper").unwrap().status,
            AssetStatus::Ready
        );
        refused(
            root,
            &worker,
            &snapshot,
            "helper",
            "Assets/Scripts/helper.lua",
            script,
        );
    }
}

#[test]
fn move_to_folder_protects_the_imported_game_icon_in_settings() {
    for path in [r"Assets/Title\u0020Card.png", "Assets/Title Card.png"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        source_pair(root, "Assets/Title Card.png", "title", &png());
        put(
            root,
            ".rot-project.json",
            format!(r#"{{"player":{{"icon":"{path}"}}}}"#).as_bytes(),
        );
        let (worker, snapshot) = start(root);
        assert_eq!(
            snapshot.store.asset_info("title").unwrap().status,
            AssetStatus::Ready
        );
        refused(
            root,
            &worker,
            &snapshot,
            "title",
            "Assets/Title Card.png",
            ".rot-project.json",
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn move_to_folder_keeps_a_missing_assets_destination_reserved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source_pair(root, "Assets/First/Prop.obj", "first", OBJ);
    source_pair(root, "Assets/Archive/Prop.obj", "second", OBJ);
    let (worker, snapshot) = start(root);
    let errors = run(
        &worker,
        &snapshot,
        FileAction::Trash("Assets/Archive/Prop.obj".into()),
    );
    assert!(errors.is_empty(), "{errors:?}");
    let missing = next(&worker);
    assert_eq!(
        missing.store.asset_info("second").unwrap().status,
        AssetStatus::Missing
    );
    refused(
        root,
        &worker,
        &missing,
        "first",
        "Assets/First/Prop.obj",
        "Assets/Archive/Prop.obj",
    );
}

#[test]
fn move_to_folder_preserves_rot_yard_script_bindings_and_ignores_comments() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-yard");
    let source = "Assets/Sliding Gate Motion.lua";
    source_pair(
        root,
        source,
        "motion",
        &fs::read(example.join(source)).unwrap(),
    );
    for script in ["Editor/sliding_gate.lua", "Editor/gate_gizmos.lua"] {
        put(root, script, &fs::read(example.join(script)).unwrap());
    }
    let (worker, snapshot) = start(root);
    let errors = run(&worker, &snapshot, move_to("motion", source));
    assert!(errors.is_empty(), "{errors:?}");
    let after = next(&worker);
    let destination = "Assets/Archive/Sliding Gate Motion.lua";
    assert_eq!(
        after.store.asset_info("motion").unwrap().source,
        destination
    );
    drop(worker);
    let reopened = AssetStore::open(root).unwrap();
    assert_eq!(reopened.asset_info("motion").unwrap().source, destination);
    assert_eq!(
        fs::read(example.join(source)).unwrap(),
        fs::read(root.join(destination)).unwrap()
    );
}

fn triangle(texture: Option<&str>) -> Vec<u8> {
    use serde_json::json;
    // Three float3 positions and three float2 UVs, packed little-endian.
    let mut doc = json!({
        "asset":{"version":"2.0"}, "scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}], "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1}}]}],
        "buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAIA/","byteLength":60}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}
        ]
    });
    if let Some(uri) = texture {
        doc["images"] = json!([{"uri":uri}]);
        doc["textures"] = json!([{"source":0}]);
        doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]);
        doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    }
    serde_json::to_vec(&doc).unwrap()
}

#[test]
fn move_to_folder_protects_model_resources_at_both_ends() {
    for (path, uri) in [
        ("Assets/model.gltf", "Title.png"),
        ("Assets/Archive/model.gltf", "Title.png"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        source_pair(root, "Assets/Title.png", "title", &png());
        source_pair(root, path, "model", &triangle(Some(uri)));
        let (worker, snapshot) = start(root);
        assert_eq!(
            snapshot.store.asset_info("title").unwrap().status,
            AssetStatus::Ready
        );
        if path == "Assets/model.gltf" {
            let model = snapshot
                .store
                .model("model")
                .expect("imported model with its external PNG");
            assert_eq!(model.source, path);
            refused(root, &worker, &snapshot, "model", path, "Title.png");
        }
        refused(root, &worker, &snapshot, "title", "Assets/Title.png", path);
    }
}

#[test]
fn move_to_folder_accepts_self_contained_converted_models_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let gltf = triangle(None);
    let fbx = include_bytes!("../../../rot-assets/tests/fixtures/fbx/hierarchy.fbx");
    let entries = [
        ("crate", "model.gltf", &gltf[..]),
        ("tree", "tree.fbx", &fbx[..]),
    ];
    for (id, leaf, bytes) in entries {
        source_pair(root, &format!("Assets/{leaf}"), id, bytes);
    }
    let (worker, mut snapshot) = start(root);
    let original = AssetStore::open(root).unwrap();
    for (id, leaf, _) in entries {
        let path = format!("Assets/{leaf}");
        let model = original.model(id).expect("imported converted model");
        assert_eq!(model.source, path);
        let errors = run(&worker, &snapshot, move_to(id, &path));
        assert!(errors.is_empty(), "{errors:?}");
        snapshot = next(&worker);
    }
    drop(worker);
    let reopened = AssetStore::open(root).unwrap();
    for (id, leaf, bytes) in entries {
        let moved = reopened.model(id).unwrap();
        assert_eq!(moved.source, format!("{ARCHIVE}/{leaf}"));
        assert_eq!(moved.hash, original.model(id).unwrap().hash);
        assert_eq!(fs::read(root.join(&moved.source)).unwrap(), bytes);
    }
}

#[test]
fn move_to_folder_keeps_all_interpretations_and_blocks_modified_settings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "Assets/Prop.obj";
    put(root, source, OBJ);
    let settings = br#"{"imports":[{"id":"flat","mesh_normal_policy":"flat"},{"id":"smooth","mesh_normal_policy":"authored_when_complete"}]}"#;
    put(root, "Assets/Prop.obj.rotmeta", settings);
    let (worker, snapshot) = start(root);
    let store = &snapshot.store;
    store.verify_move_sidecar("flat", source, settings).unwrap();
    for changed in [br#"{"id":"flat","mesh_normal_policy":"flat"}"#.as_slice(),
        br#"{"imports":[{"id":"flat","mesh_normal_policy":"flat"},{"id":"smooth","mesh_normal_policy":"flat"}]}"#] {
        assert!(store.verify_move_sidecar("flat",source,changed).is_err());
    }
    let errors = run(&worker, &snapshot, move_to("flat", source));
    assert!(errors.is_empty(), "{errors:?}");
    let moved = next(&worker);
    drop(worker);
    let reopened = AssetStore::open(root).unwrap();
    for id in ["flat", "smooth"] {
        for current in [&moved.store, &reopened] {
            let original = store.asset_info(id).unwrap();
            let info = current.asset_info(id).unwrap();
            assert_eq!(info.source, "Assets/Archive/Prop.obj");
            assert_eq!(info.status, AssetStatus::Ready);
            assert_eq!(info.mesh_normal_policy, original.mesh_normal_policy);
            assert_eq!(info.hash, original.hash);
        }
    }
    assert_eq!(
        fs::read(root.join("Assets/Archive/Prop.obj.rotmeta")).unwrap(),
        settings
    );
}

#[test]
fn move_to_folder_checks_authored_sidecar_ids_including_clips_and_timelines() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for (base, leaf) in [
        ("rot-platformer/Assets", "Coin.prefab"),
        (
            "content/material-instances/Assets/Materials",
            "Painted Metal.material.json",
        ),
        ("content/animation-clips/Assets", "Bob.anim.json"),
        ("content/timeline-files/Assets", "Gate.timeline.json"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = format!("Assets/{leaf}");
        let bytes = fs::read(examples.join(base).join(leaf)).unwrap();
        source_pair(root, &source, "live", &bytes);
        let (worker, snapshot) = start(root);
        assert!(snapshot
            .store
            .verify_move_sidecar("live", &source, br#"{"id":"swapped"}"#)
            .is_err());
        // The selection can predate a replacement. Never adopt that new ID.
        refused(root, &worker, &snapshot, "previous", &source, "ID");
        let errors = run(&worker, &snapshot, move_to("live", &source));
        assert!(errors.is_empty(), "{leaf}: {errors:?}");
        let latest = next(&worker);
        drop(worker);
        let destination = format!("{ARCHIVE}/{leaf}");
        assert!(
            latest
                .prefabs
                .iter()
                .any(|item| item.id == "live" && item.source == destination)
                || latest
                    .materials
                    .iter()
                    .any(|item| item.id == "live" && item.source == destination)
                || latest
                    .clips
                    .iter()
                    .any(|item| item.id == "live" && item.source == destination)
        );
        let reopened = AssetStore::open(root).unwrap();
        reopened
            .verify_move_sidecar(
                "live",
                &destination,
                &fs::read(root.join(format!("{destination}.rotmeta"))).unwrap(),
            )
            .unwrap();
        assert_eq!(fs::read(root.join(destination)).unwrap(), bytes);
    }
}

#[test]
fn move_to_folder_checks_a_large_model_alongside_an_ordinary_move() {
    // A valid model may exceed the text-document limit even though its
    // geometry uses only a small part of the BIN chunk.
    let mut doc: serde_json::Value = serde_json::from_slice(&triangle(None)).unwrap();
    let length = 33_usize * 1024 * 1024;
    doc["buffers"][0] = serde_json::json!({"byteLength":length});
    let mut json = serde_json::to_vec(&doc).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let total = 28 + json.len() + length;
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend((total as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    bytes.extend((length as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(
        [
            0.0_f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1.,
        ]
        .into_iter()
        .flat_map(f32::to_le_bytes),
    );
    bytes.resize(total, 0);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source_pair(root, "Assets/large.glb", "large", &bytes);
    drop(bytes);
    source_pair(root, "Assets/Prop.obj", "prop", OBJ);
    let (worker, before) = start(root);
    let hash = &before.store.model("large").unwrap().hash;
    let errors = run(&worker, &before, move_to("prop", "Assets/Prop.obj"));
    assert!(errors.is_empty(), "{errors:?}");
    let after = next(&worker);
    assert_eq!(
        after.store.asset_info("prop").unwrap().source,
        "Assets/Archive/Prop.obj"
    );
    assert_eq!(after.store.model("large").unwrap().hash, *hash);
}

#[test]
fn move_to_folder_checks_the_candidate_model_generation() {
    let source = "Assets/model.gltf";
    let bytes = triangle(None);
    let hash = rot_assets::self_contained_model_hash(source, &bytes).unwrap();
    verify_move_contents(&bytes[..], source, bytes.len() as u64, Some(&hash), true).unwrap();
    let mut changed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    changed["nodes"][0]["name"] = serde_json::json!("Changed after import");
    let edited = serde_json::to_vec(&changed).unwrap();
    let error = verify_move_contents(&edited[..], source, edited.len() as u64, Some(&hash), true)
        .unwrap_err();
    assert!(error.contains("Reimport"), "{error}");
}

#[test]
fn move_to_folder_prevents_a_prechecked_icon_from_being_saved_or_replayed_afterwards() {
    use crate::scene_editor::project_startup::ProjectDirectory;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "Assets/Title.png";
    source_pair(root, source, "title", &png());
    let (worker, snapshot) = start(root);
    let project = ProjectDirectory::capture(root).unwrap();
    let pending = project.observe().unwrap();
    let before = pending.raw_player_window().unwrap();
    let mut icon = before.clone();
    icon.icon = Some(source.into());
    // The editor can already have previewed the old location before Move.
    icon.read_icon(&rot_app::ResourceRoot::new(root).unwrap())
        .unwrap()
        .unwrap();
    let errors = run(&worker, &snapshot, move_to("title", source));
    assert!(errors.is_empty(), "{errors:?}");
    let _updated = next(&worker);
    assert!(pending
        .replace_player_window(&before, icon.clone())
        .is_err());
    assert_eq!(
        project.observe().unwrap().raw_player_window().unwrap(),
        before
    );
    icon.icon = Some("Assets/Archive/Title.png".into());
    pending.set_player_window(icon.clone()).unwrap();
    assert_eq!(
        project.observe().unwrap().raw_player_window().unwrap(),
        icon
    );
}

#[test]
fn move_to_folder_checks_a_registered_model_outside_the_assets_tree() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source_pair(root, "Assets/Title.png", "title", &png());
    put(root, "Title.gltf", &triangle(Some("Assets/Title.png")));
    let mut store = AssetStore::open(root).unwrap();
    store.import_glb_at(0, "outside", "Title.gltf").unwrap();
    drop(store);
    let (worker, snapshot) = start(root);
    assert_eq!(
        snapshot.store.model("outside").unwrap().source,
        "Title.gltf"
    );
    refused(
        root,
        &worker,
        &snapshot,
        "title",
        "Assets/Title.png",
        "Title.gltf",
    );
}

fn staged_move_settings(root: &Path) -> Option<PathBuf> {
    fs::read_dir(root.join(ARCHIVE))
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".rot-move-")
        })
        .map(|entry| entry.path())
}

#[test]
#[cfg(target_os = "linux")]
fn move_to_folder_rolls_back_only_its_own_settings_when_publication_fails() {
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        source_pair(root, "Assets/old.obj", "old", OBJ);
        fs::create_dir_all(root.join(ARCHIVE)).unwrap();
        let held_root = fs::File::open(root).unwrap();
        let from = open_folder(&held_root, Path::new("Assets")).unwrap();
        let target = open_folder(&held_root, Path::new(ARCHIVE)).unwrap();
        let old_meta = root.join("Assets/old.obj.rotmeta");
        let new_meta = root.join("Assets/Archive/new.obj.rotmeta");
        let destination = root.join("Assets/Archive/new.obj");
        let error = move_linux::move_asset_pair(&from, "old.obj", &target, "new.obj", None, || {
            if let Some(staged) = staged_move_settings(root) {
                fs::write(&destination, b"another creator").unwrap();
                if replace {
                    fs::rename(staged, root.join("saved.rotmeta")).unwrap();
                    fs::write(&new_meta, b"other settings").unwrap();
                }
            }
            true
        })
        .unwrap_err();
        assert_eq!(fs::read(&destination).unwrap(), b"another creator");
        assert_eq!(fs::read(root.join("Assets/old.obj")).unwrap(), OBJ);
        if replace {
            assert!(!old_meta.exists());
            assert_eq!(fs::read(new_meta).unwrap(), b"other settings");
            assert!(
                error.contains("new.obj.rotmeta") && error.contains("old.obj.rotmeta"),
                "{error}"
            );
        } else {
            assert!(!new_meta.exists());
            assert_eq!(fs::read(old_meta).unwrap(), br#"{"id":"old"}"#);
        }
    }
}

#[test]
#[cfg(target_os = "linux")]
fn move_to_folder_retains_the_prefab_id_after_its_moved_settings_are_replaced() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let bytes = fs::read(examples.join("content/nested-prefabs/Assets/Lantern.prefab")).unwrap();
    for occupied_origin in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let leaf = "Lantern.prefab";
        let source = "Assets/Lantern.prefab";
        let sidecar = "Lantern.prefab.rotmeta";
        source_pair(root, source, "market-lantern", &bytes);
        fs::create_dir_all(root.join(ARCHIVE)).unwrap();
        let held_root = fs::File::open(root).unwrap();
        let from = open_folder(&held_root, Path::new("Assets")).unwrap();
        let target = open_folder(&held_root, Path::new(ARCHIVE)).unwrap();
        let original = root.join("Assets").join(sidecar);
        let moved = root.join(ARCHIVE).join(sidecar);
        let old_content = fs::read(&original).unwrap();
        let (_, input) = read_source_input(&from, leaf, bytes.len()).unwrap();
        let (_, meta) = read_source_input(&from, sidecar, old_content.len()).unwrap();
        let outcome = move_linux::move_asset_pair(
            &from,
            leaf,
            &target,
            leaf,
            Some((&input, &meta, &old_content)),
            || {
                if let Some(staged) = staged_move_settings(root) {
                    fs::rename(staged, root.join("saved.rotmeta")).unwrap();
                    fs::write(&moved, b"other writer").unwrap();
                    if occupied_origin {
                        fs::write(&original, b"other change").unwrap();
                    }
                }
                true
            },
        );
        assert!(outcome.is_err());
        assert!(!root.join(ARCHIVE).join(leaf).exists());
        assert_eq!(fs::read(root.join(source)).unwrap(), bytes);
        assert_eq!(fs::read(&moved).unwrap(), b"other writer");
        if occupied_origin {
            assert_eq!(fs::read(&original).unwrap(), b"other change");
            continue;
        }
        // Normal refresh assigns IDs to unknown files. Reopen twice and
        // check the real reader cannot mint another ID for this prefab.
        for _ in 0..2 {
            let store = AssetStore::open(root).unwrap();
            let (prefabs, issues) = store.read_project_prefabs();
            assert!(issues.is_empty(), "{issues:?}");
            assert_eq!(prefabs[0].id, "market-lantern");
            assert_eq!(fs::read(&original).unwrap(), old_content);
        }
    }
}

/// During the gap between the two renames, another application claims both
/// the destination source and our old settings path. Never give its prefab
/// our ID. The failed operation must leave all three inputs recoverable.
#[test]
fn move_to_folder_never_assigns_an_authored_id_to_a_late_competitor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs/Assets");
    let lantern = fs::read(samples.join("Lantern.prefab")).unwrap();
    let stall = fs::read(samples.join("Market Stall.prefab")).unwrap();
    let source = "Assets/Lantern.prefab";
    let meta = root.join("Assets/Lantern.prefab.rotmeta");
    let destination = root.join("Assets/Archive/Lantern.prefab");
    source_pair(root, source, "lantern", &lantern);
    let settings = fs::read(&meta).unwrap();
    let competing = br#"{"id":"competing"}"#;
    let (worker, before) = start(root);
    drop(worker);
    let active = || {
        if !meta.exists() {
            fs::write(&destination, &stall).unwrap();
            fs::write(&meta, competing).unwrap();
        }
        true
    };
    let result = try_move(root, &before, "lantern", source, active);
    let error = result.expect_err("cannot replace the competing prefab");
    assert_eq!(fs::read(&destination).unwrap(), stall, "{error}");
    assert_eq!(fs::read(root.join(source)).unwrap(), lantern);
    assert_eq!(fs::read(&meta).unwrap(), competing);
    for _ in 0..2 {
        let store = AssetStore::open(root).unwrap();
        let (files, _) = store.read_project_prefabs();
        assert!(
            !files
                .iter()
                .any(|file| file.id == "lantern" && file.source != source),
            "a competing prefab acquired the original ID after: {error}"
        );
        assert_eq!(fs::read(&meta).unwrap(), competing);
    }
    let backup = staged_move_settings(root).expect("original settings kept for recovery");
    assert_eq!(fs::read(&backup).unwrap(), settings);
    assert!(
        error.contains(backup.file_name().unwrap().to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn move_to_folder_restores_the_source_if_final_settings_are_blocked() {
    for block_origin in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = "Assets/Prop.obj";
        let old = root.join(source);
        let old_meta = old.with_added_extension("rotmeta");
        let new = root.join(ARCHIVE).join("Prop.obj");
        let new_meta = new.with_added_extension("rotmeta");
        source_pair(root, source, "prop", OBJ);
        let settings = fs::read(&old_meta).unwrap();
        let (worker, before) = start(root);
        drop(worker);
        let active = || {
            if new.exists() && !old.exists() {
                fs::write(&new_meta, b"other settings").unwrap();
                if block_origin {
                    fs::write(&old, b"other source").unwrap();
                }
            }
            true
        };
        let result = try_move(root, &before, "prop", source, active);
        let error = result.expect_err("cannot replace the competing settings");
        assert_eq!(fs::read(&new_meta).unwrap(), b"other settings");
        if block_origin {
            assert_eq!(fs::read(&old).unwrap(), b"other source");
            assert!(!old_meta.exists());
            assert_eq!(fs::read(&new).unwrap(), OBJ);
            let backup = staged_move_settings(root).unwrap();
            assert_eq!(fs::read(&backup).unwrap(), settings);
            assert!(
                error.contains(backup.file_name().unwrap().to_str().unwrap()),
                "{error}"
            );
        } else {
            assert_eq!(fs::read(&old).unwrap(), OBJ);
            assert_eq!(fs::read(&old_meta).unwrap(), settings);
            assert!(!new.exists() && staged_move_settings(root).is_none());
        }
    }
}

#[test]
fn move_to_folder_reserves_recovery_ids_through_two_imports() {
    let other = b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n";
    let late_settings = br#"{"id":"smooth","mesh_normal_policy":"authored_when_complete"}"#;
    let original = br#"{"id":"flat","mesh_normal_policy":"flat"}"#;
    for competitor in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = "Assets/Prop.obj";
        let old = root.join(source);
        let old_meta = old.with_added_extension("rotmeta");
        let new = root.join(ARCHIVE).join("Prop.obj");
        let new_meta = new.with_added_extension("rotmeta");
        put(root, source, OBJ);
        fs::write(&old_meta, original).unwrap();
        let (worker, before) = start(root);
        drop(worker);
        let accepted = before.store.asset_info("flat").unwrap().hash.clone();
        let active = || {
            if !old_meta.exists() {
                if competitor {
                    fs::write(&new, other).unwrap();
                    fs::write(&old_meta, late_settings).unwrap();
                } else if new.exists() && !old.exists() {
                    fs::write(&new_meta, late_settings).unwrap();
                    fs::write(&old, other).unwrap();
                }
            }
            true
        };
        let result = move_linux::move_to_folder(
            &before.store,
            &fs::File::open(root).unwrap(),
            "flat",
            Path::new(source),
            Path::new(ARCHIVE),
            active,
        );
        assert!(result.is_err());
        let backup = staged_move_settings(root).unwrap();
        for _ in 0..2 {
            let (_worker, after) = start(root);
            assert_eq!(fs::read(&backup).unwrap(), original);
            assert_eq!(after.store.asset_info("flat").unwrap().hash, accepted);
            if competitor {
                assert_eq!(fs::read(&old_meta).unwrap(), late_settings);
                assert_eq!(fs::read(&old).unwrap(), OBJ);
                assert_eq!(fs::read(&new).unwrap(), other);
            } else {
                assert!(
                    !old_meta.exists(),
                    "the old ID was adopted at a competing source"
                );
                assert_eq!(fs::read(&old).unwrap(), other);
                assert_eq!(fs::read(&new).unwrap(), OBJ);
                assert_eq!(fs::read(&new_meta).unwrap(), late_settings);
            }
        }
    }
}
