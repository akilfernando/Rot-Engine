use super::*;
use serde_json::{json, Value};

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

fn project(names: &[&str]) -> (tempfile::TempDir, AssetStore, Vec<String>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("Assets")).unwrap();
    for name in names {
        let path = root.path().join("Assets").join(name);
        if name.ends_with(".png") {
            let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[10, 20, 30, 255]).unwrap();
        } else {
            fs::write(path, "return {}").unwrap();
        }
    }
    let mut store = AssetStore::open(root.path()).unwrap();
    let issues = store.reconcile_project_files(&BTreeSet::new(), || true);
    assert!(issues.is_empty(), "{issues:?}");
    let ids = store.infos().map(|info| info.id.clone()).collect();
    (root, store, ids)
}

fn publish(store: &AssetStore, plan: &PlannedImports) {
    store.publish_import_edits(&plan.edits, &|| true).unwrap();
}

#[test]
fn a_refused_asset_is_left_and_the_others_are_planned() {
    let (_root, store, ids) = project(&["a.png", "bad.png", "c.png", "script.lua"]);
    let rules = Rules(|path: &str| match path {
        "Assets/bad.png" => Err(ImportRefusal::Refused("no".into())),
        "Assets/c.png" => Ok(json!({"sound_encoding": "x"})),
        _ => Ok(json!({"texture_filter": "pixel", "labels": ["ruled"]})),
    });
    let plan = store.plan_import_rules(&ids, &rules, |_| true).unwrap();
    // A script is no texture or sound, so the rules are not asked about it.
    assert_eq!(plan.asked, 3);
    assert_eq!(plan.refused[0], ("Assets/bad.png".into(), "no".into()));
    assert!(plan.refused[1].1.starts_with("Editor/rules.lua: a texture"));
    let sources: Vec<_> = plan.edits.iter().map(|edit| &*edit.source).collect();
    assert_eq!(sources, ["Assets/a.png", "Assets/a.png"]);
    publish(&store, &plan);
    // Asked again, there is nothing left to change.
    let again = store.plan_import_rules(&ids, &rules, |_| true).unwrap();
    assert!(again.edits.is_empty(), "{:?}", again.edits);
}

#[test]
fn settings_the_rules_leave_out_and_the_role_stay() {
    let (_root, store, ids) = project(&["a.png"]);
    let first = Rules(|_: &str| Ok(json!({"texture_max_size": 512, "labels": ["mine"]})));
    publish(
        &store,
        &store.plan_import_rules(&ids, &first, |_| true).unwrap(),
    );
    let second =
        Rules(|_: &str| Ok(json!({"texture_role": "normal_linear", "texture_edges": "clamp"})));
    let plan = store.plan_import_rules(&ids, &second, |_| true).unwrap();
    assert_eq!(plan.kept_roles, 1);
    publish(&store, &plan);
    let [entry] = &store.sidecar_entries("Assets/a.png")[..] else {
        panic!("one entry");
    };
    assert_ne!(entry.texture_role, Some(TextureRole::Normal));
    assert_eq!(entry.texture_max_size, Some(512));
    assert_eq!(entry.texture_edges, TextureEdgeMode::Clamp);
    assert_eq!(entry.labels, ["mine"]);
}

#[test]
fn an_address_goes_to_one_asset_and_one_given_up_is_free() {
    let (_root, store, ids) = project(&["a.png", "b.png"]);
    let same = Rules(|_: &str| Ok(json!({"address": "wall"})));
    let plan = store.plan_import_rules(&ids, &same, |_| true).unwrap();
    assert_eq!(plan.edits.len(), 1);
    assert_eq!(plan.refused[0].0, "Assets/b.png");
    assert!(plan.refused[0].1.contains("Assets/a.png has"), "{plan:?}");
    publish(&store, &plan);
    let moved = Rules(|path: &str| {
        let address = if path == "Assets/a.png" {
            "old"
        } else {
            "wall"
        };
        Ok(json!({"address": address}))
    });
    let plan = store.plan_import_rules(&ids, &moved, |_| true).unwrap();
    assert!(plan.refused.is_empty(), "{plan:?}");
    publish(&store, &plan);
}

#[test]
fn a_stop_plans_nothing() {
    let (_root, store, ids) = project(&["a.png", "b.png"]);
    let rules = Rules(|_: &str| Ok(json!({"texture_filter": "pixel"})));
    let stopped = store.plan_import_rules(&ids, &rules, |done| done < 1);
    assert_eq!(stopped.unwrap_err().to_string(), "Cancelled.");
    let rules = Rules(|_: &str| Err(ImportRefusal::Stopped));
    assert!(store.plan_import_rules(&ids, &rules, |_| true).is_err());
}
