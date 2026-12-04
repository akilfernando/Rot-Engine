use super::*;
use crate::{MaterialGraph, MaterialResponse, MaterialSource, OpaqueMaterial};
use serde_json::json;

fn painted_metal(tint: [f32; 3]) -> OpaqueMaterial {
    OpaqueMaterial {
        name: Some("Painted Metal".into()),
        tint,
        metallic: 0.6,
        response: MaterialResponse::Dielectric { roughness: 0.4 },
        base_color_texture: Some("paint-albedo".into()),
        surface_shader: Some(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, wear: f32) -> vec3<f32> { return base * (1.0 - wear); }"
                .into(),
        ),
        shader_parameters: BTreeMap::from([("wear".into(), [0.1, 0.0, 0.0, 0.0])]),
        ..Default::default()
    }
}

fn plain(material: OpaqueMaterial) -> Vec<u8> {
    MaterialSource::new(material).unwrap().write_json().unwrap()
}

fn instance(name: &str, parent: &str, overrides: MaterialOverrides) -> Vec<u8> {
    MaterialInstance::new(Some(name.into()), parent, overrides)
        .unwrap()
        .write_json()
        .unwrap()
}

fn library(files: &[(&str, &[u8])]) -> MaterialLibrary {
    let mut library = MaterialLibrary::default();
    for (id, bytes) in files {
        library.insert(id, id, bytes, None);
    }
    library
}

fn tinted(tint: [f32; 3]) -> MaterialOverrides {
    MaterialOverrides {
        tint: Some(tint),
        ..Default::default()
    }
}

#[test]
fn red_and_blue_instances_take_the_parent_and_change_only_their_tint() {
    let parent = plain(painted_metal([0.5; 3]));
    let red = instance("Red", "metal", tinted([0.8, 0.1, 0.1]));
    let blue = instance("Blue", "metal", tinted([0.1, 0.2, 0.9]));
    let files = library(&[("metal", &parent), ("red", &red), ("blue", &blue)]);
    let resolved = files.resolve_all();
    let metal = resolved["metal"].as_ref().unwrap();
    assert!(metal.instance.is_none() && metal.ancestors.is_empty());
    assert_eq!(metal.hash, format!("{:x}", Sha256::digest(&parent)));
    for (id, tint) in [("red", [0.8, 0.1, 0.1]), ("blue", [0.1, 0.2, 0.9])] {
        let material = resolved[id].as_ref().unwrap();
        let expected = OpaqueMaterial {
            name: Some(if id == "red" { "Red" } else { "Blue" }.into()),
            tint,
            ..painted_metal([0.5; 3])
        };
        assert_eq!(material.material, expected, "{id}");
        assert_eq!(material.ancestors, ["metal"]);
        assert_ne!(material.hash, metal.hash);
        let origin = material.instance.as_ref().unwrap();
        assert_eq!(origin.parent, "metal");
        assert_eq!(origin.parent_material, metal.material);
        assert_eq!(origin.overrides.keys(), ["tint"]);
    }
    assert_ne!(
        resolved["red"].as_ref().unwrap().hash,
        resolved["blue"].as_ref().unwrap().hash
    );
    assert_eq!(
        material_dependents(
            resolved
                .iter()
                .filter_map(|(id, result)| Some((id, result.as_ref().ok()?))),
            "metal"
        ),
        BTreeSet::from(["blue".to_owned(), "red".to_owned()])
    );
}

#[test]
fn a_parent_change_reaches_every_instance_and_keeps_their_overrides() {
    let red = instance(
        "Red",
        "metal",
        MaterialOverrides {
            tint: Some([0.8, 0.1, 0.1]),
            roughness: Some(0.9),
            ..Default::default()
        },
    );
    let blue = instance("Blue", "metal", tinted([0.1, 0.2, 0.9]));
    let before = library(&[
        ("metal", &plain(painted_metal([0.5; 3]))),
        ("red", &red),
        ("blue", &blue),
    ]);
    let mut changed_parent = painted_metal([0.3; 3]);
    changed_parent.metallic = 0.95;
    changed_parent.base_color_texture = Some("chipped-albedo".into());
    changed_parent.response = MaterialResponse::Dielectric { roughness: 0.2 };
    let after = library(&[
        ("metal", &plain(changed_parent)),
        ("red", &red),
        ("blue", &blue),
    ]);
    for id in ["red", "blue"] {
        let old = before.resolve(id).unwrap();
        let new = after.resolve(id).unwrap();
        assert_ne!(old.hash, new.hash, "{id}: a parent edit changes the hash");
        assert_eq!(new.material.metallic, 0.95);
        assert_eq!(
            new.material.base_color_texture.as_deref(),
            Some("chipped-albedo")
        );
        assert_eq!(new.material.tint, old.material.tint, "{id} keeps its tint");
    }
    // Red overrides roughness; Blue follows the parent.
    assert_eq!(
        after.resolve("red").unwrap().material.response,
        MaterialResponse::Dielectric { roughness: 0.9 }
    );
    assert_eq!(
        after.resolve("blue").unwrap().material.response,
        MaterialResponse::Dielectric { roughness: 0.2 }
    );
}

#[test]
fn a_chain_of_three_resolves_nearest_override_first() {
    let base = plain(painted_metal([0.5; 3]));
    let red = instance("Red", "metal", tinted([0.8, 0.1, 0.1]));
    let worn = instance(
        "Worn Red",
        "red",
        MaterialOverrides {
            metallic: Some(0.2),
            shader_parameters: BTreeMap::from([("wear".into(), [0.7, 0.0, 0.0, 0.0])]),
            ..Default::default()
        },
    );
    let files = library(&[("metal", &base), ("red", &red), ("worn", &worn)]);
    let resolved = files.resolve("worn").unwrap();
    assert_eq!(resolved.ancestors, ["red", "metal"]);
    assert_eq!(resolved.material.tint, [0.8, 0.1, 0.1], "from Red");
    assert_eq!(resolved.material.metallic, 0.2, "its own");
    assert_eq!(resolved.material.shader_parameters["wear"][0], 0.7);
    assert_eq!(
        resolved.material.base_color_texture.as_deref(),
        Some("paint-albedo"),
        "from the root"
    );
    assert_eq!(
        resolved.instance.as_ref().unwrap().parent_material,
        files.resolve("red").unwrap().material
    );
    // Four parents resolve; a fifth is refused by naming the chain.
    let mut chain: Vec<(String, Vec<u8>)> = vec![("m0".into(), base.clone())];
    for depth in 1..=5 {
        chain.push((
            format!("m{depth}"),
            instance(
                &format!("M{depth}"),
                &format!("m{}", depth - 1),
                tinted([0.5; 3]),
            ),
        ));
    }
    let deep = library(
        &chain
            .iter()
            .map(|(id, bytes)| (id.as_str(), bytes.as_slice()))
            .collect::<Vec<_>>(),
    );
    assert_eq!(deep.resolve("m4").unwrap().ancestors.len(), 4);
    let error = deep.resolve("m5").unwrap_err().to_string();
    assert!(
        error.contains("at most 4") && error.contains("m5 → m4"),
        "{error}"
    );
    let all = deep.resolve_all();
    assert!(all["m4"].is_ok() && all["m5"].is_err());
}

#[test]
fn a_cycle_and_a_missing_parent_are_refused_by_name() {
    let a = instance("A", "b", tinted([0.1; 3]));
    let b = instance("B", "c", tinted([0.2; 3]));
    let c = instance("C", "a", tinted([0.3; 3]));
    let files = library(&[("a", &a), ("b", &b), ("c", &c)]);
    let error = files.resolve("a").unwrap_err().to_string();
    assert!(error.contains("a → b → c → a"), "{error}");
    let own = library(&[("self", &instance("Self", "self", tinted([0.1; 3])))]);
    assert!(own
        .resolve("self")
        .unwrap_err()
        .to_string()
        .contains("self → self"));

    let orphan = library(&[("red", &instance("Red", "gone", tinted([0.8, 0.1, 0.1])))]);
    let error = orphan.resolve("red").unwrap_err().to_string();
    assert!(
        error.contains("red") && error.contains("gone") && error.contains("missing"),
        "{error}"
    );
    // A value the parent makes invalid names the instance.
    let unlit = plain(OpaqueMaterial {
        response: MaterialResponse::Unlit,
        ..Default::default()
    });
    let ignored = library(&[
        ("flat", &unlit),
        (
            "rough",
            &instance(
                "Rough",
                "flat",
                MaterialOverrides {
                    roughness: Some(0.6),
                    ..Default::default()
                },
            ),
        ),
    ]);
    assert_eq!(
        ignored.resolve("rough").unwrap().material.response,
        MaterialResponse::Unlit,
        "roughness applies to a Nonmetallic parent only"
    );
}

#[test]
fn a_graph_parent_instance_overrides_one_exposed_parameter() {
    let graph: MaterialGraph = serde_json::from_value(json!({"nodes": [
        {"id":"speed","position":[0,0],"kind":{"type":"float","value":1.25,"parameter":"speed"}},
        {"id":"fade","position":[0,80],"kind":{"type":"float","value":0.5,"parameter":"fade"}},
        {"id":"base","position":[0,160],"kind":{"type":"base_color"}},
        {"id":"scaled","position":[180,0],"kind":{"type":"multiply","a":"speed","b":"fade"}},
        {"id":"out","position":[360,0],"kind":{"type":"output","color":"base","roughness":"scaled"}}
    ]}))
    .unwrap();
    let mut parent = OpaqueMaterial {
        name: Some("Flow".into()),
        response: MaterialResponse::dielectric(),
        ..Default::default()
    };
    parent.set_material_graph(graph).unwrap();
    assert_eq!(parent.shader_parameters.len(), 2);
    let fast = instance(
        "Fast",
        "flow",
        MaterialOverrides {
            shader_parameters: BTreeMap::from([("speed".into(), [4.0, 0.0, 0.0, 0.0])]),
            ..Default::default()
        },
    );
    let files = library(&[("flow", &plain(parent.clone())), ("fast", &fast)]);
    let resolved = files.resolve("fast").unwrap();
    resolved.material.validate().unwrap();
    assert_eq!(resolved.material.shader_parameters["speed"][0], 4.0);
    assert_eq!(resolved.material.shader_parameters["fade"][0], 0.5);
    assert_eq!(resolved.material.surface_shader, parent.surface_shader);
    assert_eq!(resolved.material.material_graph, parent.material_graph);
    assert_eq!(
        resolved.instance.unwrap().overrides.keys(),
        ["shader_parameters.speed"]
    );
}

#[test]
fn files_round_trip_and_a_plain_file_resaves_unchanged() {
    // A plain file written before instances existed.
    let old = r#"{
  "format": "rot-material",
  "format_version": 1,
  "material": {
    "name": "Steel",
    "tint": [
      0.6,
      0.65,
      0.7
    ],
    "filter": "linear",
    "address": "repeat"
  }
}
"#;
    let document = MaterialDocument::read_json(old.as_bytes()).unwrap();
    assert!(document.instance().is_none());
    assert_eq!(document.name(), Some("Steel"));
    assert_eq!(
        String::from_utf8(document.write_json().unwrap()).unwrap(),
        old
    );

    let overrides = MaterialOverrides {
        tint: Some([0.8, 0.1, 0.1]),
        normal_texture: Some(None),
        emissive_texture: Some(Some("glow".into())),
        shader_parameters: BTreeMap::from([("wear".into(), [0.5, 0.0, 0.0, 0.0])]),
        ..Default::default()
    };
    let bytes = instance("Red Steel", "material-steel", overrides.clone());
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("\"parent\": \"material-steel\""), "{text}");
    assert!(text.contains("\"normal_texture\": null"), "{text}");
    assert!(
        !text.contains("metallic"),
        "only overrides are written: {text}"
    );
    let read = MaterialDocument::read_json(&bytes).unwrap();
    assert_eq!(read.name(), Some("Red Steel"));
    let read = read.instance().unwrap();
    assert_eq!(read.overrides, overrides);
    assert_eq!(
        MaterialDocument::Instance(read.clone())
            .write_json()
            .unwrap(),
        bytes
    );
    // The plain reader names the parent instead of misreading an instance.
    let error = MaterialSource::read_json(&bytes).unwrap_err().to_string();
    assert!(error.contains("material-steel"), "{error}");

    // An instance never holds a shader, graph, alpha mode or plain fields,
    // and its values are checked on their own.
    let raw = |material: &str| {
        format!(r#"{{"format":"rot-material","format_version":1,"material":{material}}}"#)
    };
    for refused in [
        r#"{"parent":"m","overrides":{"surface_shader":"fn"}}"#,
        r#"{"parent":"m","overrides":{"alpha_mode":"blend"}}"#,
        r#"{"parent":"m","overrides":{"shader_textures":[]}}"#,
        r#"{"parent":"m","overrides":{"terrain_layers":["a"]}}"#,
        r#"{"parent":"m","tint":[1,1,1]}"#,
        r#"{"parent":"bad/id"}"#,
        r#"{"parent":"m","overrides":{"tint":[2,0,0]}}"#,
        r#"{"parent":"m","overrides":{"roughness":0.01}}"#,
        r#"{"parent":"m","overrides":{"shader_parameters":{"2x":[0,0,0,0]}}}"#,
        r#"{"parent":null}"#,
    ] {
        assert!(
            MaterialDocument::read_json(raw(refused).as_bytes()).is_err(),
            "{refused}"
        );
    }
    let empty = MaterialDocument::read_json(raw(r#"{"parent":"m"}"#).as_bytes()).unwrap();
    assert!(empty.instance().unwrap().overrides.is_empty());
}

#[test]
fn capture_and_clear_drive_override_and_revert() {
    let parent = painted_metal([0.5; 3]);
    let mut overrides = MaterialOverrides::default();
    let mut edited = parent.clone();
    edited.tint = [0.9, 0.0, 0.0];
    edited.response = MaterialResponse::Dielectric { roughness: 0.7 };
    edited
        .shader_parameters
        .insert("wear".into(), [0.3, 0.0, 0.0, 0.0]);
    overrides.capture_changes(&parent, &edited);
    assert_eq!(
        overrides.keys(),
        ["tint", "roughness", "shader_parameters.wear"]
    );
    // Override keeps the inherited value until it is edited.
    overrides.capture(OverrideField::Metallic, &parent);
    assert!(overrides.is_set(OverrideField::Metallic));
    let mut resolved = parent.clone();
    overrides.apply(&mut resolved);
    assert_eq!(resolved, edited);
    overrides.clear(OverrideField::Tint);
    assert!(!overrides.is_set(OverrideField::Tint));
    for field in OverrideField::ALL {
        assert_eq!(OverrideField::from_key(field.key()), Some(field));
    }
}
