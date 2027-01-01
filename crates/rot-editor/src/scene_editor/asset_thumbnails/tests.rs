use super::*;
use rot_assets::{TextureFormat, TextureMip};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

fn key(recipe: &Recipe, edge: u32) -> Key {
    Key {
        id: recipe.id.clone(),
        revision: recipe.revision.clone(),
        edge,
    }
}

fn draw(recipe: &Recipe, meshes: &MeshMap, textures: &TextureMap) -> egui::ColorImage {
    let work = recipe.work(key(recipe, 96), meshes, textures).unwrap();
    render::render(work, || false).unwrap()
}

fn solid_texture(rgb: [u8; 3]) -> Arc<Texture> {
    Arc::new(Texture {
        sampling: Default::default(),
        role: TextureRole::BaseColor,
        format: TextureFormat::Rgba8Srgb,
        width: 1,
        height: 1,
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            bytes: [rgb.as_slice(), &[255]].concat(),
        }],
    })
}

fn solid_png(rgb: [u8; 3]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
    bytes
}

fn material_file(id: &str, material: OpaqueMaterial) -> MaterialFile {
    let bytes = MaterialSource::new(material).unwrap().write_json().unwrap();
    MaterialFile::from_bytes(
        id.to_owned(),
        format!("Assets/{id}.material.json"),
        bytes.into(),
    )
}

fn lit_center(image: &egui::ColorImage) -> egui::Color32 {
    image.pixels[(image.height() / 2) * image.width() + image.width() / 2]
}

#[test]
fn canopy_thumbnail_uses_actual_models_and_materials() {
    let project = tempfile::tempdir().unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    fs::create_dir_all(project.path().join("Assets/Kenney/Textures")).unwrap();
    let paths = ["Assets/runner.glb", "Assets/Kenney/platform.glb"];
    for path in paths
        .into_iter()
        .chain(["Assets/Kenney/Textures/colormap.png"])
    {
        fs::copy(sample.join(path), project.path().join(path)).unwrap();
    }
    let (store, issues) = AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let meshes = store.mesh_snapshots();
    let textures = store.texture_snapshots();
    let find = |path| store.models().find(|model| model.source == path).unwrap();
    let runner = find(paths[0]);
    assert!(!runner.skins.is_empty());
    let skinned_meshes: Vec<_> = runner
        .nodes
        .values()
        .filter(|node| node.skin.is_some())
        .filter_map(|node| node.mesh_id.as_ref())
        .map(|id| &meshes[id])
        .collect();
    assert!(!skinned_meshes.is_empty());
    for mesh in skinned_meshes {
        assert!(mesh.has_complete_skinning());
        assert!(
            mesh.colors.is_none(),
            "white RGBA uses the original mesh payload"
        );
    }
    let images = paths.map(|path| {
        let recipe = Recipe::model(&TextureRevisions::new(&store), find(path), None).unwrap();
        draw(&recipe, &meshes, &textures)
    });
    let silhouette = |image: &egui::ColorImage| {
        let mut bounds = [image.width(), image.height(), 0, 0];
        let mut pixels = 0;
        for (index, pixel) in image.pixels.iter().enumerate() {
            if pixel.a() > 0 {
                let (x, y) = (index % image.width(), index / image.width());
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
                pixels += 1;
            }
        }
        assert!(pixels > 300, "empty or too small: {bounds:?}");
        (
            (bounds[2] - bounds[0]) as f32 / (bounds[3] - bounds[1]) as f32,
            pixels,
        )
    };
    let runner = silhouette(&images[0]);
    let platform = silhouette(&images[1]);
    assert!(
        runner.0 < 1.0 && platform.0 > 1.15,
        "runner: {runner:?}, platform: {platform:?}"
    );

    let swatches = [("warm", [0.8, 0.01, 0.02]), ("cool", [0.02, 0.1, 0.8])];
    let [warm, cool] = swatches.map(|(id, tint)| {
        let file = material_file(
            id,
            OpaqueMaterial {
                tint,
                ..Default::default()
            },
        );
        let recipe = Recipe::material(&TextureRevisions::new(&store), &file, None).unwrap();
        lit_center(&draw(&recipe, &meshes, &textures))
    });
    assert!(i16::from(warm.r()) - i16::from(warm.b()) > 60);
    assert!(i16::from(cool.b()) - i16::from(cool.r()) > 60);
}

#[test]
fn vertex_colors_replace_the_same_source_thumbnail_and_mix_corners() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("VertexPaint.gltf");
    let fixture = include_bytes!("../../../../../examples/vertex-colors/VertexPaint.gltf");
    fs::write(source, fixture).unwrap();
    let mut store = AssetStore::open(project.path()).unwrap();
    let current = store.import_glb_at(0, "paint", "VertexPaint.gltf").unwrap();
    let mut previous = current.clone();
    previous.warnings.push("Vertex colors omitted.".into());
    let revisions = TextureRevisions::new(&store);
    let old_recipe = Recipe::model(&revisions, &previous, None).unwrap();
    let new_recipe = Recipe::model(&revisions, &current, Some(&old_recipe)).unwrap();
    assert_eq!(old_recipe.revision.source, new_recipe.revision.source);
    assert_ne!(key(&old_recipe, 96), key(&new_recipe, 96));
    let meshes = store.mesh_snapshots();
    let old_meshes = meshes
        .iter()
        .map(|(id, mesh)| {
            let mut white = mesh.as_ref().clone();
            white.colors = None;
            (id.clone(), Arc::new(white))
        })
        .collect();
    let textures = TextureMap::new();
    let white = draw(&old_recipe, &old_meshes, &textures);
    assert!(white
        .pixels
        .iter()
        .all(|pixel| pixel.r() == pixel.g() && pixel.r() == pixel.b()));
    let painted = draw(&new_recipe, &meshes, &textures);
    for channel in 0..3 {
        assert!(painted.pixels.iter().any(|pixel| {
            let rgb = pixel.to_array();
            rgb[channel] > 140
                && (0..3)
                    .filter(|i| *i != channel)
                    .all(|other| i16::from(rgb[channel]) - i16::from(rgb[other]) > 55)
        }));
    }
    let center = lit_center(&painted).to_array();
    assert!(
        center[..3].iter().all(|&value| (85..210).contains(&value)),
        "{center:?}"
    );
}

#[test]
fn unlit_reimport_replaces_the_same_source_thumbnail_and_ignores_lighting() {
    let project = tempfile::tempdir().unwrap();
    let fixture = include_bytes!("../../../../../examples/vertex-colors/UnlitPaint.gltf");
    fs::write(project.path().join("UnlitPaint.gltf"), fixture).unwrap();
    let mut store = AssetStore::open(project.path()).unwrap();
    let current = store.import_glb_at(0, "sign", "UnlitPaint.gltf").unwrap();
    let mut previous = current.clone();
    previous.materials.get_mut("Painted Sign").unwrap().unlit = false;
    previous
        .warnings
        .push("Ignored optional glTF extension(s): KHR_materials_unlit.".into());
    let revisions = TextureRevisions::new(&store);
    let old_recipe = Recipe::model(&revisions, &previous, None).unwrap();
    let new_recipe = Recipe::model(&revisions, &current, Some(&old_recipe)).unwrap();
    assert_eq!(old_recipe.revision.source, new_recipe.revision.source);
    assert_ne!(key(&old_recipe, 96), key(&new_recipe, 96));
    let meshes = store.mesh_snapshots();
    let textures = store.texture_snapshots();
    let lit = draw(&old_recipe, &meshes, &textures);
    let unlit = draw(&new_recipe, &meshes, &textures);
    let width = lit.width();
    let half = |image: &egui::ColorImage, left: bool| {
        image
            .pixels
            .iter()
            .enumerate()
            .filter(|(index, _)| (index % width < width / 2) == left)
            .map(|(_, pixel)| pixel.to_array())
            .collect::<Vec<_>>()
    };
    // The Lit neighbor on the right keeps its shading. The painted quad on
    // the left changes once it stops responding to the preview light.
    assert_eq!(half(&lit, false), half(&unlit, false));
    assert_ne!(half(&lit, true), half(&unlit, true));
}

#[test]
fn thumbnail_dependency_reimport_preserves_unrelated_cache_and_discards_stale_work() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("color.png");
    fs::write(&path, solid_png([255, 0, 0])).unwrap();
    let mut store = AssetStore::open(project.path()).unwrap();
    store
        .import_texture("base", "color.png", TextureRole::BaseColor)
        .unwrap();
    let file = material_file(
        "paint",
        OpaqueMaterial {
            base_color_texture: Some("base".into()),
            ..Default::default()
        },
    );
    let from_bytes = |store: &AssetStore, previous| {
        Recipe::material(&TextureRevisions::new(store), &file, previous).unwrap()
    };
    let before = from_bytes(&store, None);
    let ctx = egui::Context::default();
    let mut previews = Thumbnails::default();
    previews.refresh(&store);
    let images = store.texture_snapshots();
    let red = draw(&before, &MeshMap::new(), &images);
    let center = lit_center(&red);
    assert!(i16::from(center.r()) - i16::from(center.b()) > 60);
    let old = key(&before, 96);
    previews.insert(
        &ctx,
        Completed {
            key: old.clone(),
            image: Some(red.clone()),
        },
    );
    let original = previews.cache["paint"].image.as_ref().unwrap().0.id();

    fs::write(
        project.path().join("unrelated.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    store.import("unrelated", "unrelated.obj").unwrap();
    previews.refresh(&store);
    let unchanged = from_bytes(&store, Some(&before));
    assert_eq!(old, key(&unchanged, 96));
    assert_eq!(
        previews
            .begin(96.0, &ctx)
            .image(&ctx, &unchanged)
            .unwrap()
            .0,
        original
    );

    fs::write(&path, solid_png([0, 0, 255])).unwrap();
    store.refresh("base").unwrap();
    previews.refresh(&store);
    let after = from_bytes(&store, Some(&before));
    let new_key = key(&after, 96);
    assert_eq!(old.revision.source, new_key.revision.source);
    assert_ne!(old, new_key);
    let blue = draw(&after, &MeshMap::new(), &store.texture_snapshots());
    let center = lit_center(&blue);
    assert!(i16::from(center.b()) - i16::from(center.r()) > 60);

    // Match only current revision and physical size even if an older result
    // happens to be available when the next frame is drawn.
    let shared = Arc::new(Shared::default());
    {
        let mut state = shared.state.lock().unwrap();
        state.ready.push_back(Completed {
            key: old,
            image: Some(red),
        });
        state.ready.push_back(Completed {
            key: new_key,
            image: Some(blue),
        });
    }
    previews.worker = Some(Worker(shared.clone()));
    previews.has_demand = true;
    let mut frame = previews.begin(96.0, &ctx);
    let accepted = frame.image(&ctx, &after).unwrap().0;
    frame.finish(&ctx, &MeshMap::new(), &TextureMap::new());
    assert_ne!(original, accepted);
    assert!(shared.state.lock().unwrap().ready.is_empty());
    assert_eq!(
        previews.begin(96.0, &ctx).image(&ctx, &after).unwrap().0,
        accepted
    );
    assert!(previews.begin(64.0, &ctx).image(&ctx, &after).is_none());

    let other = tempfile::tempdir().unwrap();
    previews.refresh(&AssetStore::open(other.path()).unwrap());
    assert!(previews.cache.is_empty());

    let role_mismatch = material_file(
        "invalid-map",
        OpaqueMaterial {
            normal_texture: Some("base".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        Recipe::material(&TextureRevisions::new(&store), &role_mismatch, None)
            .unwrap()
            .revision
            .textures,
        [(TextureRole::Normal, "base".into(), None)]
    );
    let corrupt = MaterialFile::from_bytes(
        "broken".into(),
        "broken.material.json".into(),
        b"[".as_slice().into(),
    );
    assert!(Recipe::material(&TextureRevisions::new(&store), &corrupt, None).is_none());
}

#[test]
fn thumbnail_queue_drains_a_full_viewport_and_bounds_retained_images() {
    let ctx = egui::Context::default();
    let mut thumbnails = Thumbnails::default();
    let mut textures = TextureMap::new();
    let recipes: Vec<_> = (0..MAX_WAITING * 3)
        .map(|index| {
            let id = format!("texture-{index}");
            textures.insert(id.clone(), solid_texture([index as u8, 64, 64]));
            Recipe::new(
                &id,
                "first".into(),
                Interpretation::Texture(Some(TextureRole::BaseColor)),
                Source::Texture,
                Vec::new(),
            )
        })
        .collect();
    let stop = Instant::now() + Duration::from_secs(5);
    let meshes = MeshMap::new();
    let mut settled = false;
    while Instant::now() < stop {
        let mut frame = thumbnails.begin(64.0, &ctx);
        let visible = recipes
            .iter()
            .filter(|recipe| frame.image(&ctx, recipe).is_some())
            .count();
        frame.finish(&ctx, &meshes, &textures);
        let state = thumbnails.worker.as_ref().unwrap().0.state.lock().unwrap();
        assert!(state.waiting.len() <= MAX_WAITING && state.ready.len() <= MAX_READY);
        if visible == recipes.len() {
            assert!(!thumbnails.has_demand);
            assert!(state.waiting.is_empty() && state.ready.is_empty() && state.active.is_none());
            settled = true;
            break;
        }
        drop(state);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(settled);

    for index in 0..MAX_CACHE_ENTRIES * 2 {
        let mut key = key(&recipes[0], MAX_EDGE);
        key.id = format!("stress-{index}").into();
        let edge = key.edge as usize;
        let image =
            (index % 2 == 0).then(|| egui::ColorImage::filled([edge, edge], egui::Color32::RED));
        thumbnails.insert(&ctx, Completed { key, image });
        assert!(thumbnails.bytes <= MAX_CACHE_BYTES && thumbnails.cache.len() <= MAX_CACHE_ENTRIES);
    }
    assert!(!thumbnails.cache.contains_key("stress-0"));
    assert!(thumbnails.cache.contains_key("stress-511"));
}

#[test]
fn thumbnail_scroll_and_hide_cancel_obsolete_jobs() {
    let ctx = egui::Context::default();
    let shared = Arc::new(Shared::default());
    let mut thumbnails = Thumbnails {
        worker: Some(Worker(shared.clone())),
        ..Default::default()
    };
    let texture = solid_texture([66, 66, 66]);
    let make = |id| {
        Recipe::new(
            id,
            "revision".into(),
            Interpretation::Texture(Some(TextureRole::BaseColor)),
            Source::Texture,
            Vec::new(),
        )
    };
    let from = make("from");
    let to = make("to");
    let textures = TextureMap::from([("from".into(), texture.clone()), ("to".into(), texture)]);
    let meshes = MeshMap::new();
    let mut frame = thumbnails.begin(64.0, &ctx);
    assert!(frame.image(&ctx, &from).is_none());
    frame.finish(&ctx, &meshes, &textures);
    let canceled = Arc::new(AtomicBool::new(false));
    let old = {
        let mut state = shared.state.lock().unwrap();
        let job = state.waiting.pop_front().unwrap();
        let key = job.key.clone();
        state.active = Some((key.clone(), canceled.clone()));
        key
    };

    let mut frame = thumbnails.begin(64.0, &ctx);
    assert!(frame.image(&ctx, &to).is_none());
    frame.finish(&ctx, &meshes, &textures);
    assert!(canceled.load(Ordering::Relaxed));
    {
        let mut state = shared.state.lock().unwrap();
        assert_eq!(state.waiting.front().unwrap().key, key(&to, 64));
        let current = state.waiting.front().unwrap().key.clone();
        state.ready.push_back(Completed {
            key: current,
            image: None,
        });
        // A late result from the preceding viewport can never upload.
        state.ready.push_back(Completed {
            key: old,
            image: None,
        });
    }
    thumbnails.hide();
    let state = shared.state.lock().unwrap();
    assert!(state.waiting.is_empty() && state.ready.is_empty());
    assert!(!thumbnails.has_demand && thumbnails.cache.is_empty());
}

/// A terrain's thumbnail, in hills that are the same at any sample count.
fn terrain_picture(samples: usize, painted: bool, open: bool) -> egui::ColorImage {
    let mut ground = rot_assets::Terrain::flat([512.0; 2], 60.0, samples, samples).unwrap();
    let cells = samples - 1;
    for (index, height) in ground.heights.iter_mut().enumerate() {
        let [x, z] = [index % samples, index / samples].map(|at| at as f32 / cells as f32);
        *height = (((x * 9.0).sin() + (z * 7.0).cos()) * 8_000.0 + 30_000.0) as u16;
    }
    // A band of the first layer; the rest of the ground has the base layer.
    let paint = |index: usize| {
        [
            if index % samples < samples / 8 {
                255
            } else {
                0
            },
            0,
            0,
        ]
    };
    ground.weights = painted.then(|| (0..samples * samples).map(paint).collect());
    // The half at -Z has no ground.
    let hole = |index: usize| index / cells < cells / 2;
    ground.holes = open.then(|| (0..cells * cells).map(hole).collect());
    mesh_picture(ground.to_mesh().unwrap())
}

fn mesh_picture(mesh: rot_assets::Mesh) -> egui::ColorImage {
    let mesh = Arc::new(mesh);
    let work = Work {
        key: Key {
            id: "ground".into(),
            revision: Arc::new(Revision {
                source: String::new(),
                interpretation: Interpretation::Mesh(None),
                textures: Vec::new(),
            }),
            edge: 96,
        },
        source: WorkSource::Mesh(Arc::downgrade(&mesh)),
        textures: BTreeMap::new(),
    };
    render::render(work, || false).unwrap()
}

#[test]
fn an_imported_grid_keeps_the_thumbnail_of_a_model() {
    // A model with the layout of a terrain. Its colors are colors, and it is
    // red where their alpha shows it.
    let ground = rot_assets::Terrain::flat([64.0; 2], 8.0, 65, 65).unwrap();
    let mut model = ground.to_mesh().unwrap();
    let alpha = |at: usize| if at % 65 < 32 { u16::MAX } else { 0 };
    let colors = (0..model.vertices.len()).map(|at| [u16::MAX, 0, 0, alpha(at)]);
    model.colors = Some(colors.collect());
    model.terrain = false;
    assert!(rot_scene::height_grid(&Arc::new(model.clone())).is_some());
    // The same triangles in another order are no grid to anybody.
    let mut other = model.clone();
    other.indices.rotate_left(6);
    assert!(rot_scene::height_grid(&Arc::new(other.clone())).is_none());
    let (model, other) = (mesh_picture(model), mesh_picture(other));
    assert!(other.pixels.iter().any(|one| one.r() > 2 * one.g().max(1)));
    assert!(model == other, "drawn as the model it is");
}

#[test]
fn a_large_or_painted_terrain_has_a_whole_thumbnail() {
    let look = |image: &egui::ColorImage| {
        let drawn = image.pixels.iter().filter(|pixel| pixel.a() > 200);
        let (count, light) = drawn.fold((0, 0), |(count, light), pixel| {
            (count + 1, light + usize::from(pixel.g()))
        });
        (count, light / count.max(1))
    };
    // Under the triangle limit, so drawn as it is.
    let (whole, light) = look(&terrain_picture(65, false, false));
    assert!(whole > 1_000, "{whole} pixels");
    for (samples, painted) in [(65, true), (257, false), (257, true), (513, true)] {
        let (count, shade) = look(&terrain_picture(samples, painted, false));
        assert!(
            count * 20 > whole * 19,
            "{samples} samples: {count} of {whole} pixels"
        );
        assert!(
            shade.abs_diff(light) * 10 < light,
            "{samples} samples, painted {painted}: {shade}, not {light}"
        );
    }
    let (open, _) = look(&terrain_picture(513, true, true));
    assert!(
        open > whole / 4 && open < whole * 3 / 4 + whole / 10,
        "{open}"
    );
}
