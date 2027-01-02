//! Morph targets become blend shapes: names, sparse and partial data,
//! bad data, clips, scale, levels of detail and the cooked form.
use crate::{
    fixtures::{face_glb, GlbParts, FACE_MOVE},
    glb::{self, DecodedModel, ImportFeatures},
    glb_catalog, *,
};
use serde_json::{json, Value};

fn decoded(bytes: &[u8]) -> DecodedModel {
    glb::decode("face", "face.glb", bytes).unwrap()
}

fn face(edit: impl FnOnce(&mut Value, &mut GlbParts)) -> DecodedModel {
    decoded(&face_glb(false, edit))
}

fn mesh_at<'a>(model: &'a DecodedModel, path: &str) -> &'a Mesh {
    let id = model.info.nodes[path].mesh_id.as_ref().unwrap();
    match &model.resources[id].payload {
        Payload::Mesh(mesh) => mesh,
        _ => panic!("not a mesh"),
    }
}

fn names(mesh: &Mesh) -> Vec<&str> {
    mesh.shapes
        .iter()
        .map(|shape| shape.name.as_str())
        .collect()
}

fn clip(model: &DecodedModel, name: &str) -> Value {
    serde_json::from_slice(&model.clips[&model.info.clips[name].id]).unwrap()
}

#[test]
fn a_face_keeps_named_shapes_with_only_the_vertices_they_move() {
    let model = face(|_, _| {});
    assert_eq!(model.info.warnings, Vec::<String>::new());
    let mesh = mesh_at(&model, "Face");
    assert_eq!(names(mesh), ["Smile", "Blink"]);
    let smile = mesh.shape("Smile").unwrap();
    assert_eq!(smile.vertices, [0, 1, 2, 3, 4]);
    assert_eq!(smile.positions, [[0.0, 0.0, FACE_MOVE]; 5]);
    assert_eq!(smile.normals, [[0.0, 0.5, -0.5]; 5]);
    assert_eq!(mesh.shape("Blink").unwrap().vertices, [20, 21, 22, 23, 24]);
    assert_eq!(smile.reach(), [[0.0; 3], [0.0, 0.0, FACE_MOVE]]);

    // Both at once add up, and a normal comes out unit length.
    let shaped = mesh.shaped_vertices([("Smile", 0.5), ("Blink", 1.0), ("Gone", 1.0)]);
    assert_eq!(shaped[0].position[2], FACE_MOVE / 2.0);
    assert_eq!(shaped[24].position[2], -FACE_MOVE);
    assert_eq!(shaped[12], mesh.vertices[12]);
    let length = shaped[24].normal.iter().map(|n| n * n).sum::<f32>();
    assert!((length - 1.0).abs() < 1e-5);
}

#[test]
fn a_mesh_without_shapes_keeps_its_cooked_bytes_and_one_with_them_reads_back() {
    let with = face(|_, _| {});
    let without = face(|document, _| {
        document["meshes"][0]["primitives"][0]
            .as_object_mut()
            .unwrap()
            .remove("targets");
    });
    let (with, without) = (mesh_at(&with, "Face"), mesh_at(&without, "Face"));
    let plain = encode_packaged_mesh(without).unwrap();
    // The form before blend shapes: a header, 24 bytes a vertex, 4 an index.
    assert_eq!(plain.len(), CACHE_HEADER_BYTES + 25 * 24 + 96 * 4);
    assert_eq!(plain[12..16], 25_u32.to_le_bytes());
    let mut bare = with.clone();
    bare.shapes.clear();
    assert_eq!(encode_packaged_mesh(&bare).unwrap(), plain);
    assert_eq!(
        serde_json::to_string(&bare).unwrap(),
        serde_json::to_string(without).unwrap()
    );

    let cooked = encode_packaged_mesh(with).unwrap();
    assert_eq!(cooked[8..12], plain[8..12], "one version for both");
    assert_eq!(cooked.len(), plain.len() + 4 + 2 * 8 + 5 + 5 + 10 * 28);
    let policy = MeshNormalPolicy::AuthoredWhenComplete;
    assert_eq!(&decode_packaged_mesh(&cooked, policy).unwrap(), with);
    assert_eq!(with.payload_bytes(), without.payload_bytes() + 10 + 10 * 28);

    // Truncated, extended or changed bytes are refused.
    for length in [plain.len(), cooked.len() - 1] {
        assert!(decode_packaged_mesh(&cooked[..length], policy).is_err());
    }
    let mut longer = cooked.clone();
    longer.push(0);
    assert!(decode_packaged_mesh(&longer, policy).is_err());
    let reseal = |mut bytes: Vec<u8>| {
        let sum = cache_checksum(&bytes);
        bytes[CACHE_SEMANTIC_BYTES..CACHE_HEADER_BYTES].copy_from_slice(&sum);
        bytes
    };
    assert!(decode_packaged_mesh(&reseal(longer), policy).is_err());
    for (offset, value) in [(0, 65_u32), (0, 0), (4, 4000), (8, 4000)] {
        let mut bad = cooked.clone();
        let at = plain.len() + offset;
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(decode_packaged_mesh(&reseal(bad), policy).is_err());
    }
}

#[test]
fn shapes_without_names_get_numbers_and_repeated_names_get_a_suffix() {
    let named = |names: Value| {
        let model = face(|document, _| {
            let mesh = &mut document["meshes"][0];
            mesh["extras"] = names;
            let targets = mesh["primitives"][0]["targets"].as_array_mut().unwrap();
            targets.extend(targets.clone());
            document["animations"] = json!([]);
        });
        names_of(&model)
    };
    fn names_of(model: &DecodedModel) -> Vec<String> {
        names(mesh_at(model, "Face"))
            .into_iter()
            .map(String::from)
            .collect()
    }
    assert_eq!(
        named(json!({"other": 1})),
        ["Shape 1", "Shape 2", "Shape 3", "Shape 4"]
    );
    assert_eq!(
        named(json!({"targetNames":["", " A\n", "A-", 7]})),
        ["Shape 1", "A", "A-", "Shape 4"]
    );
    assert_eq!(
        named(json!({"targetNames":["A", "A", "A (2)", "A"]})),
        ["A", "A (2)", "A (2) (2)", "A (3)"]
    );
    let long = named(json!({"targetNames":["é".repeat(60), "é".repeat(60)]}));
    assert!(long.iter().all(|name| valid_shape_name(name)), "{long:?}");
    assert_ne!(long[0], long[1]);
    assert_eq!(named(json!("text")).len(), 4);
}

#[test]
fn sparse_and_partial_targets_import() {
    let model = face(|document, parts| {
        // Three moves over zeros, and a normal target alone.
        let ids: Vec<u8> = [3_u16, 7, 24]
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect();
        let ids = parts.view(&ids);
        let moves: Vec<u8> = [[0.1_f32, 0.0, 0.0], [0.0, 0.2, 0.0], [0.0, 0.0, 0.3]]
            .as_flattened()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let moves = parts.view(&moves);
        parts.accessors.push(json!({
            "componentType":5126,"count":25,"type":"VEC3",
            "sparse":{
                "count":3,
                "indices":{"bufferView":ids,"componentType":5123},
                "values":{"bufferView":moves}
            }
        }));
        let sparse = parts.accessors.len() - 1;
        let targets = &mut document["meshes"][0]["primitives"][0]["targets"];
        targets[0] = json!({"POSITION":sparse});
        targets[1].as_object_mut().unwrap().remove("POSITION");
    });
    let mesh = mesh_at(&model, "Face");
    let smile = mesh.shape("Smile").unwrap();
    assert_eq!(smile.vertices, [3, 7, 24]);
    assert_eq!(smile.positions[1], [0.0, 0.2, 0.0]);
    assert_eq!(smile.normals, [[0.0; 3]; 3]);
    let blink = mesh.shape("Blink").unwrap();
    assert_eq!(blink.vertices.len(), 5);
    assert_eq!(blink.positions, [[0.0; 3]; 5]);
    assert_eq!(blink.normals, [[0.0, 0.5, -0.5]; 5]);
}

#[test]
fn a_target_that_cannot_be_read_is_left_out_with_its_name() {
    for (bad, reason) in [
        (f32::NAN, "not finite"),
        (f32::INFINITY, "not finite"),
        (1.0e9, "too large"),
    ] {
        let model = face(|document, parts| {
            let rows = parts.vectors(&[[bad, 0.0, 0.0]; 25]);
            document["meshes"][0]["primitives"][0]["targets"][0]["POSITION"] = json!(rows);
        });
        assert_eq!(names(mesh_at(&model, "Face")), ["Blink"]);
        assert!(
            matches!(&model.info.warnings[..], [one] if one.contains("\"Smile\" left out")
                && one.contains(reason)),
            "{:?}",
            model.info.warnings
        );
    }
    let short = face(|document, parts| {
        let rows = parts.vectors(&[[1.0, 0.0, 0.0]; 24]);
        document["meshes"][0]["primitives"][0]["targets"][1]["POSITION"] = json!(rows);
    });
    assert_eq!(names(mesh_at(&short, "Face")), ["Smile"]);
}

#[test]
fn a_mesh_keeps_its_first_64_shapes_and_leaves_out_one_that_moves_nothing() {
    let model = face(|document, parts| {
        let still = parts.vectors(&[[0.0; 3]; 25]);
        let primitive = &mut document["meshes"][0]["primitives"][0];
        let mut many = vec![primitive["targets"][0].clone(); 70];
        many[5] = json!({"POSITION":still});
        primitive["targets"] = json!(many);
        document["meshes"][0]["extras"] = json!({});
        document["animations"] = json!([]);
    });
    let mesh = mesh_at(&model, "Face");
    assert_eq!(mesh.shapes.len(), 63);
    assert!(mesh.shape("Shape 6").is_none());
    assert!(mesh.shape("Shape 64").is_some());
    assert_eq!(
        model.info.warnings,
        [
            "Blend shape \"Shape 6\" left out: it moves nothing.",
            "Mesh \"Face\": kept the first 64 of 70 blend shapes."
        ]
    );
}

#[test]
fn flat_faces_stay_flat_and_every_corner_follows_its_source_vertex() {
    let model = face(|document, _| {
        let primitive = &mut document["meshes"][0]["primitives"][0];
        primitive["attributes"]
            .as_object_mut()
            .unwrap()
            .remove("NORMAL");
        for target in primitive["targets"].as_array_mut().unwrap() {
            target.as_object_mut().unwrap().remove("NORMAL");
        }
    });
    let mesh = mesh_at(&model, "Face");
    assert_eq!(mesh.vertices.len(), 96, "a corner for each index");
    let moved = mesh.shaped_vertices([("Smile", 1.0)]);
    for (rest, now) in mesh.vertices.iter().zip(&moved) {
        let lowest = rest.position[1] == -0.5;
        assert_eq!(now.position[2], if lowest { FACE_MOVE } else { 0.0 });
    }
    for corners in moved.as_chunks::<3>().0 {
        let face = triangle_normal(corners.each_ref().map(|v| v.position)).unwrap();
        for corner in corners {
            for (axis, value) in face.iter().enumerate() {
                assert!((corner.normal[axis] - value).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn vertices_no_triangle_uses_are_dropped_and_shapes_follow_the_rest() {
    let model = face(|document, parts| {
        // Only the top right cell: vertices 18, 19, 23 and 24.
        let bytes: Vec<u8> = [18_u16, 19, 24, 18, 24, 23]
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect();
        let view = parts.view(&bytes);
        parts
            .accessors
            .push(json!({"bufferView":view,"componentType":5123,"count":6,"type":"SCALAR"}));
        document["meshes"][0]["primitives"][0]["indices"] = json!(parts.accessors.len() - 1);
        document["animations"] = json!([]);
    });
    let mesh = mesh_at(&model, "Face");
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(names(mesh), ["Blink"], "the mouth is gone");
    assert_eq!(mesh.shape("Blink").unwrap().vertices, [2, 3]);
}

#[test]
fn an_import_scale_scales_how_far_a_shape_moves() {
    let mut model = face(|_, _| {});
    let before = mesh_at(&model, "Face").clone();
    let clip_before = clip(&model, "Smile");
    glb_catalog::apply_import_scale(&mut model, Some(ImportScale(3.0))).unwrap();
    let mesh = mesh_at(&model, "Face");
    let (now, then) = (&mesh.shapes[0], &before.shapes[0]);
    assert_eq!(now.positions, [[0.0, 0.0, FACE_MOVE * 3.0]; 5]);
    assert_eq!(now.normals, then.normals);
    assert_eq!(clip(&model, "Smile"), clip_before);
}

#[test]
fn a_level_of_detail_carries_the_shapes_of_the_vertices_it_keeps() {
    let mut mesh = simplify_tests_sphere();
    let low: Vec<u32> = (0..mesh.vertices.len() as u32)
        .filter(|&at| mesh.vertices[at as usize].position[1] < 0.0)
        .collect();
    mesh.shapes = vec![MeshShape {
        name: "Chin".into(),
        positions: low
            .iter()
            .map(|&at| mesh.vertices[at as usize].position.map(|v| v * 0.5))
            .collect(),
        normals: vec![[0.0; 3]; low.len()],
        vertices: low,
    }];
    validate_mesh(&mesh).unwrap();
    let level = simplify::simplify(&mesh, simplify::triangle_count(&mesh) / 4);
    validate_mesh(&level).unwrap();
    assert!(simplify::triangle_count(&level) * 3 < simplify::triangle_count(&mesh));
    let chin = level.shape("Chin").unwrap();
    assert_eq!(
        chin.vertices.len(),
        level
            .vertices
            .iter()
            .filter(|v| v.position[1] < 0.0)
            .count()
    );
    for (&at, delta) in chin.vertices.iter().zip(&chin.positions) {
        assert_eq!(
            *delta,
            level.vertices[at as usize].position.map(|v| v * 0.5)
        );
    }

    // Two vertices alike in all but their moves stay two.
    let quad = |spread: f32| {
        let corner = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
        };
        Mesh {
            vertices: vec![
                corner(0.0, 0.0),
                corner(1.0, 0.0),
                corner(1.0, 1.0),
                corner(0.0, 0.0),
                corner(1.0, 1.0),
                corner(0.0, 1.0),
            ],
            indices: vec![0, 1, 2, 3, 4, 5],
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: vec![MeshShape {
                name: "Open".into(),
                vertices: vec![0, 3],
                positions: vec![[0.0; 3], [spread, 0.0, 0.0]],
                normals: vec![[0.0, 0.1, 0.0]; 2],
            }],
            terrain: false,
        }
    };
    assert_eq!(simplify::simplify(&quad(0.0), 8).vertices.len(), 4);
    assert_eq!(simplify::simplify(&quad(0.5), 8).vertices.len(), 5);
}

fn simplify_tests_sphere() -> Mesh {
    let model = decoded(&crate::fixtures::smooth_sphere_glb(16, 24));
    let path = model
        .info
        .nodes
        .iter()
        .find(|(_, node)| node.mesh_id.is_some())
        .unwrap()
        .0
        .clone();
    mesh_at(&model, &path).clone()
}

#[test]
fn clips_keep_weights_by_shape_and_leave_out_the_ones_they_hold_still() {
    let model = face(|_, _| {});
    let smile = &model.info.clips["Smile"];
    assert!(smile.targets.is_empty());
    assert_eq!(smile.shapes, ["Face"]);
    assert_eq!(smile.duration, 2.0);
    assert_eq!(
        clip(&model, "Smile"),
        json!({
            "format":"rot-clip","version":1,"duration":2.0,"tracks":[],
            "shapes":[{
                "node":"Face","names":["Smile"],"interpolation":"linear",
                "times":[0.0,1.0,2.0],"values":[[0.0],[1.0],[1.0]]
            }]
        })
    );
    // Nod moves the node and holds both shapes at 0, so it writes neither,
    // and its payload is what a clip without weights always was.
    let nod = clip(&model, "Nod");
    assert!(model.info.clips["Nod"].shapes.is_empty());
    assert!(nod.get("shapes").is_none());
    assert_eq!(nod["tracks"].as_array().unwrap().len(), 1);
}

#[test]
fn step_cubic_and_whole_number_weights_import_and_a_clip_of_nothing_else_keeps_all() {
    let model = face(|document, parts| {
        let times = parts.floats("SCALAR", 1, &[0.0, 1.0]);
        let step = parts.floats("SCALAR", 1, &[0.0, 0.25, 1.0, 0.5]);
        // In-tangents, values and out-tangents of two shapes at two keys.
        let cubic = parts.floats(
            "SCALAR",
            1,
            &[9.0, 9.0, 0.0, 0.5, 9.0, 9.0, 9.0, 9.0, 1.5, 0.75, 9.0, 9.0],
        );
        let bytes = parts.view(&[0, 255, 51, 102]);
        parts.accessors.push(json!({
            "bufferView":bytes,"componentType":5121,"normalized":true,"count":4,"type":"SCALAR"
        }));
        let whole = parts.accessors.len() - 1;
        let still = parts.floats("SCALAR", 1, &[0.0; 4]);
        let animation = |name: &str, output: usize, mode: &str| {
            json!({
                "name":name,
                "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}],
                "samplers":[{"input":times,"output":output,"interpolation":mode}]
            })
        };
        document["animations"] = json!([
            animation("Step", step, "STEP"),
            animation("Cubic", cubic, "CUBICSPLINE"),
            animation("Whole", whole, "LINEAR"),
            animation("Rest", still, "LINEAR"),
        ]);
    });
    let values = |name: &str| clip(&model, name)["shapes"][0]["values"].clone();
    assert_eq!(clip(&model, "Step")["shapes"][0]["interpolation"], "step");
    assert_eq!(values("Step"), json!([[0.0, 0.25], [1.0, 0.5]]));
    assert_eq!(values("Cubic"), json!([[0.0, 0.5], [1.0, 0.75]]));
    assert_eq!(values("Whole")[0], json!([0.0, 1.0]));
    assert_eq!(values("Rest"), json!([[0.0, 0.0], [0.0, 0.0]]));
    assert_eq!(
        model.info.warnings,
        [
            "Animation \"Cubic\": blend shape weights limited to 0 to 1.",
            "Animation \"Cubic\": cubic spline interpolation imported as linear keys."
        ]
    );
}

#[test]
fn a_node_starts_with_its_own_weights_or_its_meshs() {
    let weights = |mesh: Option<Value>, node: Option<Value>| {
        face(|document, _| {
            if let Some(mesh) = mesh {
                document["meshes"][0]["weights"] = mesh;
            }
            if let Some(node) = node {
                document["nodes"][0]["weights"] = node;
            }
        })
    };
    let of = |model: &DecodedModel| model.info.nodes["Face"].shape_weights.clone();
    assert!(of(&weights(None, None)).is_empty());
    let mesh = weights(Some(json!([0.5, 0.0])), None);
    assert_eq!(of(&mesh), BTreeMap::from([("Smile".into(), 0.5)]));
    // Nod holds the smile at 0 where the node starts with it at a half.
    assert_eq!(clip(&mesh, "Nod")["shapes"][0]["names"], json!(["Smile"]));
    let node = weights(Some(json!([0.5, 0.0])), Some(json!([0.0, 4.0])));
    assert_eq!(of(&node), BTreeMap::from([("Blink".into(), 1.0)]));
}

#[test]
fn each_surface_of_a_split_mesh_keeps_the_shapes_that_move_it() {
    let model = face(|document, _| {
        document["materials"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"Teeth"}));
        document["meshes"][0]["weights"] = json!([0.5, 0.0]);
        let primitives = document["meshes"][0]["primitives"].as_array_mut().unwrap();
        let mut teeth = primitives[0].clone();
        teeth["material"] = json!(1);
        // The lids do not move the teeth.
        teeth["targets"][1] = json!({});
        primitives.push(teeth);
    });
    assert_eq!(names(mesh_at(&model, "Face/ /Skin/1")), ["Smile", "Blink"]);
    assert_eq!(names(mesh_at(&model, "Face/ /Teeth/1")), ["Smile"]);
    for path in ["Face", "Face/ /Skin/1", "Face/ /Teeth/1"] {
        assert_eq!(model.info.nodes[path].shape_weights["Smile"], 0.5);
    }
    assert_eq!(model.info.clips["Blink"].shapes, ["Face"]);
    assert_eq!(model.info.warnings, Vec::<String>::new());
}

#[test]
fn a_model_accepted_before_shapes_opens_unchanged_and_upgrades_on_reimport() {
    let root = tempfile::tempdir().unwrap();
    let bytes = face_glb(true, |_, _| {});
    fs::write(root.path().join("face.glb"), &bytes).unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    let old = glb::decode_accepted(
        "face",
        "face.glb",
        &bytes,
        ImportFeatures {
            blend_shapes: false,
            ..ImportFeatures::CURRENT
        },
    )
    .unwrap();
    let previous = old.info.clone();
    assert!(previous.omitted_blend_shapes());
    assert_eq!(previous.clips.keys().collect::<Vec<_>>(), ["Nod"]);
    glb_catalog::publish_for_test(&mut store, bytes, old);
    drop(store);

    let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    assert_eq!(store.model("face"), Some(&previous));
    assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
    let id = previous.nodes["Rig/Face"].mesh_id.clone().unwrap();
    assert!(store.mesh(&id).unwrap().shapes.is_empty());
    // The same file again reads the shapes, and the clips that play them.
    let model = store.refresh_glb_at(store.revision(), "face").unwrap();
    assert!(!model.omitted_blend_shapes());
    assert_eq!(
        model.clips.keys().collect::<Vec<_>>(),
        ["Blink", "Nod", "Smile"]
    );
    assert_eq!(names(store.mesh(&id).unwrap()), ["Smile", "Blink"]);
    drop(store);
    let store = AssetStore::open(root.path()).unwrap();
    assert_eq!(store.model("face"), Some(&model));
    assert_eq!(names(store.mesh(&id).unwrap()), ["Smile", "Blink"]);
}

#[test]
fn a_refresh_may_reorder_add_and_remove_shapes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("face.glb");
    fs::write(&path, face_glb(false, |_, _| {})).unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    store.import_glb_at(0, "face", "face.glb").unwrap();
    let edited = face_glb(false, |document, _| {
        let mesh = &mut document["meshes"][0];
        mesh["extras"]["targetNames"] = json!(["Blink", "Frown", "Smile"]);
        let targets = mesh["primitives"][0]["targets"].as_array_mut().unwrap();
        targets.swap(0, 1);
        targets.insert(1, targets[0].clone());
        // Three weights a key now.
        document["animations"] = json!([]);
    });
    fs::write(&path, edited).unwrap();
    // Losing clips is a change of structure; losing shapes is not.
    assert!(store.refresh_glb_at(1, "face").is_err());
    let edited = face_glb(false, |document, _| {
        let mesh = &mut document["meshes"][0];
        mesh["extras"]["targetNames"] = json!(["Frown", "Smile"]);
    });
    fs::write(&path, edited).unwrap();
    let model = store.refresh_glb_at(1, "face").unwrap();
    let id = model.nodes["Face"].mesh_id.as_ref().unwrap();
    assert_eq!(names(store.mesh(id).unwrap()), ["Frown", "Smile"]);
}

#[test]
fn a_retargeted_copy_leaves_face_clips_out() {
    let model = face(|_, _| {});
    let payload = &model.clips[&model.info.clips["Smile"].id];
    let file: glb::ClipFile = serde_json::from_slice(payload).unwrap();
    assert!(file.tracks.is_empty());
}
