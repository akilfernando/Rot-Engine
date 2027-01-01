use super::*;
use serde_json::json;

struct Rules<F>(F);

impl<F> ImportRules for Rules<F>
where
    F: Fn(&str) -> Result<Value, ImportRefusal> + Send + Sync,
{
    fn choose(&self, source: NewSource) -> Result<Vec<ChosenSettings>, ImportRefusal> {
        let settings = (self.0)(source.path)?;
        Ok(vec![ChosenSettings {
            script: "Editor/rules.lua".into(),
            settings: settings.as_object().unwrap().clone(),
        }])
    }
}

const MODEL: &[u8] = include_bytes!("../tests/fixtures/fbx/skinned_arm.glb");

fn project() -> (tempfile::TempDir, AssetStore) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("Assets")).unwrap();
    let mut png = png::Encoder::new(
        fs::File::create(root.path().join("Assets/a.png")).unwrap(),
        1,
        1,
    );
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header().unwrap();
    writer.write_image_data(&[10, 20, 30, 255]).unwrap();
    let store = AssetStore::open(root.path()).unwrap();
    (root, store)
}

fn import(id: &str) -> AssetMutation {
    AssetMutation::Import {
        id: id.into(),
        source: "Assets/a.png".into(),
    }
}

fn sidecar(root: &Path, name: &str) -> Option<Value> {
    let bytes = fs::read(root.join("Assets").join(name)).ok()?;
    Some(serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn named_settings_win_and_a_scan_keeps_the_sidecar_as_written() {
    let (root, mut store) = project();
    let rules = Rules(|_: &str| {
        Ok(json!({
            "texture_role": "normal_linear", "texture_filter": "pixel",
            "labels": [" ruled "], "address": "wall",
        }))
    });
    let mut request = store.request_at(store.revision(), import("mine")).unwrap();
    assert!(request.is_new_import());
    let applied = request.choose_settings(&rules, &["texture_role"]).unwrap();
    assert_eq!(
        Value::Object(applied),
        json!({"texture_filter": "pixel", "labels": ["ruled"], "address": "wall"})
    );
    store
        .publish_project_request(request.prepare(), || true)
        .unwrap();
    let info = store.asset_info("mine").unwrap();
    assert_eq!(info.texture_role, Some(TextureRole::BaseColor));
    assert_eq!(info.texture_settings.filter, TextureFilterMode::Pixel);
    let written = sidecar(root.path(), "a.png.rotmeta").unwrap();
    assert_eq!(written["labels"], json!(["ruled"]));
    assert_eq!(written["address"], "wall");
    let issues = store.reconcile_project_files(&BTreeSet::new(), || true);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(sidecar(root.path(), "a.png.rotmeta").unwrap(), written);

    // The ID has its settings now; the rules are not asked again.
    let none = Rules(|_: &str| panic!("asked"));
    let refresh = AssetMutation::Refresh { id: "mine".into() };
    let mut request = store.request_at(store.revision(), refresh).unwrap();
    assert!(!request.is_new_import());
    assert!(request.choose_settings(&none, &[]).unwrap().is_empty());
    // A second import of the same file is new, and cannot take the address.
    let role = AssetMutation::ImportTexture {
        id: "rough".into(),
        source: "Assets/a.png".into(),
        role: TextureRole::Roughness,
        settings: Default::default(),
    };
    let mut request = store.request_at(store.revision(), role).unwrap();
    let taken = request.choose_settings(&rules, &["texture_role"]);
    assert!(taken
        .unwrap_err()
        .to_string()
        .contains("which Assets/a.png has"));
}

#[test]
fn a_role_the_request_leaves_out_comes_from_the_rules_once_per_file() {
    let (_root, mut store) = project();
    let rules = Rules(|_: &str| Ok(json!({"texture_role": "normal_linear"})));
    let choose = |store: &AssetStore, id: &str| {
        let mut request = store.request_at(store.revision(), import(id)).unwrap();
        request.choose_settings(&rules, &[]).map(|_| request)
    };
    let request = choose(&store, "one").unwrap();
    store
        .publish_project_request(request.prepare(), || true)
        .unwrap();
    let info = store.asset_info("one").unwrap();
    assert_eq!(info.texture_role, Some(TextureRole::Normal));
    let again = choose(&store, "two").unwrap_err().to_string();
    assert!(again.contains("already registered"), "{again}");
}

#[test]
fn a_refused_or_failed_import_leaves_no_sidecar() {
    let (root, mut store) = project();
    let refuse = Rules(|_: &str| Err(ImportRefusal::Refused("Editor/rules.lua:2: no".into())));
    let wrong = Rules(|_: &str| Ok(json!({"lods": []})));
    for (rules, expected) in [
        (&refuse as &dyn ImportRules, "Editor/rules.lua:2: no"),
        (&wrong, "Editor/rules.lua: a texture has no setting"),
    ] {
        let mut request = store.request_at(store.revision(), import("mine")).unwrap();
        // Naming a setting does not hide that the script is wrong.
        let failure = request.choose_settings(rules, &["lods"]).unwrap_err();
        assert!(failure.to_string().starts_with(expected), "{failure}");
    }
    let pixel = Rules(|_: &str| Ok(json!({"texture_filter": "pixel"})));
    let mut request = store.request_at(store.revision(), import("mine")).unwrap();
    request.choose_settings(&pixel, &[]).unwrap();
    let prepared = request.prepare();
    // The file changes after its import was prepared.
    fs::write(root.path().join("Assets/a.png"), b"other").unwrap();
    assert!(store.publish_project_request(prepared, || true).is_err());
    assert!(sidecar(root.path(), "a.png.rotmeta").is_none());
    assert!(store.asset_info("mine").is_none());
}

#[test]
fn a_model_is_imported_with_the_settings_its_sidecar_gets() {
    let (root, mut store) = project();
    fs::write(root.path().join("Assets/arm.glb"), MODEL).unwrap();
    let rules = Rules(|_: &str| Ok(json!({"import_scale": 2.0})));
    let model = AssetMutation::ImportGlb {
        id: "arm".into(),
        source: "Assets/arm.glb".into(),
    };
    let mut request = store.request_at(store.revision(), model).unwrap();
    request.choose_settings(&rules, &[]).unwrap();
    store
        .publish_project_request(request.prepare(), || true)
        .unwrap();
    let revision = store.revision();
    assert_eq!(store.model("arm").unwrap().import_scale.unwrap().0, 2.0);
    let written = sidecar(root.path(), "arm.glb.rotmeta").unwrap();
    assert_eq!(written["import_scale"], 2.0);
    // The scan after it finds nothing left to do for the model.
    let changed = BTreeSet::from([PathBuf::from("Assets/arm.glb")]);
    fs::remove_file(root.path().join("Assets/a.png")).unwrap();
    let issues = store.reconcile_project_files(&changed, || true);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(store.revision(), revision);
}
