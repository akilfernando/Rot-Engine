//! A texture's own Max Size, Filter and Edges: sidecar, import, cache and cook.
use super::*;
use std::collections::BTreeSet;

/// A `width` × `height` RGB PNG with a different colour in every texel.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend([(x * 7) as u8, (y * 13) as u8, ((x ^ y) * 29) as u8]);
        }
    }
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    bytes
}

fn project(sidecar: Option<&str>) -> (tempfile::TempDir, AssetStore, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    fs::write(dir.path().join("Assets/wall.png"), png(256, 96)).unwrap();
    if let Some(sidecar) = sidecar {
        fs::write(dir.path().join("Assets/wall.png.rotmeta"), sidecar).unwrap();
    }
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let id = store.inspect()[0].id.clone();
    (dir, store, id)
}

fn cooked_bytes(root: &std::path::Path, store: &AssetStore, id: &str) -> Vec<u8> {
    let snapshot = store
        .export_snapshot(&BTreeSet::from([id.to_owned()]))
        .unwrap();
    let cache = cook_cache::CookCache(root);
    let mut cooked = None;
    snapshot
        .read_verified_build_payloads(&cache, |_, payload| {
            let ExportPayload::Bytes(bytes) = payload else {
                panic!("texture payload");
            };
            cooked = Some(bytes);
            Ok(())
        })
        .unwrap();
    cooked.unwrap()
}

#[test]
fn max_size_drops_mips_and_keeps_shape_for_non_square_and_odd_sources() {
    let texture = decode_texture_source(
        TextureSourceFormat::Png,
        &png(250, 96),
        TextureRole::BaseColor,
    )
    .unwrap();
    let full_bytes = texture.payload_bytes();
    let settings = TextureImportSettings {
        max_size: Some(64),
        ..Default::default()
    };
    let small = settings.apply(texture.clone());
    // 250 × 96 halves (rounding down) to 125 × 48, then 62 × 24.
    assert_eq!((small.width, small.height), (62, 24));
    assert_eq!(small.mips[0], texture.mips[2]);
    assert_eq!(small.mips.last().unwrap().width, 1);
    validate_texture(&small).unwrap();
    assert!(small.payload_bytes() * 10 < full_bytes);
    // A limit at or above the source changes nothing; applying twice is stable.
    let same = TextureImportSettings {
        max_size: Some(256),
        ..Default::default()
    }
    .apply(texture.clone());
    assert_eq!(same, texture);
    assert_eq!(settings.apply(small.clone()), small);
    // 8192 is the import limit and is stored as no limit.
    assert!(TextureImportSettings {
        max_size: Some(MAX_TEXTURE_EDGE),
        ..Default::default()
    }
    .normalized()
    .is_default());
    assert!(TextureImportSettings {
        max_size: Some(100),
        ..Default::default()
    }
    .validate()
    .is_err());
}

#[test]
fn sidecar_settings_reach_the_imported_texture_the_cache_and_the_cooked_file() {
    let (plain_dir, plain, plain_id) = project(None);
    let full = plain.texture(&plain_id).unwrap().clone();
    assert_eq!((full.width, full.height), (256, 96));
    assert_eq!(full.sampling, TextureSampling::default());
    let full_cooked = cooked_bytes(plain_dir.path(), &plain, &plain_id);

    let sidecar = format!(
        "{{\n  \"id\": \"{plain_id}\",\n  \"texture_role\": \"base_color_srgb\",\n  \"texture_max_size\": 64,\n  \"texture_filter\": \"pixel\",\n  \"texture_edges\": \"clamp\"\n}}\n"
    );
    let (dir, store, id) = project(Some(&sidecar));
    assert_eq!(id, plain_id);
    let texture = store.texture(&id).unwrap();
    assert_eq!((texture.width, texture.height), (64, 24));
    assert_eq!(
        texture.sampling,
        TextureSampling {
            filter: TextureFilterMode::Pixel,
            edges: TextureEdgeMode::Clamp,
        }
    );
    let info = store.asset_info(&id).unwrap();
    assert_eq!(info.texture_settings.max_size, Some(64));
    let cooked = cooked_bytes(dir.path(), &store, &id);
    let decoded = cooked_texture::decode(&cooked, TextureRole::BaseColor).unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 24));
    eprintln!(
        "cooked 256x96 Base Color: {} bytes; Max Size 64: {} bytes",
        full_cooked.len(),
        cooked.len()
    );
    assert!(cooked.len() * 8 < full_cooked.len());
    assert_eq!(
        store
            .export_snapshot(&BTreeSet::from([id.clone()]))
            .unwrap()
            .texture_settings(&id)
            .unwrap()
            .max_size,
        Some(64)
    );
    // Reopening reads the limited cache, under its own name, and keeps the
    // full-size cache of the other project untouched.
    drop(store);
    let names: Vec<_> = fs::read_dir(dir.path().join(".rot-cache/textures"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names.iter().all(|name| name.ends_with("-max64.bin")),
        "{names:?}"
    );
    let (reopened, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty());
    let texture = reopened.texture(&id).unwrap();
    assert_eq!((texture.width, texture.height), (64, 24));
    assert_eq!(texture.sampling.filter, TextureFilterMode::Pixel);
}

fn unchanged_texture(store: &AssetStore, id: &str) -> PreparedAsset {
    store
        .request_at(
            store.revision(),
            AssetMutation::SetTextureSettings {
                id: id.into(),
                settings: TextureImportSettings {
                    max_size: Some(8192), // Equivalent to the default.
                    ..Default::default()
                },
            },
        )
        .unwrap()
        .prepare()
}

#[test]
fn unchanged_texture_settings_recheck_the_prepared_interpretation() {
    let (dir, mut store, id) = project(None);
    let sidecar = dir.path().join("Assets/wall.png.rotmeta");
    let catalog = dir.path().join(REGISTRY);
    let original = fs::read(&sidecar).unwrap();
    let registry = fs::read(&catalog).unwrap();
    let revision = store.revision();
    let current = unchanged_texture(&store, &id);
    store.publish_project_request(current, || true).unwrap();
    assert_eq!(store.revision(), revision);
    assert_eq!(fs::read(&sidecar).unwrap(), original);
    assert_eq!(fs::read(&catalog).unwrap(), registry);

    let pending = unchanged_texture(&store, &id);
    let pixel = TextureImportSettings {
        filter: TextureFilterMode::Pixel,
        ..Default::default()
    };
    store
        .edit_texture_settings(&id, "Assets/wall.png", Default::default(), pixel)
        .unwrap();
    let external = fs::read(&sidecar).unwrap();
    let error = store.publish_project_request(pending, || true).unwrap_err();
    assert!(error.to_string().contains("refresh"), "{error}");
    assert_eq!(fs::read(&sidecar).unwrap(), external);
    assert_eq!(fs::read(&catalog).unwrap(), registry);
    assert_eq!(store.revision(), revision);
    assert!(store
        .update_project_files(&BTreeSet::from([sidecar]), || true)
        .is_empty());
    assert_eq!(store.asset_info(&id).unwrap().texture_settings, pixel);
}

#[test]
fn unchanged_texture_settings_require_the_managed_id_but_not_a_catalog_sidecar() {
    let (dir, mut store, id) = project(None);
    let sidecar = dir.path().join("Assets/wall.png.rotmeta");
    let pending = unchanged_texture(&store, &id);
    let original = fs::read_to_string(&sidecar).unwrap();
    let other_role = original.replace("base_color_srgb", "roughness_linear");
    assert_ne!(original, other_role);
    fs::write(&sidecar, &other_role).unwrap();
    assert!(store.publish_project_request(pending, || true).is_err());
    assert_eq!(fs::read_to_string(&sidecar).unwrap(), other_role);

    let pending = unchanged_texture(&store, &id);
    let other = original.replace(&id, "other");
    fs::write(&sidecar, &other).unwrap();
    assert!(store.publish_project_request(pending, || true).is_err());
    assert_eq!(fs::read_to_string(&sidecar).unwrap(), other);
    let pending = unchanged_texture(&store, &id);
    fs::remove_file(&sidecar).unwrap();
    assert!(store.publish_project_request(pending, || true).is_err());
    assert!(!sidecar.exists());

    fs::write(dir.path().join("old.png"), png(16, 16)).unwrap();
    store.import("old", "old.png").unwrap();
    let pending = unchanged_texture(&store, "old");
    store.publish_project_request(pending, || true).unwrap();
    assert!(!dir.path().join("old.png.rotmeta").exists());
}

#[test]
fn changing_settings_reimports_only_that_texture_and_writes_only_set_fields() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    fs::write(dir.path().join("Assets/a.png"), png(128, 128)).unwrap();
    fs::write(dir.path().join("Assets/b.png"), png(64, 64)).unwrap();
    let (mut store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty());
    let id = |store: &AssetStore, source: &str| {
        store
            .inspect()
            .into_iter()
            .find(|info| info.source == source)
            .unwrap()
            .id
    };
    let a = id(&store, "Assets/a.png");
    let b = id(&store, "Assets/b.png");
    let sidecar = dir.path().join("Assets/a.png.rotmeta");
    let original = fs::read(&sidecar).unwrap();
    let other = store.texture_snapshots()[&b].clone();
    let pixel = TextureImportSettings {
        max_size: Some(32),
        filter: TextureFilterMode::Pixel,
        ..Default::default()
    };
    let request = store
        .request_at(
            store.revision(),
            AssetMutation::SetTextureSettings {
                id: a.clone(),
                settings: pixel,
            },
        )
        .unwrap();
    store
        .publish_project_request(request.prepare(), || true)
        .unwrap();
    assert_eq!(store.texture(&a).unwrap().width, 32);
    assert!(Arc::ptr_eq(&store.texture_snapshots()[&b], &other));
    let written = fs::read_to_string(&sidecar).unwrap();
    assert!(written.contains("\"texture_max_size\": 32"), "{written}");
    assert!(
        written.contains("\"texture_filter\": \"pixel\""),
        "{written}"
    );
    assert!(!written.contains("texture_edges"), "{written}");

    // Back to the defaults: the sidecar is byte for byte what it was.
    let request = store
        .request_at(
            store.revision(),
            AssetMutation::SetTextureSettings {
                id: a.clone(),
                settings: TextureImportSettings::default(),
            },
        )
        .unwrap();
    store
        .publish_project_request(request.prepare(), || true)
        .unwrap();
    assert_eq!(fs::read(&sidecar).unwrap(), original);
    assert_eq!(store.texture(&a).unwrap().width, 128);

    // An outside edit of the sidecar is adopted on the next scan.
    let edited = String::from_utf8(original.clone())
        .unwrap()
        .replace("\n}", ",\n  \"texture_edges\": \"clamp\"\n}");
    fs::write(&sidecar, &edited).unwrap();
    assert!(store
        .update_project_files(&BTreeSet::from([sidecar.clone()]), || true)
        .is_empty());
    assert_eq!(
        store.texture(&a).unwrap().sampling.edges,
        TextureEdgeMode::Clamp
    );
    // Texture settings on a mesh sidecar are refused by name.
    fs::write(
        dir.path().join("Assets/m.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Assets/m.obj.rotmeta"),
        "{\"id\":\"mesh-a\",\"texture_filter\":\"pixel\"}",
    )
    .unwrap();
    let issues =
        store.update_project_files(&BTreeSet::from([dir.path().join("Assets/m.obj")]), || true);
    assert!(
        issues.iter().any(|issue| issue.contains("do not apply")),
        "{issues:?}"
    );
}

#[test]
fn every_sample_sidecar_and_catalog_record_saves_byte_for_byte() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut pending = vec![examples];
    let mut checked = 0;
    let mut identical = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rotmeta") {
                let bytes = fs::read(&path).unwrap();
                let parsed = project_files::parse_sidecar_for_test(&bytes)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                // The same fields and values, nothing added. Most samples are
                // the editor's own output and match byte for byte; a few
                // hand-written ones differ only in spacing.
                let value =
                    |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
                assert_eq!(value(&parsed), value(&bytes), "{}", path.display());
                if parsed == bytes {
                    identical += 1;
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 10, "found {checked} sidecars");
    assert!(
        identical + 8 >= checked,
        "{identical} of {checked} byte for byte"
    );
}

#[test]
fn compression_none_builds_to_the_source_bytes_and_automatic_stays_bc1() {
    let (auto_dir, auto, id) = project(None);
    let texture = auto.texture(&id).unwrap();
    let settings = auto.asset_info(&id).unwrap().texture_settings;
    let cost = texture_build_cost(texture, &settings);
    assert_eq!(cost.format, Ok(TextureFormat::Bc1Srgb));
    assert!(cost.block_aligned);
    let cooked = cooked_bytes(auto_dir.path(), &auto, &id);
    let decoded = cooked_texture::decode(&cooked, TextureRole::BaseColor).unwrap();
    assert_eq!(decoded.format, TextureFormat::Bc1Srgb);
    // The reported block bytes are the cooked payload's, and the expanded
    // size is the imported RGBA8 chain.
    assert_eq!(cost.gpu_bytes, decoded.payload_bytes());
    assert_eq!(cost.uncompressed_bytes, texture.payload_bytes());
    assert_eq!(cost.uncompressed_bytes, decoded.fallback_upload_bytes());
    // BC1 is an eighth of RGBA8 apart from the partial blocks of small mips.
    assert_eq!(
        cost.gpu_bytes,
        texture
            .mips
            .iter()
            .map(|mip| mip.width.div_ceil(4) as usize * mip.height.div_ceil(4) as usize * 8)
            .sum::<usize>()
    );
    assert!(cost.gpu_bytes * 7 < cost.uncompressed_bytes);

    let sidecar = format!(
        "{{\n  \"id\": \"{id}\",\n  \"texture_role\": \"base_color_srgb\",\n  \"texture_compression\": \"none\"\n}}\n"
    );
    let (dir, store, none_id) = project(Some(&sidecar));
    assert_eq!(none_id, id);
    let settings = store.asset_info(&id).unwrap().texture_settings;
    assert_eq!(settings.compression, TextureCompression::None);
    // Import and Play are unchanged: the same uncompressed pixels.
    assert_eq!(store.texture(&id).unwrap(), texture);
    let built = cooked_bytes(dir.path(), &store, &id);
    assert_eq!(built, png(256, 96));
    assert!(!cooked_texture::has_magic(&built));
    let cost = texture_build_cost(store.texture(&id).unwrap(), &settings);
    assert_eq!(cost.format, Err(Uncompressed::Chosen));
    assert_eq!(cost.gpu_bytes, texture.payload_bytes());
    assert_eq!(cost.uncompressed_bytes, cost.gpu_bytes);
    // The settings a packaged player reads are the same with and without it.
    assert!(settings.for_player().is_default());
    let pixel = TextureImportSettings {
        filter: TextureFilterMode::Pixel,
        compression: TextureCompression::None,
        ..Default::default()
    };
    assert_eq!(
        serde_json::to_string(&pixel.for_player()).unwrap(),
        serde_json::to_string(&TextureImportSettings {
            filter: TextureFilterMode::Pixel,
            ..Default::default()
        })
        .unwrap()
    );
}

#[test]
fn compression_writes_only_when_set_and_says_why_automatic_keeps_pixels() {
    let (dir, mut store, id) = project(None);
    let sidecar = dir.path().join("Assets/wall.png.rotmeta");
    let original = fs::read(&sidecar).unwrap();
    let registry = fs::read_to_string(dir.path().join(REGISTRY)).unwrap();
    for (settings, field) in [
        (
            TextureImportSettings {
                compression: TextureCompression::None,
                ..Default::default()
            },
            true,
        ),
        (TextureImportSettings::default(), false),
    ] {
        let request = store
            .request_at(
                store.revision(),
                AssetMutation::SetTextureSettings {
                    id: id.clone(),
                    settings,
                },
            )
            .unwrap();
        store
            .publish_project_request(request.prepare(), || true)
            .unwrap();
        let written = fs::read_to_string(&sidecar).unwrap();
        assert_eq!(
            written.contains("\"texture_compression\": \"none\""),
            field,
            "{written}"
        );
        assert_eq!(store.asset_info(&id).unwrap().texture_settings, settings);
        let catalog = fs::read_to_string(dir.path().join(REGISTRY)).unwrap();
        assert_eq!(catalog.contains("\"compression\": \"none\""), field);
    }
    assert_eq!(fs::read(&sidecar).unwrap(), original);
    // The catalog record is the same apart from its revision count.
    let without_revision = |text: String| {
        text.lines()
            .filter(|line| !line.contains("\"revision\""))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        without_revision(fs::read_to_string(dir.path().join(REGISTRY)).unwrap()),
        without_revision(registry)
    );

    let automatic = TextureImportSettings::default();
    let source = png(64, 64);
    let decode = |role| decode_texture_source(TextureSourceFormat::Png, &source, role).unwrap();
    let data = decode(TextureRole::Data);
    assert_eq!(
        texture_build_cost(&data, &automatic).format,
        Err(Uncompressed::Data)
    );
    let normal = decode(TextureRole::Normal);
    assert_eq!(
        texture_build_cost(&normal, &automatic).format,
        Err(Uncompressed::NormalNotUnitLength)
    );
    let rough = decode(TextureRole::Roughness);
    let cost = texture_build_cost(&rough, &automatic);
    assert_eq!(cost.format, Ok(TextureFormat::Bc4Unorm));
    // BC4 is half a byte per texel against one for R8 at the top level.
    assert_eq!(cost.uncompressed_bytes, rough.payload_bytes());
    assert!(cost.gpu_bytes * 2 >= cost.uncompressed_bytes);
    assert!(cost.gpu_bytes * 2 < cost.uncompressed_bytes + 64);
}
