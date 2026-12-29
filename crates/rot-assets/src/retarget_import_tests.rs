//! Retargeted copies in the catalog: import and reopen of the Retarget
//! sample, a missing source, a source that does not map, a source imported
//! after its target, and a changed Take Clips From list.
use super::*;

fn sample_file(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/retarget/Assets")
        .join(name);
    fs::read(path).unwrap()
}

/// A project holding `files` from the Retarget sample under Assets.
fn project(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    for file in files {
        fs::write(dir.path().join("Assets").join(file), sample_file(file)).unwrap();
    }
    dir
}

const ALL: &[&str] = &[
    "Runner.glb",
    "Runner.glb.rotmeta",
    "Mannequin.glb",
    "Mannequin.glb.rotmeta",
];

fn copies(store: &AssetStore) -> Vec<(String, String)> {
    let model = store.model("mannequin").unwrap();
    model
        .clips
        .iter()
        .map(|(name, clip)| {
            assert_eq!(clip.id, glb::resource_id("mannequin", "clip", name));
            assert!(store.clip(&clip.id).is_some(), "{name} has its payload");
            (name.clone(), clip.from.clone().unwrap())
        })
        .collect()
}

fn runner_copies() -> Vec<(String, String)> {
    ["Run (Runner)", "Wave (Runner)"]
        .map(|name| (name.to_owned(), "runner".to_owned()))
        .to_vec()
}

#[test]
fn the_mannequin_takes_copies_of_the_runner_clips_on_import_and_reopen() {
    let dir = project(ALL);
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mannequin = store.model("mannequin").unwrap();
    assert_eq!(mannequin.retarget_from, ["runner"]);
    assert!(mannequin.retarget_problems.is_empty(), "{mannequin:?}");
    assert_eq!(mannequin.own_clips().count(), 0);
    assert_eq!(copies(&store), runner_copies());
    let run = mannequin.clips["Run (Runner)"].clone();
    assert_eq!(
        run.duration,
        store.model("runner").unwrap().clips["Run"].duration
    );
    // Every copy track animates a Mannequin node.
    assert!(run
        .targets
        .iter()
        .all(|target| mannequin.nodes.contains_key(&target.node)));
    let bytes = store.clip(&run.id).unwrap().clone();

    // The catalog keeps the setting, never the copies.
    let catalog: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join(REGISTRY)).unwrap()).unwrap();
    let entry = &catalog["models"]["mannequin"];
    assert_eq!(entry["retarget_from"], serde_json::json!(["runner"]));
    assert!(entry.get("clips").is_none(), "{entry}");
    assert!(!catalog.to_string().contains("Run (Runner)"));

    // Reopening bakes the same copies again, and a build takes them.
    drop(store);
    let store = AssetStore::open(dir.path()).unwrap();
    assert_eq!(copies(&store), runner_copies());
    assert_eq!(store.clip(&run.id).unwrap(), &bytes);
    let snapshot = store
        .export_snapshot(&BTreeSet::from([run.id.clone()]))
        .unwrap();
    assert_eq!(snapshot.clips()[&run.id], bytes);
    assert_eq!(store.clip_owner(&run.id).unwrap().0.id, "mannequin");
}

#[test]
fn a_missing_or_unmapped_source_leaves_the_target_without_copies_and_says_why() {
    let dir = project(&["Mannequin.glb"]);
    let sidecar = dir.path().join("Assets/Mannequin.glb.rotmeta");
    fs::write(
        &sidecar,
        br#"{"id":"mannequin","retarget_from":["nobody"]}"#,
    )
    .unwrap();
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "the model imports: {issues:?}");
    let mannequin = store.model("mannequin").unwrap();
    assert!(mannequin.clips.is_empty());
    assert_eq!(
        mannequin.retarget_problems,
        ["Mannequin takes clips from \"nobody\", which is not an imported model."]
    );

    // A sphere has no humanoid bones.
    fs::write(
        dir.path().join("Assets/ball.glb"),
        crate::fixtures::sphere_glb(8, 8),
    )
    .unwrap();
    fs::write(
        dir.path().join("Assets/ball.glb.rotmeta"),
        br#"{"id":"ball"}"#,
    )
    .unwrap();
    fs::write(&sidecar, br#"{"id":"mannequin","retarget_from":["ball"]}"#).unwrap();
    let mut store = store;
    let changed = BTreeSet::from([dir.path().join("Assets")]);
    assert!(store.update_project_files(&changed, || true).is_empty());
    let mannequin = store.model("mannequin").unwrap();
    assert!(mannequin.clips.is_empty());
    let [problem] = mannequin.retarget_problems.as_slice() else {
        panic!("{:?}", mannequin.retarget_problems);
    };
    assert!(
        problem.starts_with(
            "Mannequin takes no clips from ball: No bone found for the humanoid Hips, Spine, Head,"
        ),
        "{problem}"
    );
}

#[test]
fn copies_arrive_when_the_source_is_imported_after_the_target() {
    let dir = project(&["Mannequin.glb", "Mannequin.glb.rotmeta"]);
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(store.model("mannequin").unwrap().clips.is_empty());
    assert_eq!(store.model("mannequin").unwrap().retarget_problems.len(), 1);
    for file in ["Runner.glb", "Runner.glb.rotmeta"] {
        fs::write(dir.path().join("Assets").join(file), sample_file(file)).unwrap();
    }
    let changed = BTreeSet::from([dir.path().join("Assets")]);
    assert!(store.update_project_files(&changed, || true).is_empty());
    assert_eq!(copies(&store), runner_copies());
    assert!(store
        .model("mannequin")
        .unwrap()
        .retarget_problems
        .is_empty());
}

#[test]
fn changing_take_clips_from_bakes_or_drops_the_copies() {
    let dir = project(&["Runner.glb", "Runner.glb.rotmeta", "Mannequin.glb"]);
    let sidecar = dir.path().join("Assets/Mannequin.glb.rotmeta");
    fs::write(&sidecar, br#"{"id":"mannequin"}"#).unwrap();
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(store.model("mannequin").unwrap().clips.is_empty());
    let source = "Assets/Mannequin.glb";
    let changed = BTreeSet::from([sidecar.clone()]);
    // The sidecar must still hold what the caller saw.
    assert!(store
        .edit_model_retarget("mannequin", source, &["runner".into()], &[])
        .is_err());
    assert!(store
        .edit_model_retarget("mannequin", source, &[], &["nobody".into()])
        .is_err());
    store
        .edit_model_retarget("mannequin", source, &[], &["runner".into()])
        .unwrap();
    assert!(String::from_utf8(fs::read(&sidecar).unwrap())
        .unwrap()
        .contains("\"retarget_from\""));
    assert!(store.update_project_files(&changed, || true).is_empty());
    assert_eq!(copies(&store), runner_copies());
    let run = store.model("mannequin").unwrap().clips["Run (Runner)"]
        .id
        .clone();

    store
        .edit_model_retarget("mannequin", source, &["runner".into()], &[])
        .unwrap();
    assert!(store.update_project_files(&changed, || true).is_empty());
    let mannequin = store.model("mannequin").unwrap();
    assert!(mannequin.clips.is_empty() && mannequin.retarget_from.is_empty());
    assert!(store.clip(&run).is_none(), "the old copy's payload is gone");
}
