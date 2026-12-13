//! Regression checks for Move to Folder in the live asset worker.
use super::*;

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

fn run(worker: &ProjectAssets, before: &Snapshot, action: FileAction) -> Vec<String> {
    let result = worker
        .file_action(action, before.store.state_identity())
        .unwrap()
        .recv_timeout(Duration::from_secs(12))
        .unwrap();
    assert!(!result.cancelled, "{result:?}");
    result.errors
}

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
