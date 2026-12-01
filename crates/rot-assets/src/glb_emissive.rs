//! `KHR_materials_emissive_strength` import checks against the shipped sample.
use super::*;
use serde_json::{json, Value};

const SAMPLE: &[u8] = include_bytes!("../../../examples/vertex-colors/EmissiveSign.gltf");
const NAME: &str = "KHR_materials_emissive_strength";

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

fn with_marker(marker: Value) -> Value {
    let mut doc = sample();
    doc["materials"][0]["extensions"][NAME] = marker;
    doc
}

#[test]
fn optional_and_required_strength_imports_beside_a_plain_neighbor() {
    let mut required = sample();
    required["extensionsRequired"] = json!([NAME]);
    for doc in [sample(), required] {
        let model = import(&doc).unwrap();
        assert_eq!(model.info.warnings, Vec::<String>::new());
        let neon = &model.info.materials["Neon"];
        assert_eq!(neon.emission_color, [1.0, 0.35, 0.1]);
        assert_eq!(neon.emission_strength, 4.0);
        assert_eq!(model.info.materials["Plaster"].emission_strength, 1.0);
        let json = serde_json::to_value(&model.info).unwrap();
        assert_eq!(json["materials"]["Neon"]["emission_strength"], json!(4.0));
        assert!(json["materials"]["Plaster"]
            .get("emission_strength")
            .is_none());
    }
}

#[test]
fn strength_defaults_clamps_and_rejects_malformed_values() {
    for (marker, expected) in [
        (json!({}), 1.0),
        (json!({"extras": 1}), 1.0),
        (json!({"emissiveStrength": 0}), 0.0),
        (json!({"emissiveStrength": 2.5, "future": [1]}), 2.5),
    ] {
        let model = import(&with_marker(marker)).unwrap();
        assert_eq!(model.info.materials["Neon"].emission_strength, expected);
        assert_eq!(model.info.warnings, Vec::<String>::new());
    }

    let model = import(&with_marker(json!({"emissiveStrength": 50000}))).unwrap();
    assert_eq!(model.info.materials["Neon"].emission_strength, 1000.0);
    assert_eq!(
        model.info.warnings,
        ["Neon: emissive strength clamped to 1000"]
    );

    for marker in [
        json!(null),
        json!(4),
        json!([{}]),
        json!({"emissiveStrength": -1}),
        json!({"emissiveStrength": "4"}),
        json!({"emissiveStrength": null}),
        json!({"emissiveStrength": [4]}),
    ] {
        assert_eq!(
            import(&with_marker(marker)).unwrap_err(),
            "GLB material \"Neon\" KHR_materials_emissive_strength requires an object with a finite emissiveStrength of at least 0"
        );
    }
}

#[test]
fn only_declared_strength_counts_and_other_names_stay_in_the_summary() {
    for marker in [json!({"emissiveStrength": 9}), json!(null)] {
        let mut undeclared = with_marker(marker);
        undeclared.as_object_mut().unwrap().remove("extensionsUsed");
        let model = import(&undeclared).unwrap();
        assert_eq!(model.info.materials["Neon"].emission_strength, 1.0);
        assert_eq!(model.info.warnings, Vec::<String>::new());
    }

    let mut declaration_only = sample();
    declaration_only["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("extensions");
    let model = import(&declaration_only).unwrap();
    assert_eq!(model.info.materials["Neon"].emission_strength, 1.0);
    assert_eq!(model.info.warnings, Vec::<String>::new());

    let mut mixed = sample();
    mixed["extensionsUsed"] = json!([
        "VENDOR_zeta",
        NAME,
        "KHR_materials_unlit",
        "KHR_materials_ior"
    ]);
    let model = import(&mixed).unwrap();
    assert_eq!(model.info.materials["Neon"].emission_strength, 4.0);
    assert_eq!(
        model.info.warnings,
        ["Ignored optional glTF extension(s): KHR_materials_ior, VENDOR_zeta."]
    );

    let mut other = sample();
    other["extensionsUsed"] = json!([NAME, "KHR_materials_clearcoat"]);
    other["extensionsRequired"] = json!([NAME, "KHR_materials_clearcoat"]);
    assert_eq!(
        import(&other).unwrap_err(),
        "unsupported required GLB extension \"KHR_materials_clearcoat\""
    );
}

#[test]
fn generations_accepted_before_emissive_strength_replay_at_one() {
    let legacy = || ImportFeatures {
        emissive_strength: false,
        ..ImportFeatures::CURRENT
    };
    for doc in [sample(), with_marker(json!("ignored before"))] {
        let bytes = pack(&doc);
        let old = decode_accepted("sign", "sign.gltf", &bytes, legacy()).unwrap();
        assert!(old.info.ignored_emissive_strength());
        assert_eq!(
            old.info.warnings,
            ["Ignored optional glTF extension(s): KHR_materials_emissive_strength."]
        );
        assert_eq!(old.info.materials["Neon"].emission_strength, 1.0);
        let replayed = crate::glb_catalog::decode_generation(&old.info, &bytes).unwrap();
        assert_eq!(replayed.info, old.info);
    }
    let bytes = pack(&sample());
    let old = decode_accepted("sign", "sign.gltf", &bytes, legacy()).unwrap();
    let current = decode("sign", "sign.gltf", &bytes).unwrap();
    let replayed = crate::glb_catalog::decode_generation(&current.info, &bytes).unwrap();
    assert_eq!(replayed.info, current.info);
    let mut upgraded = old.info.clone();
    upgraded.warnings.clear();
    upgraded
        .materials
        .get_mut("Neon")
        .unwrap()
        .emission_strength = 4.0;
    assert_eq!(upgraded, current.info);

    let mut required = sample();
    required["extensionsRequired"] = json!([NAME]);
    assert_eq!(
        decode_accepted("sign", "sign.gltf", &pack(&required), legacy())
            .unwrap_err()
            .to_string(),
        "unsupported required GLB extension \"KHR_materials_emissive_strength\""
    );
}

/// The catalog entry the importer at `97d947c6`, before emissive strength,
/// wrote for the shipped sample. It must keep opening exactly as recorded.
#[test]
fn catalog_written_before_emissive_strength_still_opens() {
    let recorded = r#"{"id":"emissive-sign","source":"Assets/EmissiveSign.gltf","hash":"4df6fb8033bd93be19890d3b3263bfe159639757542392f9c32599b65e5f627b","nodes":{"Sign":{"name":"Sign","parent":null,"translation":[0.0,0.0,0.0],"rotation":[0.0,-0.0,0.0],"scale":[1.0,1.0,1.0],"mesh_id":"glb-mesh-ebe43bf4df3ef09b7cf8371d63f70bdb3101dd5fdecff32ae9911627b567c88d","material":"Neon"},"Wall":{"name":"Wall","parent":null,"translation":[0.0,0.0,0.0],"rotation":[0.0,-0.0,0.0],"scale":[1.0,1.0,1.0],"mesh_id":"glb-mesh-218776b65b779ec3cb24b3dc1f24c353bac7e15d4e7e2b55d6bf257acd53a243","material":"Plaster"}},"materials":{"Neon":{"base_color_factor":[0.05,0.05,0.05],"emission_color":[1.0,0.35,0.1],"roughness":0.6,"base_color_texture":null,"linear":true,"repeat":true},"Plaster":{"base_color_factor":[0.8,0.8,0.8],"roughness":0.8,"base_color_texture":null,"linear":true,"repeat":true}},"warnings":["Ignored optional glTF extension(s): KHR_materials_emissive_strength."]}"#;
    let info: ModelInfo = serde_json::from_str(recorded).unwrap();
    let bytes = pack(&sample());
    let replayed = crate::glb_catalog::decode_generation(&info, &bytes).unwrap();
    assert_eq!(replayed.info, info);
    assert_eq!(serde_json::to_string(&replayed.info).unwrap(), recorded);
}
