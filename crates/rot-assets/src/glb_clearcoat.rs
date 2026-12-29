//! `KHR_materials_clearcoat` import checks.
use super::*;
use serde_json::{json, Value};

const NAME: &str = "KHR_materials_clearcoat";
/// Two quads with texture coordinates; "Neon" gets the coat here.
const MESHES: &[u8] = include_bytes!("../../../examples/vertex-colors/EmissiveSign.gltf");

/// The sample's meshes with `coat` on "Neon", and textures 0 and 1 reading
/// two images of their own and 2 reading the first again.
fn with_coat(coat: Value) -> Value {
    let mut doc: Value = serde_json::from_slice(MESHES).unwrap();
    doc["extensionsUsed"] = json!([NAME]);
    doc["materials"][0]["extensions"] = json!({NAME: coat});
    doc["images"] = json!([{"uri":"coat.png"},{"uri":"rough.png"}]);
    doc["textures"] = json!([{"source":0},{"source":1},{"source":0}]);
    doc
}

fn image(uri: &str) -> Vec<u8> {
    let pixel: [u8; 3] = if uri == "coat.png" {
        [200, 40, 9]
    } else {
        [30, 120, 7]
    };
    crate::texture::tests::png(
        2,
        2,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &pixel.repeat(4),
    )
}

fn pack(doc: &Value) -> Vec<u8> {
    pack_gltf(
        &serde_json::to_vec(doc).unwrap(),
        |_| unreachable!(),
        |uri| Ok(image(uri)),
    )
    .unwrap()
}

fn import(doc: &Value) -> Result<DecodedModel, String> {
    decode("car", "car.gltf", &pack(doc)).map_err(|failure| failure.to_string())
}

fn first_pixel(model: &DecodedModel, id: &str) -> (TextureRole, [u8; 4]) {
    let Payload::Texture(texture) = &model.resources[id].payload else {
        panic!("{id} is not a texture");
    };
    (texture.role, texture.mips[0].bytes[..4].try_into().unwrap())
}

#[test]
fn optional_and_required_coats_import_their_factors_and_maps() {
    let optional = with_coat(json!({
        "clearcoatFactor": 0.75, "clearcoatRoughnessFactor": 0.25,
        "clearcoatTexture": {"index": 0}, "clearcoatRoughnessTexture": {"index": 1}
    }));
    let mut required = optional.clone();
    required["extensionsRequired"] = json!([NAME]);
    for doc in [optional, required] {
        let model = import(&doc).unwrap();
        assert_eq!(model.info.warnings, Vec::<String>::new());
        let coated = &model.info.materials["Neon"];
        assert_eq!((coated.coat, coated.coat_roughness), (0.75, 0.25));
        let [coat, roughness] =
            [&coated.coat_texture, &coated.coat_roughness_texture].map(|id| id.as_deref().unwrap());
        assert_ne!(coat, roughness);
        assert_eq!(
            first_pixel(&model, coat),
            (TextureRole::Data, [200, 40, 9, 255])
        );
        assert_eq!(
            first_pixel(&model, roughness),
            (TextureRole::Data, [30, 120, 7, 255])
        );
        let plain = serde_json::to_value(&model.info.materials["Plaster"]).unwrap();
        assert!(plain
            .as_object()
            .unwrap()
            .keys()
            .all(|key| !key.contains("coat")));
        let replayed = crate::glb_catalog::decode_generation(&model.info, &pack(&doc)).unwrap();
        assert_eq!(replayed.info, model.info);
    }
}

#[test]
fn one_image_for_both_maps_is_one_resource() {
    let model = import(&with_coat(json!({
        "clearcoatFactor": 1, "clearcoatRoughnessFactor": 1,
        "clearcoatTexture": {"index": 0}, "clearcoatRoughnessTexture": {"index": 2}
    })))
    .unwrap();
    let coated = &model.info.materials["Neon"];
    assert!(coated.coat_texture.is_some());
    assert_eq!(coated.coat_texture, coated.coat_roughness_texture);
    assert_eq!(coated.textures().count(), 1);
    assert_eq!(model.info.warnings, Vec::<String>::new());
}

#[test]
fn a_coat_has_the_extensions_defaults_and_names_what_it_leaves_out() {
    // No coat: its maps are not read either.
    for coat in [
        json!({}),
        json!({"clearcoatTexture": {"index": 0}, "clearcoatRoughnessFactor": 0.5}),
    ] {
        let model = import(&with_coat(coat)).unwrap();
        let bare = &model.info.materials["Neon"];
        assert_eq!((bare.coat, bare.coat_roughness), (0.0, 0.0));
        assert_eq!(bare.textures().count(), 0);
        assert_eq!(model.info.warnings, Vec::<String>::new());
    }

    let model = import(&with_coat(json!({
        "clearcoatFactor": 1, "clearcoatNormalTexture": {"index": 0, "scale": 0.5}
    })))
    .unwrap();
    assert_eq!(model.info.materials["Neon"].coat, 1.0);
    assert_eq!(
        model.info.warnings,
        ["Neon: coat roughness drawn as 0.08, coat normal map omitted"]
    );

    let model = import(&with_coat(json!({
        "clearcoatFactor": 1, "clearcoatRoughnessFactor": 0.2,
        "clearcoatTexture": {"index": 0, "texCoord": 1}
    })))
    .unwrap();
    assert_eq!(model.info.materials["Neon"].coat_texture, None);
    assert_eq!(
        model.info.warnings,
        ["Neon: coat map omitted because it requires TEXCOORD_0"]
    );

    let mut unlit = with_coat(json!({"clearcoatFactor": 1}));
    unlit["extensionsUsed"] = json!([NAME, UNLIT_EXTENSION]);
    unlit["materials"][0]["extensions"][UNLIT_EXTENSION] = json!({});
    assert_eq!(import(&unlit).unwrap().info.materials["Neon"].coat, 0.0);
}

#[test]
fn malformed_coats_are_refused() {
    for coat in [
        json!(null),
        json!(1),
        json!([{}]),
        json!({"clearcoatFactor": -0.1}),
        json!({"clearcoatFactor": 1.5}),
        json!({"clearcoatFactor": "1"}),
        json!({"clearcoatRoughnessFactor": null}),
        json!({"clearcoatTexture": 3}),
    ] {
        assert_eq!(
            import(&with_coat(coat.clone())).unwrap_err(),
            "GLB material \"Neon\" KHR_materials_clearcoat requires an object with factors from 0 to 1",
            "{coat}"
        );
    }
}

#[test]
fn sheen_and_transmission_are_ignored_when_optional_and_refused_when_required() {
    for other in ["KHR_materials_sheen", "KHR_materials_transmission"] {
        let mut doc = with_coat(json!({"clearcoatFactor": 0.5, "clearcoatRoughnessFactor": 0.3}));
        doc["extensionsUsed"] = json!([NAME, other]);
        doc["materials"][0]["extensions"][other] = json!({});
        let model = import(&doc).unwrap();
        assert_eq!(model.info.materials["Neon"].coat, 0.5);
        assert_eq!(
            model.info.warnings,
            [format!("Ignored optional glTF extension(s): {other}.")]
        );
        doc["extensionsRequired"] = json!([other]);
        assert_eq!(
            import(&doc).unwrap_err(),
            format!("unsupported required GLB extension {other:?}")
        );
    }
}

#[test]
fn a_model_accepted_before_the_coat_opens_unchanged_and_gains_it_on_reimport() {
    let doc = with_coat(json!({
        "clearcoatFactor": 0.75, "clearcoatRoughnessFactor": 0.25,
        "clearcoatTexture": {"index": 0}
    }));
    let bytes = pack(&doc);
    let before = ImportFeatures {
        clearcoat: false,
        ..ImportFeatures::CURRENT
    };
    let old = decode_accepted("car", "car.gltf", &bytes, before).unwrap();
    assert!(old.info.ignored_clearcoat());
    assert_eq!(old.info.materials["Neon"].coat, 0.0);
    let replayed = crate::glb_catalog::decode_generation(&old.info, &bytes).unwrap();
    assert_eq!(replayed.info, old.info);

    let new = import(&doc).unwrap();
    assert!(!new.info.ignored_clearcoat());
    assert!(crate::glb_catalog::same_material_structure(
        &old.info, &new.info
    ));
    // A map that appears later in a file already read with its coat is a
    // new texture, as any other map is.
    let mut bare = new.info.clone();
    bare.materials.get_mut("Neon").unwrap().coat_texture = None;
    assert!(!crate::glb_catalog::same_material_structure(
        &bare, &new.info
    ));
}
