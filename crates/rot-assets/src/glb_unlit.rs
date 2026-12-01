//! `KHR_materials_unlit` import checks against the shipped mixed sample.
use super::*;
use serde_json::{json, Value};

const SAMPLE: &[u8] = include_bytes!("../../../examples/vertex-colors/UnlitPaint.gltf");
const SUMMARY: &str = "Ignored optional glTF extension(s): KHR_materials_unlit.";

fn sample() -> Value {
    serde_json::from_slice(SAMPLE).unwrap()
}

fn pack(doc: &Value) -> Vec<u8> {
    pack_gltf(
        &serde_json::to_vec(doc).unwrap(),
        |_| unreachable!(),
        |_| unreachable!(),
    )
    .unwrap()
}

fn import(doc: &Value) -> Result<DecodedModel, String> {
    decode("sign", "sign.gltf", &pack(doc)).map_err(|failure| failure.to_string())
}

fn rotated(index: usize) -> Value {
    json!({"index": index, "extensions": {"KHR_texture_transform": {"rotation": 0.5}}})
}

#[test]
fn optional_and_required_markers_import_unlit_beside_a_lit_neighbor() {
    let mut required = sample();
    required["extensionsRequired"] = json!(["KHR_materials_unlit"]);
    let mut extra = sample();
    extra["materials"][0]["extensions"]["KHR_materials_unlit"] =
        json!({"extras": {"note": 1}, "future": [1, 2]});
    for doc in [sample(), required, extra] {
        let model = import(&doc).unwrap();
        assert_eq!(model.info.warnings, Vec::<String>::new());
        let painted = &model.info.materials["Painted Sign"];
        assert!(painted.unlit);
        assert_eq!(painted.base_color_factor, [1.0, 0.8, 0.6]);
        assert_eq!(painted.opacity, 0.75);
        assert_eq!(painted.alpha_mode, ModelAlphaMode::Blend);
        assert!(painted.double_sided);
        assert!(painted.linear && !painted.repeat);
        // The lit fallback stays in the catalog for copies placed earlier.
        assert_eq!(painted.roughness, 0.9);
        let texture = painted.base_color_texture.as_ref().unwrap();
        assert!(matches!(
            model.resources[texture].payload,
            Payload::Texture(_)
        ));
        let plaster = &model.info.materials["Plaster"];
        assert!(!plaster.unlit && !plaster.double_sided);
        assert_eq!(plaster.alpha_mode, ModelAlphaMode::Opaque);
        let mesh_id = model.info.nodes["Painted"].mesh_id.as_ref().unwrap();
        let Payload::Mesh(mesh) = &model.resources[mesh_id].payload else {
            panic!("expected mesh")
        };
        let colors = mesh.colors.as_ref().unwrap();
        assert_eq!(colors.len(), 4);
        assert!(colors.contains(&[255 * 257, 64 * 257, 32 * 257, 65535]));
        assert!(colors.contains(&[65535, 65535, 65535, 128 * 257]));
        let json = serde_json::to_value(&model.info).unwrap();
        assert_eq!(json["materials"]["Painted Sign"]["unlit"], json!(true));
        assert!(json["materials"]["Plaster"].get("unlit").is_none());
    }
}

#[test]
fn only_a_declared_object_marker_marks_a_material() {
    let mut declaration_only = sample();
    declaration_only["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("extensions");
    let model = import(&declaration_only).unwrap();
    assert!(model
        .info
        .materials
        .values()
        .all(|material| !material.unlit));
    assert_eq!(model.info.warnings, Vec::<String>::new());

    for marker in [json!({}), json!(null), json!(7)] {
        let mut undeclared = sample();
        undeclared.as_object_mut().unwrap().remove("extensionsUsed");
        undeclared["materials"][0]["extensions"]["KHR_materials_unlit"] = marker;
        let model = import(&undeclared).unwrap();
        assert!(!model.info.materials["Painted Sign"].unlit);
        assert_eq!(model.info.warnings, Vec::<String>::new());
    }

    for marker in [
        json!(null),
        json!(true),
        json!(1),
        json!("yes"),
        json!([{}]),
    ] {
        let mut invalid = sample();
        invalid["materials"][0]["extensions"]["KHR_materials_unlit"] = marker;
        assert_eq!(
            import(&invalid).unwrap_err(),
            "GLB material \"Painted Sign\" KHR_materials_unlit marker must be an object"
        );
    }

    let mut mixed = sample();
    mixed["extensionsUsed"] = json!(["VENDOR_zeta", "KHR_materials_unlit", "KHR_materials_ior"]);
    mixed["materials"][0]["extensions"]["KHR_materials_ior"] = json!({"ior": 1.4});
    let model = import(&mixed).unwrap();
    assert!(model.info.materials["Painted Sign"].unlit);
    assert_eq!(
        model.info.warnings,
        ["Ignored optional glTF extension(s): KHR_materials_ior, VENDOR_zeta."]
    );
}

#[test]
fn invalid_required_declarations_still_fail_admission() {
    let mut undeclared = sample();
    undeclared.as_object_mut().unwrap().remove("extensionsUsed");
    undeclared["extensionsRequired"] = json!(["KHR_materials_unlit"]);
    assert_eq!(
        import(&undeclared).unwrap_err(),
        "required GLB extension \"KHR_materials_unlit\" is undeclared"
    );

    let mut duplicate = sample();
    duplicate["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_materials_unlit"]);
    assert_eq!(
        import(&duplicate).unwrap_err(),
        "GLB extension declarations contain duplicates"
    );

    let mut other = sample();
    other["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_materials_clearcoat"]);
    other["extensionsRequired"] = json!(["KHR_materials_unlit", "KHR_materials_clearcoat"]);
    assert_eq!(
        import(&other).unwrap_err(),
        "unsupported required GLB extension \"KHR_materials_clearcoat\""
    );
}

#[test]
fn required_transforms_only_relax_for_unlit_fallback_maps() {
    let declare = |doc: &mut Value, required: bool| {
        doc["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_texture_transform"]);
        if required {
            doc["extensionsRequired"] = json!(["KHR_texture_transform"]);
        }
    };
    let mut fallback = sample();
    declare(&mut fallback, true);
    fallback["materials"][0]["emissiveTexture"] = rotated(0);
    let model = import(&fallback).unwrap();
    let painted = &model.info.materials["Painted Sign"];
    assert!(painted.unlit && painted.base_color_texture.is_some());
    assert_eq!(painted.emissive_texture, None);
    assert_eq!(
        model.info.warnings,
        ["Painted Sign: emissive map omitted because UV rotation is unsupported"]
    );

    let mut lit = sample();
    declare(&mut lit, true);
    lit["materials"][1]["emissiveTexture"] = rotated(0);
    assert_eq!(
        import(&lit).unwrap_err(),
        "required KHR_texture_transform cannot be honored: emissive map omitted because UV rotation is unsupported"
    );

    for required in [true, false] {
        let mut base = sample();
        declare(&mut base, required);
        base["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = rotated(0);
        let result = import(&base);
        if required {
            assert_eq!(
                result.unwrap_err(),
                "required KHR_texture_transform cannot be honored: Base Color UV transform omitted because rotation is unsupported"
            );
        } else {
            let model = result.unwrap();
            assert!(model.info.materials["Painted Sign"]
                .base_color_texture
                .is_some());
            assert_eq!(
                model.info.warnings,
                ["Painted Sign: Base Color UV transform omitted because rotation is unsupported"]
            );
        }
    }

    let mut second_set = sample();
    declare(&mut second_set, false);
    second_set["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] =
        json!({"index": 0, "texCoord": 1});
    let model = import(&second_set).unwrap();
    let painted = &model.info.materials["Painted Sign"];
    assert!(painted.unlit && painted.base_color_texture.is_none());
    assert_eq!(
        model.info.warnings,
        ["Painted Sign: Base Color map omitted because it requires TEXCOORD_0"]
    );
}

#[test]
fn generations_accepted_before_unlit_import_replay_lit() {
    let legacy = |vertex_colors| ImportFeatures {
        unlit_materials: false,
        vertex_colors,
        ..ImportFeatures::CURRENT
    };
    let mut malformed = sample();
    malformed["materials"][0]["extensions"]["KHR_materials_unlit"] = json!(1e300);
    let mut unpainted = sample();
    unpainted["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_materials_ior"]);
    for (doc, vertex_colors) in [(sample(), true), (malformed, true), (unpainted, false)] {
        let bytes = pack(&doc);
        let old = decode_accepted("sign", "sign.gltf", &bytes, legacy(vertex_colors)).unwrap();
        assert!(old.info.ignored_unlit_materials());
        assert!(old.info.materials.values().all(|material| !material.unlit));
        assert_eq!(old.info.omitted_vertex_colors(), !vertex_colors);
        assert!(old.info.warnings[0].starts_with("Ignored optional glTF extension(s): "));
        let replayed = crate::glb_catalog::decode_generation(&old.info, &bytes).unwrap();
        assert_eq!(replayed.info, old.info);
    }
    let bytes = pack(&sample());
    let old = decode_accepted("sign", "sign.gltf", &bytes, legacy(true)).unwrap();
    assert_eq!(old.info.warnings, [SUMMARY]);
    let current = decode("sign", "sign.gltf", &bytes).unwrap();
    assert!(!current.info.ignored_unlit_materials());
    let replayed = crate::glb_catalog::decode_generation(&current.info, &bytes).unwrap();
    assert_eq!(replayed.info, current.info);
    // Only the response flag and the summary differ between the two readings.
    let mut upgraded = old.info.clone();
    upgraded.warnings.clear();
    upgraded.materials.get_mut("Painted Sign").unwrap().unlit = true;
    assert_eq!(upgraded, current.info);

    let mut required = sample();
    required["extensionsRequired"] = json!(["KHR_materials_unlit"]);
    assert_eq!(
        decode_accepted("sign", "sign.gltf", &pack(&required), legacy(true))
            .unwrap_err()
            .to_string(),
        "unsupported required GLB extension \"KHR_materials_unlit\""
    );
}

/// The catalog entry the importer at `6e046f4e`, before Unlit import, wrote
/// for the shipped sample. It must keep opening exactly as recorded.
#[test]
fn catalog_written_before_unlit_import_still_opens() {
    let recorded = r#"{"id":"unlit-paint","source":"Assets/UnlitPaint.gltf","hash":"66b46f942221c68189533d3243f9c85659b5a7077862729f1f23a5332c57b9d7","nodes":{"Lit":{"name":"Lit","parent":null,"translation":[0.0,0.0,0.0],"rotation":[0.0,-0.0,0.0],"scale":[1.0,1.0,1.0],"mesh_id":"glb-mesh-0c21d39be1b4d6e5d538a86b4d253aae5d4fcb7aa4729dfc15514d661425642d","material":"Plaster"},"Painted":{"name":"Painted","parent":null,"translation":[0.0,0.0,0.0],"rotation":[0.0,-0.0,0.0],"scale":[1.0,1.0,1.0],"mesh_id":"glb-mesh-cffac37b007f3c69cc667ac8105fec075ac8c9322d628f0bccba4926a8290314","material":"Painted Sign"}},"materials":{"Painted Sign":{"base_color_factor":[1.0,0.8,0.6],"opacity":0.75,"alpha_mode":"blend","double_sided":true,"roughness":0.9,"base_color_texture":"glb-base-color-f829adef015cbaa65d3485543de77ad4ff8fd33b00563e86747daf549a53372e","linear":true,"repeat":false},"Plaster":{"base_color_factor":[0.8,0.8,0.8],"roughness":0.8,"base_color_texture":null,"linear":true,"repeat":true}},"warnings":["Ignored optional glTF extension(s): KHR_materials_unlit."]}"#;
    let info: ModelInfo = serde_json::from_str(recorded).unwrap();
    let bytes = pack(&sample());
    let replayed = crate::glb_catalog::decode_generation(&info, &bytes).unwrap();
    assert_eq!(replayed.info, info);
    assert_eq!(serde_json::to_string(&replayed.info).unwrap(), recorded);
}
