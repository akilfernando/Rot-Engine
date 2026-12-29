//! Material instances through the editor: reconcile, one Undo step for a
//! parent edit, the instance editor's overrides, and the MCP route.
use super::super::*;
use super::*;
use rot_scene::component_scene::ComponentSession;
use rot_scene::{MaterialDocument, MaterialSource};
use serde_json::{json, Value};
use std::path::Path;

struct Project {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    editor: ComponentWorkspace,
    metal: String,
    red: String,
    blue: String,
    renderers: Vec<(String, String)>,
    asset_revision: String,
}

fn parent_material(metallic: f32) -> OpaqueMaterial {
    OpaqueMaterial {
        name: Some("Painted Metal".into()),
        tint: [0.5, 0.5, 0.5],
        metallic,
        response: MaterialResponse::Dielectric { roughness: 0.4 },
        ..OpaqueMaterial::default()
    }
}

fn tinted(tint: [f32; 3]) -> MaterialOverrides {
    MaterialOverrides {
        tint: Some(tint),
        ..Default::default()
    }
}

fn write(root: &Path, source: &str, bytes: &[u8]) {
    std::fs::write(root.join(source), bytes).unwrap();
}

fn read_files(editor: &mut ComponentWorkspace) -> Vec<rot_assets::ProjectFileIssue> {
    let (mut files, mut issues) = editor.assets.as_ref().unwrap().read_project_materials();
    editor.adopt_material_files(&mut files, &mut issues);
    issues
}

/// A project with Painted Metal and its Red and Blue instances, assigned to
/// the demo scene's first two Mesh Renderers through MCP.
fn project() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("Assets/Materials")).unwrap();
    let parent = MaterialSource::new(parent_material(0.5))
        .unwrap()
        .write_json()
        .unwrap();
    write(&root, "Assets/Materials/Metal.material.json", &parent);
    let store = AssetStore::open(&root).unwrap();
    let (files, _) = store.read_project_materials();
    let metal = files[0].id.clone();
    for (source, name, tint) in [
        ("Assets/Materials/Red.material.json", "Red", [0.8, 0.1, 0.1]),
        (
            "Assets/Materials/Blue.material.json",
            "Blue",
            [0.1, 0.2, 0.9],
        ),
    ] {
        let bytes = MaterialInstance::new(Some(name.into()), &metal, tinted(tint))
            .unwrap()
            .write_json()
            .unwrap();
        write(&root, source, &bytes);
    }
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    scene.materials.clear();
    let renderers: Vec<(String, String)> = scene
        .objects
        .iter()
        .filter_map(|object| {
            object.components.iter().find_map(|component| {
                matches!(component.kind, Component::MeshRenderer { .. })
                    .then(|| (object.id.clone(), component.id.clone()))
            })
        })
        .take(2)
        .collect();
    assert_eq!(renderers.len(), 2);
    let mut editor = ComponentWorkspace::new(
        root.join("studio.scene.json"),
        ComponentSession::new(scene).unwrap(),
    );
    let asset_revision = store.revision().to_string();
    editor.assets = Some(store);
    let issues = read_files(&mut editor);
    assert!(issues.is_empty(), "{issues:?}");
    let id_of = |editor: &ComponentWorkspace, leaf: &str| {
        editor
            .material_files
            .values()
            .find(|file| file.source.ends_with(leaf))
            .unwrap()
            .id
            .clone()
    };
    let red = id_of(&editor, "Red.material.json");
    let blue = id_of(&editor, "Blue.material.json");
    for (index, material) in [&red, &blue].into_iter().enumerate() {
        let (object, component) = &renderers[index];
        let assigned = editor.ai_command(
            "scene",
            "scene_material_assign",
            &json!({
                "expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":asset_revision,
                "object_id":object,"component_id":component,"material_id":material,
            }),
        );
        assert_eq!(assigned["ok"], true, "{assigned}");
    }
    Project {
        _dir: dir,
        root,
        editor,
        metal,
        red,
        blue,
        renderers,
        asset_revision,
    }
}

#[test]
fn exact_material_read_keeps_catalog_metadata_and_uses_the_requested_kind() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        blue,
        ..
    } = project();
    write(
        &root,
        "Assets/Collision.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    );
    editor
        .assets
        .as_mut()
        .unwrap()
        .import(&red, "Assets/Collision.obj")
        .unwrap();
    let file = editor.material_files[&red].clone();
    let source = root.join(&file.source);
    let sidecar = root.join(format!("{}.rotmeta", file.source));
    let source_bytes = std::fs::read(&source).unwrap();
    let metadata = std::fs::read(&sidecar).unwrap();
    let scene = editor.session.scene().clone();
    let history = editor.session.history_position();
    let revision = editor.session.revision().to_string();
    let catalog_revision = editor.material_asset_revision().to_string();

    let page = editor.ai_command("scene", "asset_inspect", &json!({}));
    let mut expected = page["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == red)
        .unwrap()
        .clone();
    assert_eq!(expected["parent"], metal);
    assert_eq!(expected["hash"], editor.material_resolved[&red].hash);
    assert_ne!(expected["hash"], file.hash);
    expected["kind"] = json!("material");
    expected["source_hash"] = json!(file.hash);

    let typed = json!({"asset_id":red,"kind":"material"});
    let inspect = |editor: &mut ComponentWorkspace, args: &Value| {
        editor.ai_command("scene", "asset_entry_inspect", args)
    };
    let reply = inspect(&mut editor, &typed);
    assert_eq!(
        reply["result"],
        json!({"asset":expected,"asset_revision":catalog_revision,
            "session_token":"scene","revision":revision})
    );
    assert_eq!(
        inspect(&mut editor, &json!({"asset_id":red}))["result"]["asset"]["kind"],
        "mesh"
    );
    assert_eq!(
        inspect(&mut editor, &json!({"asset_id":blue}))["result"]["asset"]["kind"],
        "material"
    );
    assert_eq!(
        inspect(
            &mut editor,
            &json!({"asset_id":"missing","kind":"material"})
        )["error"]["code"],
        "asset_not_found"
    );

    let unaccepted = b"unaccepted test edit";
    std::fs::write(&source, unaccepted).unwrap();
    assert_eq!(inspect(&mut editor, &typed), reply);
    assert_eq!(std::fs::read(&source).unwrap(), unaccepted);
    assert_eq!(std::fs::read(&sidecar).unwrap(), metadata);
    assert_eq!(editor.session.scene(), &scene);
    assert_eq!(editor.session.history_position(), history);
    assert_eq!(
        editor.material_asset_revision().to_string(),
        catalog_revision
    );

    std::fs::write(&source, source_bytes).unwrap();
    let parent = editor.material_files[&metal].source.clone();
    write(&root, &parent, b"invalid parent");
    assert!(!read_files(&mut editor).is_empty());
    assert!(editor.broken_material_files.contains_key(&blue));
    assert_eq!(
        inspect(&mut editor, &json!({"asset_id":blue,"kind":"material"}))["error"]["code"],
        "asset_not_found"
    );
}

#[test]
fn a_parent_edit_refreshes_its_instances_in_one_undo_step_and_reconcile_follows_the_file() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        blue,
        ..
    } = project();
    let scene_copy =
        |editor: &ComponentWorkspace, id: &str| editor.session.scene().materials[id].clone();
    assert_eq!(scene_copy(&editor, &red).tint, [0.8, 0.1, 0.1]);
    assert_eq!(scene_copy(&editor, &red).metallic, 0.5);
    assert_eq!(scene_copy(&editor, &blue).tint, [0.1, 0.2, 0.9]);
    assert!(!editor.session.scene().materials.contains_key(&metal));
    let parent_path = root.join("Assets/Materials/Metal.material.json");
    let before = std::fs::read(&parent_path).unwrap();

    // Edit the parent in its material editor: one Undo step writes the
    // file and refreshes both instances, which keep their tints.
    editor.begin_material_asset(&metal);
    let mut draft = editor.material_draft.take().unwrap();
    assert!(draft.instance.is_none());
    let revision = editor.session.revision();
    draft.value.metallic = 0.9;
    editor.apply_material(&draft).unwrap();
    assert_eq!(editor.session.revision(), revision + 1);
    for (id, tint) in [(&red, [0.8, 0.1, 0.1]), (&blue, [0.1, 0.2, 0.9])] {
        assert_eq!(scene_copy(&editor, id).metallic, 0.9, "{id}");
        assert_eq!(scene_copy(&editor, id).tint, tint, "{id}");
        assert_eq!(
            editor.applied_material_hashes[id],
            editor.material_resolved[id].hash
        );
    }
    assert_ne!(std::fs::read(&parent_path).unwrap(), before);
    assert!(editor.history_step(revision + 1, true).is_ok());
    assert_eq!(std::fs::read(&parent_path).unwrap(), before);
    assert_eq!(scene_copy(&editor, &red).metallic, 0.5);
    assert_eq!(scene_copy(&editor, &blue).metallic, 0.5);
    // Undo restored the copies, so reconcile has nothing to do.
    editor.material_refresh_pending = true;
    let undone = editor.session.revision();
    editor.reconcile_materials();
    assert_eq!(editor.session.revision(), undone);
    assert!(editor.history_step(undone, false).is_ok());
    assert_eq!(scene_copy(&editor, &red).metallic, 0.9);

    // A parent edited on disk reaches the instances through reconcile.
    let external = MaterialSource::new(OpaqueMaterial {
        base_color_texture: None,
        ..parent_material(0.1)
    })
    .unwrap()
    .write_json()
    .unwrap();
    std::fs::write(&parent_path, &external).unwrap();
    assert!(read_files(&mut editor).is_empty());
    editor.reconcile_materials();
    assert_eq!(scene_copy(&editor, &red).metallic, 0.1);
    assert_eq!(scene_copy(&editor, &red).tint, [0.8, 0.1, 0.1]);
    assert_eq!(scene_copy(&editor, &blue).metallic, 0.1);

    // Without its parent an instance is an issue and keeps its last copy.
    std::fs::remove_file(&parent_path).unwrap();
    let issues = read_files(&mut editor);
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues
        .iter()
        .all(|issue| issue.message.contains("missing") && issue.message.contains(&metal)));
    assert!(!editor.material_files.contains_key(&red));
    assert!(editor.broken_material_files.contains_key(&red));
    editor.reconcile_materials();
    assert_eq!(scene_copy(&editor, &red).metallic, 0.1);
}

#[test]
fn an_instance_without_its_parent_stays_listed_broken_and_can_be_repaired() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        red,
        renderers,
        ..
    } = project();
    std::fs::remove_file(root.join("Assets/Materials/Metal.material.json")).unwrap();
    let (mut files, mut issues) = editor.assets.as_ref().unwrap().read_project_materials();
    editor.adopt_material_files(&mut files, &mut issues);
    let store = editor.assets.take().unwrap();
    editor
        .asset_browser
        .refresh(&store, Vec::new(), &issues, &[], &files);
    editor.assets = Some(store);

    // Listed under its own asset ID, marked broken with the reason.
    let (status, reason) = editor
        .asset_browser
        .material_row(&red)
        .expect("the Red instance is still a Material row");
    assert_eq!(status, rot_assets::AssetStatus::Invalid);
    assert!(reason.is_some_and(|reason| reason.contains("missing")));
    // The object that uses it keeps its reference and its last copy.
    let (object, _) = &renderers[0];
    let uses = |editor: &ComponentWorkspace| {
        editor.session.scene().objects.iter().any(|candidate| {
            &candidate.id == object
                && candidate.components.iter().any(|component| {
                    matches!(&component.kind, Component::MeshRenderer { material: Some(id), .. } if *id == red)
                })
        })
    };
    assert!(uses(&editor));
    assert_eq!(editor.session.scene().materials[&red].tint, [0.8, 0.1, 0.1]);

    // It opens in the material editor, which says why it is broken.
    editor.begin_material_asset(&red);
    let draft = editor.material_draft.take().expect("the editor opens");
    let instance = draft.instance.as_ref().unwrap();
    assert!(instance
        .broken
        .as_deref()
        .is_some_and(|why| why.contains("missing")));
    // Nothing resolves to choose from yet: Blue lost the same parent.
    assert!(instance.parent_choices.is_empty());
    // Applying without a parent is refused and writes nothing.
    let source = root.join("Assets/Materials/Red.material.json");
    let bytes = std::fs::read(&source).unwrap();
    assert!(editor.apply_material(&draft).is_err());
    assert_eq!(std::fs::read(&source).unwrap(), bytes);

    // Add a plain Steel material and choose it as Red's parent.
    let steel = MaterialSource::new(OpaqueMaterial {
        name: Some("Steel".into()),
        metallic: 0.9,
        ..parent_material(0.9)
    })
    .unwrap()
    .write_json()
    .unwrap();
    write(&root, "Assets/Materials/Steel.material.json", &steel);
    let issues = read_files(&mut editor);
    assert_eq!(issues.len(), 2, "Red and Blue are still broken: {issues:?}");
    let steel = editor
        .material_files
        .values()
        .find(|file| file.source.ends_with("Steel.material.json"))
        .unwrap()
        .id
        .clone();
    editor.begin_material_asset(&red);
    let mut draft = editor.material_draft.take().unwrap();
    let instance = draft.instance.as_ref().unwrap();
    assert_eq!(
        instance.parent_choices,
        [(steel.clone(), "Steel".to_owned())]
    );
    editor.choose_instance_parent(&mut draft, &steel);
    let revision = editor.session.revision();
    editor.apply_material(&draft).unwrap();
    assert_eq!(editor.session.revision(), revision + 1);
    let document = MaterialDocument::read_json(&std::fs::read(&source).unwrap()).unwrap();
    let saved = document.instance().unwrap();
    assert_eq!(saved.parent, steel);
    assert_eq!(
        saved.overrides,
        tinted([0.8, 0.1, 0.1]),
        "its overrides are kept"
    );
    assert!(editor.material_resolved.contains_key(&red));
    assert!(!editor.broken_material_files.contains_key(&red));
    let copy = &editor.session.scene().materials[&red];
    assert_eq!(copy.tint, [0.8, 0.1, 0.1]);
    assert_eq!(copy.metallic, 0.9);
    assert!(uses(&editor));
    // One Undo step puts the broken file back.
    assert!(editor.history_step(revision + 1, true).is_ok());
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    assert!(editor.broken_material_files.contains_key(&red));
}

#[test]
fn the_instance_editor_overrides_reverts_and_saves_only_overrides() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        ..
    } = project();
    editor.begin_material_asset(&red);
    let draft = editor.material_draft.as_ref().unwrap();
    let instance = draft.instance.as_ref().unwrap();
    assert_eq!(instance.parent, metal);
    assert_eq!(instance.parent_name, "Painted Metal");
    assert!(instance.overrides.is_set(OverrideField::Tint));
    assert!(!instance.overrides.is_set(OverrideField::Metallic));

    // One frame of the editor draws the instance rows.
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        editor.show_material_draft(ui.ctx())
    })
    .textures_delta
    .clear();
    assert!(editor.material_draft.is_some());

    // Override Metallic and edit it; revert Tint.
    let mut draft = editor.material_draft.take().unwrap();
    let instance = draft.instance.as_mut().unwrap();
    instance.overrides.clear(OverrideField::Tint);
    instance.overrides.metallic = Some(0.95);
    draft.value = instance.resolve(draft.value.name.clone());
    let revision = editor.session.revision();
    editor.apply_material(&draft).unwrap();
    assert_eq!(editor.session.revision(), revision + 1);
    let copy = &editor.session.scene().materials[&red];
    assert_eq!(copy.tint, [0.5, 0.5, 0.5], "the parent's tint");
    assert_eq!(copy.metallic, 0.95);
    let bytes = std::fs::read(root.join("Assets/Materials/Red.material.json")).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.contains("\"metallic\": 0.95") && !text.contains("tint"),
        "{text}"
    );
    let document = MaterialDocument::read_json(&bytes).unwrap();
    assert_eq!(document.instance().unwrap().overrides.keys(), ["metallic"]);
    // The plain path refuses to flatten an instance into a whole material.
    let flat = editor.commit_material(revision + 1, &red, copy.clone(), None, None);
    assert!(flat.unwrap_err().to_string().contains("instance"));
    assert!(editor.history_step(revision + 1, true).is_ok());
    assert_eq!(editor.session.scene().materials[&red].tint, [0.8, 0.1, 0.1]);
}

#[test]
fn mcp_creates_an_instance_sets_and_reverts_overrides_and_reports_them() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        renderers,
        asset_revision,
        ..
    } = project();
    let guard = |editor: &ComponentWorkspace| {
        json!({
            "expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":asset_revision,
        })
    };
    let mut create = guard(&editor);
    create["material_id"] = json!("material-worn");
    create["parent"] = json!(red);
    create["overrides"] = json!({"name":"Worn Red","metallic":0.1,"roughness":0.9});
    let created = editor.ai_command("scene", "scene_material_set", &create);
    assert_eq!(created["ok"], true, "{created}");
    assert_eq!(created["result"]["parent"], json!(red));
    assert_eq!(
        created["result"]["overridden"],
        json!(["metallic", "roughness"])
    );
    assert!(root
        .join("Assets/Materials/Worn Red.material.json")
        .is_file());
    let worn = &editor.material_resolved["material-worn"];
    assert_eq!(worn.material.tint, [0.8, 0.1, 0.1], "from Red");
    assert_eq!(worn.ancestors, [red.clone(), metal.clone()]);
    assert_eq!(
        editor.ai_command("scene", "scene_material_set", &create)["error"]["code"],
        "material_exists"
    );

    // Assign it, then set and revert overrides on the scene's copy.
    let (object, component) = &renderers[0];
    let mut assign = guard(&editor);
    assign["object_id"] = json!(object);
    assign["component_id"] = json!(component);
    assign["material_id"] = json!("material-worn");
    let assigned = editor.ai_command("scene", "scene_material_assign", &assign);
    assert_eq!(assigned["ok"], true, "{assigned}");
    let mut set = guard(&editor);
    set["material_id"] = json!("material-worn");
    set["overrides"] = json!({"metallic":null,"tint":[0.2,0.2,0.2]});
    let changed = editor.ai_command("scene", "scene_material_set", &set);
    assert_eq!(changed["ok"], true, "{changed}");
    assert_eq!(
        changed["result"]["overridden"],
        json!(["tint", "roughness"])
    );
    let copy = &editor.session.scene().materials["material-worn"];
    assert_eq!(copy.tint, [0.2, 0.2, 0.2]);
    assert_eq!(copy.metallic, 0.5, "reverted to Painted Metal's");
    let inspected = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspected["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "material-worn")
        .unwrap()
        .clone();
    assert_eq!(row["instance"]["parent"], json!(red));
    assert_eq!(row["instance"]["overridden"], json!(["tint", "roughness"]));
    let assets = editor.ai_command("session", "asset_inspect", &json!({}));
    let listed = assets["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(red))
        .unwrap()
        .clone();
    assert_eq!(listed["parent"], json!(metal));
    assert_eq!(listed["name"], "Red");
    assert_eq!(listed["hash"], json!(editor.material_resolved[&red].hash));

    // A whole material on an instance, a shader override, and a field an
    // instance cannot hold are refused.
    let mut whole = guard(&editor);
    whole["material_id"] = json!("material-worn");
    whole["material"] =
        json!({"tint":[1,1,1],"base_color_texture":null,"filter":"linear","address":"repeat"});
    assert_eq!(
        editor.ai_command("scene", "scene_material_set", &whole)["ok"],
        false
    );
    for overrides in [
        json!({"surface_shader":"fn"}),
        json!({"alpha_mode":"blend"}),
    ] {
        let mut refused = guard(&editor);
        refused["material_id"] = json!("material-worn");
        refused["overrides"] = overrides;
        assert_eq!(
            editor.ai_command("scene", "scene_material_set", &refused)["ok"],
            false
        );
    }
}

/// An instance sets a switch of its parent's shader, shows its own row for
/// it, and goes back to the parent's setting.
#[test]
fn an_instance_overrides_and_reverts_a_shader_switch() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        blue,
        asset_revision,
        ..
    } = project();
    let shader = "override moss: bool = true;\nfn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return select(base, base * 0.5, moss); }";
    editor.begin_material_asset(&metal);
    let mut draft = editor.material_draft.take().unwrap();
    draft.value.surface_shader = Some(shader.into());
    editor.apply_material(&draft).unwrap();
    let set = |editor: &mut ComponentWorkspace, on: Value| {
        let reply = editor.ai_command(
            "scene",
            "scene_material_set",
            &json!({
                "expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":asset_revision,
                "material_id":red,
                "overrides":{"shader_switches":{"moss":on}},
            }),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"]["overridden"].clone()
    };
    assert_eq!(
        set(&mut editor, json!(false)),
        json!(["tint", "shader_switches.moss"])
    );
    let compiled = |editor: &ComponentWorkspace, id: &str| {
        let material = &editor.session.scene().materials[id];
        rot_render::resolve_material_shader(material, None).unwrap()
    };
    assert_ne!(compiled(&editor, &red), compiled(&editor, &blue));
    let text = std::fs::read_to_string(root.join("Assets/Materials/Red.material.json")).unwrap();
    assert!(text.contains("\"moss\": false"), "{text}");

    // The instance editor has the parent's switch, and drawing it changes
    // nothing.
    editor.begin_material_asset(&red);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_material_draft(ui.ctx())
        })
        .textures_delta
        .clear();
    }
    let instance = editor.material_draft.take().unwrap().instance.unwrap();
    assert_eq!(instance.switches.len(), 1);
    assert_eq!(instance.overrides.keys(), ["tint", "shader_switches.moss"]);

    assert_eq!(set(&mut editor, Value::Null), json!(["tint"]));
    assert_eq!(compiled(&editor, &red), compiled(&editor, &blue));
}

#[test]
fn the_material_instances_sample_shader_compiles_and_declares_wear() {
    let bytes = include_bytes!(
        "../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json"
    );
    let parent = MaterialSource::read_json(bytes).unwrap();
    let source = parent.material().surface_shader.as_deref().unwrap();
    rot_render::validate_surface_shader(source).unwrap();
    let declared = rot_render::surface_shader_parameters(source).unwrap();
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].name, "wear");
}

#[test]
fn drawing_the_instance_editor_leaves_inherited_colours_inherited() {
    let Project {
        _dir: _keep,
        mut editor,
        red,
        ..
    } = project();
    editor.begin_material_asset(&red);
    // An inherited, non-grey tint and emission colour, as in Worn Red.
    let mut draft = editor.material_draft.take().unwrap();
    let instance = draft.instance.as_mut().unwrap();
    instance.overrides.clear(OverrideField::Tint);
    instance.parent_value.tint = [0.8, 0.1, 0.1];
    instance.parent_value.emission_color = [0.3, 0.6, 0.15];
    draft.value = instance.resolve(draft.value.name.clone());
    editor.material_draft = Some(draft);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_material_draft(ui.ctx())
        })
        .textures_delta
        .clear();
    }
    let draft = editor.material_draft.as_ref().unwrap();
    let overrides = &draft.instance.as_ref().unwrap().overrides;
    assert!(overrides.keys().is_empty(), "{:?}", overrides.keys());
    assert_eq!(draft.value.tint, [0.8, 0.1, 0.1]);
}

#[test]
fn drawing_the_plain_material_editor_leaves_its_colours_bit_identical() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        ..
    } = project();
    editor.begin_material_asset(&metal);
    // Non-grey colours, which egui's colour button cannot round-trip exactly.
    let mut draft = editor.material_draft.take().unwrap();
    assert!(
        draft.instance.is_none(),
        "Painted Metal is a plain material"
    );
    draft.value.tint = [0.8, 0.1, 0.1];
    draft.value.emission_color = [0.3, 0.6, 0.15];
    let stored = draft.value.clone();
    editor.material_draft = Some(draft);
    let path = root.join("Assets/Materials/Metal.material.json");
    let bytes = std::fs::read(&path).unwrap();
    let revision = editor.session.revision();
    let ctx = egui::Context::default();
    for _ in 0..3 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_material_draft(ui.ctx())
        })
        .textures_delta
        .clear();
    }
    let value = &editor.material_draft.as_ref().unwrap().value;
    let bits = |rgb: [f32; 3]| rgb.map(f32::to_bits);
    assert_eq!(bits(value.tint), bits(stored.tint));
    assert_eq!(bits(value.emission_color), bits(stored.emission_color));
    assert!(*value == stored, "the draft changed");
    assert_eq!(editor.session.revision(), revision, "a preview edit ran");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

/// P5B-129: a material file edited while one scene is open reaches a scene
/// opened later in the same session, as a prefab does (P5B-118). The
/// opened scene stays clean, gains no Undo step and its file is untouched.
#[test]
fn a_material_edited_while_one_scene_is_open_reaches_a_scene_opened_later() {
    let Project {
        _dir: _keep,
        root,
        mut editor,
        metal,
        red,
        ..
    } = project();
    let other = root.join("other.scene.json");
    let mut copy = editor.session.scene().clone();
    copy.id = "other".into();
    copy.save_new(&other).unwrap();
    let saved = std::fs::read(&other).unwrap();
    assert_eq!(copy.materials[&red].tint, [0.8, 0.1, 0.1]);

    // Red is edited on disk while the studio is open; the watcher reports it
    // and the studio's next frame refreshes its own copy.
    let green = [0.2, 0.7, 0.3];
    let bytes = MaterialInstance::new(Some("Red".into()), &metal, tinted(green))
        .unwrap()
        .write_json()
        .unwrap();
    write(&root, "Assets/Materials/Red.material.json", &bytes);
    let issues = read_files(&mut editor);
    assert!(issues.is_empty(), "{issues:?}");
    editor.reconcile_materials();
    assert_eq!(editor.session.scene().materials[&red].tint, green);

    let session = ComponentSession::open(&other).unwrap();
    let opened = ComponentWorkspace::open_in_project(other.clone(), session, Some(&mut editor));
    assert_eq!(
        opened.session.scene().materials[&red].tint,
        green,
        "the opened scene shows the edited file"
    );
    assert!(
        !opened.session.is_dirty(),
        "opening does not modify the scene"
    );
    assert_eq!(opened.session.history_position(), (0, 0), "no Undo step");
    assert_eq!(
        std::fs::read(&other).unwrap(),
        saved,
        "the file is untouched"
    );
}
