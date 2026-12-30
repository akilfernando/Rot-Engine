use super::*;

const MATERIAL: &[u8] =
    br#"{"format":"rot-material","format_version":1,"material":{"name":"Rust","tint":[0.7,0.2,0.1]}}"#;

fn wall() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[9, 9, 9]).unwrap();
    drop(writer);
    bytes
}

/// Two textures and a material, with the IDs of the textures.
fn project() -> (tempfile::TempDir, AssetStore, [String; 2]) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    for name in ["a", "b"] {
        fs::write(dir.path().join(format!("Assets/{name}.png")), wall()).unwrap();
    }
    let material = "Assets/Rust.material.json";
    publish_project_material(dir.path(), material, "rust", None, Some(MATERIAL)).unwrap();
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let id = |source: &str| {
        let mut infos = store.infos();
        infos.find(|info| info.source == source).unwrap().id.clone()
    };
    let ids = [id("Assets/a.png"), id("Assets/b.png")];
    (dir, store, ids)
}

fn edit(id: &str, source: &str, before: &str, after: &str) -> ImportEdit {
    ImportEdit {
        id: id.into(),
        source: source.into(),
        before: ImportValue::Address(before.into()),
        after: ImportValue::Address(after.into()),
    }
}

fn give(
    store: &AssetStore,
    id: &str,
    source: &str,
    before: &str,
    after: &str,
) -> Result<(), String> {
    let edits = [edit(id, source, before, after)];
    let published = store.publish_import_edits(&edits, &|| true);
    published.map(drop).map_err(|error| error.to_string())
}

fn found(store: &AssetStore) -> Vec<(String, String)> {
    let addresses = store.read_project_addresses();
    assert!(addresses.problems.is_empty(), "{addresses:?}");
    let assets = addresses.assets.into_values();
    assets.map(|asset| (asset.address, asset.source)).collect()
}

#[test]
fn an_address_is_one_name_with_parts_between_slashes() {
    assert_eq!(
        checked_address("  enemies/Big Ogre ").unwrap(),
        "enemies/Big Ogre"
    );
    assert_eq!(checked_address("Ögre").unwrap(), "Ögre");
    assert_eq!(address_key(" Enemies/ÖGRE "), "enemies/ögre");
    assert!(checked_address(&"é".repeat(64)).is_ok());
    let long = "é".repeat(65);
    for refused in [
        "", "   ", "/", "/ogre", "ogre/", "a//b", "a /b", "a/ b", "a\\b", "a\"b", "a\nb", &long,
    ] {
        assert!(checked_address(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn an_address_is_in_the_sidecar_alone_and_goes_with_the_file() {
    let (dir, mut store, [a, _]) = project();
    let sidecar = dir.path().join("Assets/a.png.rotmeta");
    let plain = fs::read(&sidecar).unwrap();
    let catalog = fs::read(dir.path().join(REGISTRY)).unwrap();
    give(&store, &a, "Assets/a.png", "", " walls/Brick ").unwrap();
    assert_eq!(
        found(&store),
        [("walls/Brick".into(), "Assets/a.png".into())]
    );
    assert_eq!(fs::read(dir.path().join(REGISTRY)).unwrap(), catalog);
    let asset = &store.read_project_addresses().assets["walls/brick"];
    assert_eq!(
        (asset.id.as_str(), asset.kind),
        (a.as_str(), AddressKind::Texture)
    );

    // A move or a rename takes it along.
    fs::create_dir(dir.path().join("Assets/Walls")).unwrap();
    for suffix in ["", ".rotmeta"] {
        let from = dir.path().join(format!("Assets/a.png{suffix}"));
        fs::rename(
            from,
            dir.path().join(format!("Assets/Walls/brick.png{suffix}")),
        )
        .unwrap();
    }
    let changed = ["Assets/a.png", "Assets/Walls/brick.png"].map(PathBuf::from);
    let issues = store.reconcile_project_files(&changed.into(), || true);
    assert!(issues.is_empty(), "{issues:?}");
    let moved = "Assets/Walls/brick.png";
    assert_eq!(found(&store), [("walls/Brick".into(), moved.into())]);

    // Without one the file is as it was.
    assert!(
        give(&store, &a, moved, "other", "").is_err(),
        "it changed meanwhile"
    );
    give(&store, &a, moved, "walls/Brick", "").unwrap();
    assert!(found(&store).is_empty());
    let sidecar = dir.path().join("Assets/Walls/brick.png.rotmeta");
    assert_eq!(fs::read(sidecar).unwrap(), plain);
}

#[test]
fn a_second_asset_cannot_take_an_address() {
    let (dir, store, [a, b]) = project();
    give(&store, &a, "Assets/a.png", "", "walls/brick").unwrap();
    let refused = give(&store, &b, "Assets/b.png", "", "Walls/BRICK").unwrap_err();
    assert!(
        refused.contains("Assets/a.png") && refused.contains("Assets/b.png"),
        "{refused}"
    );
    // Its own may change in case, and two may change places in one step.
    give(&store, &a, "Assets/a.png", "walls/brick", "Walls/Brick").unwrap();
    give(&store, &b, "Assets/b.png", "", "stone").unwrap();
    let swap = [
        edit(&a, "Assets/a.png", "Walls/Brick", "stone"),
        edit(&b, "Assets/b.png", "stone", "walls/brick"),
    ];
    store.publish_import_edits(&swap, &|| true).unwrap();
    assert_eq!(
        found(&store),
        [
            ("stone".into(), "Assets/a.png".into()),
            ("walls/brick".into(), "Assets/b.png".into())
        ]
    );
    let both = [
        edit(&a, "Assets/a.png", "stone", "one"),
        edit("rust", "Assets/Rust.material.json", "", "ONE"),
    ];
    assert!(store.publish_import_edits(&both, &|| true).is_err());

    // Written by hand or merged: both paths are named and the rest is used.
    let sidecar = dir.path().join("Assets/Rust.material.json.rotmeta");
    fs::write(sidecar, br#"{"id":"rust","address":"STONE"}"#).unwrap();
    let addresses = store.read_project_addresses();
    let problem = &addresses.problems["stone"];
    assert!(
        problem.contains("Assets/a.png") && problem.contains("Assets/Rust.material.json"),
        "{problem}"
    );
    assert_eq!(addresses.problem_of("rust"), Some(problem.as_str()));
    assert_eq!(addresses.problem_of(&a), Some(problem.as_str()));
    let keys: Vec<_> = addresses.assets.keys().collect();
    assert_eq!(keys, ["walls/brick"]);
}

#[test]
fn a_bad_address_in_a_file_costs_only_that_address() {
    let (dir, store, [a, _]) = project();
    give(&store, &a, "Assets/a.png", "", "wall").unwrap();
    fs::write(dir.path().join("Assets/door.lua"), "return {}").unwrap();
    for (file, text) in [
        (
            "Rust.material.json",
            r#"{"id":"rust","address":"metal//rust"}"#,
        ),
        ("door.lua", r#"{"id":"door","address":"door"}"#),
    ] {
        fs::write(dir.path().join(format!("Assets/{file}.rotmeta")), text).unwrap();
    }
    let (store, issues) = AssetStore::open_project(store.root()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let (materials, issues) = store.read_project_materials();
    assert!(materials.len() == 1 && issues.is_empty(), "{issues:?}");
    let addresses = store.read_project_addresses();
    assert_eq!(addresses.assets.len(), 1);
    assert!(addresses.problems["metal//rust"].starts_with("Assets/Rust.material.json: "));
    assert!(addresses.problems["door"].starts_with("Assets/door.lua: "));
    assert!(give(&store, "door", "Assets/door.lua", "door", "gate").is_err());
    give(&store, "door", "Assets/door.lua", "door", "").unwrap();
}

#[test]
fn a_duplicate_has_no_address_and_a_saved_material_keeps_its_own() {
    let (dir, mut store, [a, _]) = project();
    let labels = ImportEdit {
        before: ImportValue::Labels(Vec::new()),
        after: ImportValue::Labels(vec!["metal".into()]),
        ..edit("rust", "Assets/Rust.material.json", "", "")
    };
    store.publish_import_edits(&[labels], &|| true).unwrap();
    let rust = "Assets/Rust.material.json";
    give(&store, "rust", rust, "", "rust").unwrap();
    give(&store, &a, "Assets/a.png", "", "wall").unwrap();
    for (source, copy) in [
        ("Assets/a.png", "Assets/a 2.png"),
        (rust, "Assets/Rust 2.material.json"),
    ] {
        fs::copy(dir.path().join(source), dir.path().join(copy)).unwrap();
        store
            .duplicate_import_settings(source, copy, || true)
            .unwrap();
        let copy = [PathBuf::from(copy)];
        assert!(store
            .reconcile_project_files(&copy.into(), || true)
            .is_empty());
    }
    assert_eq!(store.read_project_materials().0.len(), 2);
    let one_each = [
        ("rust".into(), rust.into()),
        ("wall".into(), "Assets/a.png".into()),
    ];
    assert_eq!(found(&store), one_each);

    let mut changed = MATERIAL.to_vec();
    changed.push(b'\n');
    publish_project_material(dir.path(), rust, "rust", Some(MATERIAL), Some(&changed)).unwrap();
    assert_eq!(found(&store), one_each);
}
