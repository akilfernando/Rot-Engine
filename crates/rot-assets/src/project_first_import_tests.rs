use super::*;
use serde_json::json;
use std::sync::Mutex;

/// Answers from a closure, and counts how often each file was asked about.
struct Rules<F> {
    answer: F,
    asked: Mutex<Vec<String>>,
}

impl<F> ImportRules for Rules<F>
where
    F: Fn(NewSource) -> Result<Vec<Value>, ImportRefusal> + Send + Sync,
{
    fn choose(&self, source: NewSource) -> Result<Vec<ChosenSettings>, ImportRefusal> {
        self.asked.lock().unwrap().push(source.path.to_owned());
        Ok((self.answer)(source)?
            .into_iter()
            .enumerate()
            .map(|(index, settings)| ChosenSettings {
                script: format!("Editor/{index}.lua"),
                settings: settings.as_object().unwrap().clone(),
            })
            .collect())
    }
}

fn rules<F>(answer: F) -> Arc<Rules<F>>
where
    F: Fn(NewSource) -> Result<Vec<Value>, ImportRefusal> + Send + Sync,
{
    Arc::new(Rules {
        answer,
        asked: Mutex::default(),
    })
}

fn picture(path: &Path) {
    wide_picture(path, 1);
}

fn wide_picture(path: &Path, width: u32) {
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let pixels = [10, 20, 30, 255].repeat(width as usize);
    writer.write_image_data(&pixels).unwrap();
}

fn project() -> (tempfile::TempDir, AssetStore) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("Assets")).unwrap();
    let store = AssetStore::open(root.path()).unwrap();
    (root, store)
}

fn scan(store: &mut AssetStore, first: &mut FirstImports) -> Vec<String> {
    store
        .reconcile_project_files_with_rules(&BTreeSet::new(), None, first, || true)
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn sidecar(root: &Path, source: &str) -> Option<Value> {
    let bytes = fs::read(root.join(format!("{source}.rotmeta"))).ok()?;
    Some(serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn a_new_file_gets_the_chosen_settings_and_a_later_choice_wins_by_setting() {
    let (root, mut store) = project();
    picture(&root.path().join("Assets/old.png"));
    // Imported before there were rules.
    assert!(scan(&mut store, &mut FirstImports::default()).is_empty());
    let old = sidecar(root.path(), "Assets/old.png").unwrap();
    picture(&root.path().join("Assets/new.png"));
    let chooser = rules(|source: NewSource| {
        assert_eq!(source.kind, "texture");
        Ok(vec![
            json!({"texture_filter": "pixel", "texture_max_size": 512, "labels": ["b", "a"]}),
            json!({"texture_max_size": 256, "address": " ui/new "}),
        ])
    });
    let mut first = FirstImports::new(Some(chooser.clone()));
    assert_eq!(scan(&mut store, &mut first), [""; 0]);
    let new = sidecar(root.path(), "Assets/new.png").unwrap();
    assert_eq!(new["texture_filter"], "pixel");
    assert_eq!(new["texture_max_size"], 256);
    assert_eq!(new["labels"], json!(["a", "b"]));
    assert_eq!(new["address"], "ui/new");
    let info = store.asset_info(new["id"].as_str().unwrap()).unwrap();
    assert_eq!(info.texture_settings.max_size, Some(256));
    // Only the first import asks.
    assert_eq!(sidecar(root.path(), "Assets/old.png").unwrap(), old);
    assert!(scan(&mut store, &mut first).is_empty());
    assert_eq!(*chooser.asked.lock().unwrap(), ["Assets/new.png"]);
    assert_eq!(first.without_rules, 0);
}

#[test]
fn no_choice_writes_the_bytes_an_import_without_rules_writes() {
    let written = |mut first: FirstImports| {
        let (root, mut store) = project();
        picture(&root.path().join("Assets/a.png"));
        fs::write(root.path().join("Assets/b.lua"), "return {}").unwrap();
        assert!(scan(&mut store, &mut first).is_empty());
        let read = |name: &str| fs::read(root.path().join(name)).unwrap();
        (
            (read("Assets/a.png.rotmeta"), read("Assets/b.lua.rotmeta")),
            first.without_rules,
        )
    };
    let (plain, counted) = written(FirstImports::default());
    assert_eq!(counted, 2);
    let nothing = rules(|_: NewSource| Ok(vec![json!({})]));
    assert_eq!(written(FirstImports::new(Some(nothing))), (plain, 0));
}

#[test]
fn a_refused_file_is_kept_out_until_it_or_the_rules_change_and_others_import() {
    let (root, mut store) = project();
    let bad = root.path().join("Assets/Bad Name.png");
    picture(&bad);
    picture(&root.path().join("Assets/good.png"));
    let chooser = rules(|source: NewSource| {
        if source.path.contains(' ') {
            Err(ImportRefusal::Refused("no spaces".into()))
        } else {
            Ok(vec![])
        }
    });
    let mut first = FirstImports::new(Some(chooser.clone()));
    let refused = ["Assets/Bad Name.png: no spaces"];
    assert_eq!(scan(&mut store, &mut first), refused);
    assert!(sidecar(root.path(), "Assets/Bad Name.png").is_none());
    assert!(sidecar(root.path(), "Assets/good.png").is_some());
    // Told at every scan, asked once.
    assert_eq!(scan(&mut store, &mut first), refused);
    let asked = || {
        let asked = chooser.asked.lock().unwrap();
        asked.iter().filter(|path| path.contains(' ')).count()
    };
    assert_eq!(asked(), 1);
    // A changed file is asked about again.
    wide_picture(&bad, 64);
    assert_eq!(scan(&mut store, &mut first), refused);
    assert_eq!(asked(), 2);
    // So is every refused file under other rules.
    let again = first.set_rules(Some(rules(|_: NewSource| Ok(vec![]))));
    assert_eq!(again, [PathBuf::from("Assets/Bad Name.png")].into());
    assert!(scan(&mut store, &mut first).is_empty());
    assert!(sidecar(root.path(), "Assets/Bad Name.png").is_some());
}

#[test]
fn a_stopped_choice_is_not_kept_as_a_refusal() {
    let (root, mut store) = project();
    picture(&root.path().join("Assets/a.png"));
    let stopped = rules(|_: NewSource| Err(ImportRefusal::Stopped));
    let mut first = FirstImports::new(Some(stopped));
    assert_eq!(scan(&mut store, &mut first).len(), 1);
    assert!(sidecar(root.path(), "Assets/a.png").is_none());
    let again = first.set_rules(None);
    assert_eq!(again, [PathBuf::from("Assets/a.png")].into());
    assert!(scan(&mut store, &mut first).is_empty());
    assert!(sidecar(root.path(), "Assets/a.png").is_some());
}

#[test]
fn a_setting_that_does_not_fit_names_the_script_and_writes_nothing() {
    for (settings, expected) in [
        (
            json!({"sound_encoding": "flac_high"}),
            "no setting \"sound_encoding\"",
        ),
        (json!({"id": "mine"}), "no setting \"id\""),
        (
            json!({"texture_filter": "soft"}),
            "texture_filter: unknown variant",
        ),
        (json!({"texture_max_size": 500}), "Max Size"),
        (json!({"texture_role": 4}), "texture_role: "),
        (json!({"address": "a//b"}), "address"),
        (json!({"labels": ["x".repeat(5000)]}), ""),
    ] {
        let (root, mut store) = project();
        picture(&root.path().join("Assets/a.png"));
        let chooser = rules(move |_: NewSource| Ok(vec![json!({}), settings.clone()]));
        let mut first = FirstImports::new(Some(chooser.clone()));
        let told = scan(&mut store, &mut first);
        assert_eq!(told.len(), 1, "{expected}: {told:?}");
        assert!(
            told[0].starts_with("Assets/a.png: Editor/1.lua: ") && told[0].contains(expected),
            "{expected}: {told:?}"
        );
        assert!(sidecar(root.path(), "Assets/a.png").is_none());
        assert_eq!(scan(&mut store, &mut first), told);
        assert_eq!(chooser.asked.lock().unwrap().len(), 1);
    }
}

#[test]
fn an_address_is_given_to_one_file_only() {
    let (root, mut store) = project();
    for name in ["a", "b"] {
        picture(&root.path().join(format!("Assets/{name}.png")));
    }
    let same = rules(|_: NewSource| Ok(vec![json!({"address": "Hero"})]));
    let mut first = FirstImports::new(Some(same));
    let told = scan(&mut store, &mut first);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Assets/b.png: ") && told[0].contains("Assets/a.png has"));
    assert!(sidecar(root.path(), "Assets/b.png").is_none());
    let addresses = store.read_project_addresses();
    assert_eq!(addresses.assets["hero"].source, "Assets/a.png");
    assert!(addresses.problems.is_empty());
    // It is free again when the other file goes.
    fs::remove_file(root.path().join("Assets/a.png")).unwrap();
    fs::remove_file(root.path().join("Assets/a.png.rotmeta")).unwrap();
    scan(&mut store, &mut first);
    assert!(sidecar(root.path(), "Assets/b.png").is_some());
}

#[test]
fn every_kind_takes_its_own_settings_and_an_empty_list() {
    let entry = |importer: Importer| importer.metadata("asset".into());
    let model = Importer::Model;
    let chosen = |source: &str, importer: Importer, settings: Value| {
        apply(
            source,
            importer,
            entry(importer),
            settings.as_object().unwrap(),
        )
    };
    let settings = json!({"import_scale": 0.01, "lods": [0.5, 0.25], "labels": {}});
    let result = chosen("Assets/a.glb", model, settings).unwrap();
    assert_eq!(result.import_scale, Some(ImportScale(0.01)));
    assert_eq!(result.lods.len(), 2);
    assert!(chosen("Assets/a.glb", model, json!({"lods": [2]})).is_err());
    assert!(chosen("Assets/a.glb", model, json!({"import_scale": 0})).is_err());
    assert!(chosen("Assets/a.glb", model, json!({"address": "a"})).is_err());
    // A scale of 1 is not written, as the Inspector does not.
    let one = chosen("Assets/a.glb", model, json!({"import_scale": 1})).unwrap();
    assert_eq!(one, entry(model));
    let mesh = Importer::Asset(AssetKind::Mesh);
    let flat = json!({"mesh_normal_policy": "flat", "import_scale": 2});
    assert!(chosen("Assets/a.obj", mesh, flat).is_ok());
    assert!(chosen("Assets/a.terrain", mesh, json!({"import_scale": 2})).is_err());
    let sound = Importer::Asset(AssetKind::Sound);
    let music = json!({"sound_load_type": "streaming", "sound_encoding": "flac_high", "sound_beat": {"tempo": 120}});
    let music = chosen("Assets/a.wav", sound, music).unwrap();
    assert_eq!(music.sound_load_type, Some(SoundLoadType::Streaming));
    let script = Importer::Asset(AssetKind::Script);
    assert!(chosen("Assets/a.lua", script, json!({"labels": ["ai"]})).is_ok());
}
