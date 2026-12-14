//! FBX reader tests. Files are written here by a small writer, so each test
//! states exactly the records it reads.
use super::super::{glb, AssetError, AssetStore, Mesh, ModelInfo, Payload};
use super::container::{self, Node, Property};
use glam::{DQuat, DVec3, EulerRot};
use std::io::Write;

mod animation;
mod skinning;

// ---------------------------------------------------------------- writer

fn encode_array<T: Copy>(
    out: &mut Vec<u8>,
    code: u8,
    values: &[T],
    bytes: impl Fn(T) -> Vec<u8>,
    compress: bool,
) {
    out.push(code);
    let raw: Vec<u8> = values.iter().flat_map(|&v| bytes(v)).collect();
    out.extend((values.len() as u32).to_le_bytes());
    if compress {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&raw).unwrap();
        let packed = encoder.finish().unwrap();
        out.extend(1_u32.to_le_bytes());
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend(packed);
    } else {
        out.extend(0_u32.to_le_bytes());
        out.extend((raw.len() as u32).to_le_bytes());
        out.extend(raw);
    }
}

fn encode_property(out: &mut Vec<u8>, property: &Property, compress: bool) {
    match property {
        Property::Bool(v) => out.extend([b'C', u8::from(*v)]),
        Property::I16(v) => {
            out.push(b'Y');
            out.extend(v.to_le_bytes());
        }
        Property::I32(v) => {
            out.push(b'I');
            out.extend(v.to_le_bytes());
        }
        Property::I64(v) => {
            out.push(b'L');
            out.extend(v.to_le_bytes());
        }
        Property::F32(v) => {
            out.push(b'F');
            out.extend(v.to_le_bytes());
        }
        Property::F64(v) => {
            out.push(b'D');
            out.extend(v.to_le_bytes());
        }
        Property::Str(v) | Property::Raw(v) => {
            out.push(if matches!(property, Property::Str(_)) {
                b'S'
            } else {
                b'R'
            });
            out.extend((v.len() as u32).to_le_bytes());
            out.extend(v);
        }
        Property::F32s(v) => encode_array(out, b'f', v, |x| x.to_le_bytes().to_vec(), compress),
        Property::F64s(v) => encode_array(out, b'd', v, |x| x.to_le_bytes().to_vec(), compress),
        Property::I32s(v) => encode_array(out, b'i', v, |x| x.to_le_bytes().to_vec(), compress),
        Property::I64s(v) => encode_array(out, b'l', v, |x| x.to_le_bytes().to_vec(), compress),
        Property::Bools(v) => encode_array(out, b'b', v, |x| vec![u8::from(x)], compress),
    }
}

fn encode_node(out: &mut Vec<u8>, node: &Node, wide: bool, compress: bool) {
    let field = |out: &mut Vec<u8>, value: usize| {
        if wide {
            out.extend((value as u64).to_le_bytes());
        } else {
            out.extend((value as u32).to_le_bytes());
        }
    };
    let mut properties = Vec::new();
    for property in &node.properties {
        encode_property(&mut properties, property, compress);
    }
    let start = out.len();
    field(out, 0);
    field(out, node.properties.len());
    field(out, properties.len());
    out.push(node.name.len() as u8);
    out.extend(node.name.as_bytes());
    out.extend(properties);
    for child in &node.children {
        encode_node(out, child, wide, compress);
    }
    if !node.children.is_empty() || node.properties.is_empty() {
        out.extend(vec![0; if wide { 25 } else { 13 }]);
    }
    let end = out.len();
    if wide {
        out[start..start + 8].copy_from_slice(&(end as u64).to_le_bytes());
    } else {
        out[start..start + 4].copy_from_slice(&(end as u32).to_le_bytes());
    }
}

fn write_fbx(nodes: &[Node], version: u32, compress: bool) -> Vec<u8> {
    let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    out.extend(version.to_le_bytes());
    let wide = version >= 7500;
    for node in nodes {
        encode_node(&mut out, node, wide, compress);
    }
    out.extend(vec![0; if wide { 25 } else { 13 }]);
    // Footer bytes the reader ignores.
    out.extend([0xfa, 0xbc, 0xab, 0x09, 0xd0, 0xc8, 0xd4, 0x66]);
    out
}

fn n(name: &str, properties: Vec<Property>, children: Vec<Node>) -> Node {
    Node {
        name: name.into(),
        properties,
        children,
    }
}

fn s(text: &str) -> Property {
    Property::Str(text.as_bytes().to_vec())
}

fn class_name(name: &str, class: &str) -> Property {
    Property::Str(format!("{name}\0\x01{class}").into_bytes())
}

fn p(name: &str, kind: &str, values: Vec<Property>) -> Node {
    let mut properties = vec![s(name), s(kind), s(""), s("A")];
    properties.extend(values);
    n("P", properties, vec![])
}

fn p3(name: &str, v: [f64; 3]) -> Node {
    p(name, "Vector3D", v.map(Property::F64).to_vec())
}

fn p1(name: &str, v: f64) -> Node {
    p(name, "Number", vec![Property::F64(v)])
}

fn pi(name: &str, v: i32) -> Node {
    p(name, "enum", vec![Property::I32(v)])
}

fn props(list: Vec<Node>) -> Node {
    n("Properties70", vec![], list)
}

fn text_child(name: &str, value: &str) -> Node {
    n(name, vec![s(value)], vec![])
}

fn connect(child: i64, parent: i64) -> Node {
    n(
        "C",
        vec![s("OO"), Property::I64(child), Property::I64(parent)],
        vec![],
    )
}

fn connect_property(child: i64, parent: i64, property: &str) -> Node {
    n(
        "C",
        vec![
            s("OP"),
            Property::I64(child),
            Property::I64(parent),
            s(property),
        ],
        vec![],
    )
}

fn global_settings(list: Vec<Node>) -> Node {
    n(
        "GlobalSettings",
        vec![],
        vec![n("Version", vec![Property::I32(1000)], vec![]), props(list)],
    )
}

fn y_up_metres() -> Node {
    global_settings(vec![p1("UnitScaleFactor", 100.0)])
}

fn model(id: i64, name: &str, class: &str, list: Vec<Node>) -> Node {
    n(
        "Model",
        vec![Property::I64(id), class_name(name, "Model"), s(class)],
        vec![n("Version", vec![Property::I32(232)], vec![]), props(list)],
    )
}

fn layer(kind: &str, mapping: &str, reference: &str, data: Vec<Node>) -> Node {
    let mut children = vec![
        n("Version", vec![Property::I32(101)], vec![]),
        text_child("MappingInformationType", mapping),
        text_child("ReferenceInformationType", reference),
    ];
    children.extend(data);
    n(kind, vec![Property::I32(0)], children)
}

fn array_f64(name: &str, values: &[f64]) -> Node {
    n(name, vec![Property::F64s(values.to_vec())], vec![])
}

fn array_i32(name: &str, values: &[i32]) -> Node {
    n(name, vec![Property::I32s(values.to_vec())], vec![])
}

fn geometry(id: i64, name: &str, vertices: &[f64], polygons: &[i32], layers: Vec<Node>) -> Node {
    let mut children = vec![
        array_f64("Vertices", vertices),
        array_i32("PolygonVertexIndex", polygons),
    ];
    children.extend(layers);
    n(
        "Geometry",
        vec![Property::I64(id), class_name(name, "Geometry"), s("Mesh")],
        children,
    )
}

fn material(id: i64, name: &str, shading: &str, list: Vec<Node>) -> Node {
    n(
        "Material",
        vec![Property::I64(id), class_name(name, "Material"), s("")],
        vec![text_child("ShadingModel", shading), props(list)],
    )
}

/// A file from top-level parts: settings, objects and connections.
fn file(settings: Node, objects: Vec<Node>, connections: Vec<Node>) -> Vec<u8> {
    write_fbx(
        &[
            n(
                "FBXHeaderExtension",
                vec![],
                vec![n("FBXVersion", vec![Property::I32(7400)], vec![])],
            ),
            settings,
            n("Objects", vec![], objects),
            n("Connections", vec![], connections),
        ],
        7400,
        true,
    )
}

/// One triangle in the XY plane facing +Z.
const TRIANGLE: [f64; 9] = [0., 0., 0., 1., 0., 0., 0., 1., 0.];

fn triangle_file(settings: Node, model_props: Vec<Node>) -> Vec<u8> {
    file(
        settings,
        vec![
            geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
            model(1, "Tri", "Mesh", model_props),
        ],
        vec![connect(1, 0), connect(10, 1)],
    )
}

// ------------------------------------------------------------- decoding

fn no_files(name: &str) -> Result<Vec<u8>, AssetError> {
    Err(super::error(format!("no file {name}")))
}

fn convert(bytes: &[u8]) -> Result<Vec<u8>, AssetError> {
    super::convert(bytes, &no_files)
}

fn decode(bytes: &[u8]) -> glb::DecodedModel {
    let glb = convert(bytes).unwrap();
    glb::decode("fbx-test", "Assets/test.fbx", &glb).unwrap()
}

fn mesh<'a>(decoded: &'a glb::DecodedModel, path: &str) -> &'a Mesh {
    let id = decoded.info.nodes[path].mesh_id.as_ref().unwrap();
    match &decoded.resources[id].payload {
        Payload::Mesh(mesh) => mesh,
        _ => panic!("not a mesh"),
    }
}

/// World pose of a node path, composed like the engine's placement.
fn world(info: &ModelInfo, path: &str) -> (DVec3, DQuat, DVec3) {
    let node = &info.nodes[path];
    let [x, y, z] = node.rotation.map(f64::from);
    let local = (
        DVec3::from_array(node.translation.map(f64::from)),
        DQuat::from_euler(EulerRot::ZYX, z, y, x),
        DVec3::from_array(node.scale.map(f64::from)),
    );
    match &node.parent {
        None => local,
        Some(parent) => {
            let (t, r, s) = world(info, parent);
            (t + r * (s * local.0), r * local.1, s * local.2)
        }
    }
}

fn world_points(decoded: &glb::DecodedModel, path: &str) -> Vec<DVec3> {
    let (t, r, s) = world(&decoded.info, path);
    mesh(decoded, path)
        .vertices
        .iter()
        .map(|v| t + r * (s * DVec3::from_array(v.position.map(f64::from))))
        .collect()
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).abs().max_element() < 1e-5
}

fn assert_has(points: &[DVec3], expected: DVec3) {
    assert!(
        points.iter().any(|p| close(*p, expected)),
        "{expected:?} not in {points:?}"
    );
}

// ------------------------------------------------------------ container

fn every_property() -> Node {
    n(
        "Every",
        vec![
            Property::Bool(true),
            Property::I16(-7),
            Property::I32(-70_000),
            Property::I64(1 << 40),
            Property::F32(1.5),
            Property::F64(-2.25),
            s("text\0\x01Model"),
            Property::Raw(vec![0, 1, 2, 255]),
            Property::F32s(vec![1.0, -2.0]),
            Property::F64s(vec![3.0, 4.5, -6.0]),
            Property::I32s(vec![1, -2, 3]),
            Property::I64s(vec![i64::MIN, 0, i64::MAX]),
            Property::Bools(vec![true, false, true]),
            Property::F64s(vec![]),
        ],
        vec![
            n("Leaf", vec![], vec![]),
            n("Inner", vec![Property::I32(1)], vec![]),
        ],
    )
}

#[test]
fn container_reads_every_property_type_in_both_widths_and_encodings() {
    let tree = vec![every_property(), n("Second", vec![s("x")], vec![])];
    for version in [7100, 7400, 7500, 7700] {
        for compress in [false, true] {
            let bytes = write_fbx(&tree, version, compress);
            let document = container::parse(&bytes).unwrap();
            assert_eq!(
                document.nodes, tree,
                "version {version} compress {compress}"
            );
        }
    }
}

#[test]
fn container_refuses_text_old_and_new_versions_by_name() {
    let text = b"; FBX 7.4.0 project file\nFBXHeaderExtension:  {\n}";
    let failure = container::parse(text).unwrap_err().to_string();
    assert!(failure.contains("text (ASCII) FBX"), "{failure}");
    for (version, expected) in [(6100, "predates 7000"), (7800, "newer than 7700")] {
        let bytes = write_fbx(&[every_property()], version, false);
        let failure = container::parse(&bytes).unwrap_err().to_string();
        assert!(failure.contains(expected), "{failure}");
    }
    let failure = container::parse(b"PK\x03\x04 not an fbx")
        .unwrap_err()
        .to_string();
    assert!(failure.contains("not a binary FBX"), "{failure}");
}

#[test]
fn container_refuses_lengths_beyond_the_file_or_limits() {
    let mut bytes = write_fbx(
        &[n("Big", vec![Property::F64s(vec![1.0; 4])], vec![])],
        7400,
        false,
    );
    // The array count sits after the 13-byte header, "Big" and the type code.
    let count = 27 + 13 + 3 + 1;
    bytes[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let failure = container::parse(&bytes).unwrap_err().to_string();
    assert!(failure.contains("128 MiB"), "{failure}");
    let mut deep = n("Leaf", vec![Property::I32(0)], vec![]);
    for _ in 0..70 {
        deep = n("Nest", vec![], vec![deep]);
    }
    let failure = container::parse(&write_fbx(&[deep], 7400, false))
        .unwrap_err()
        .to_string();
    assert!(failure.contains("deeper than 64"), "{failure}");
}

fn decode_any(bytes: &[u8]) {
    if let Ok(glb) = convert(bytes) {
        let _ = glb::decode("fuzz", "Assets/fuzz.fbx", &glb);
    }
}

/// Every truncation fails; flipped bytes fail or import; nothing panics.
/// `stride` and `masks` thin out the flips for larger files.
fn damaged_inputs_never_panic(bytes: &[u8], stride: usize, masks: &[u8]) {
    // Prefixes fail until the records end; the footer after them is ignored.
    let first_ok = (0..=bytes.len())
        .find(|&end| convert(&bytes[..end]).is_ok())
        .unwrap();
    assert!(bytes.len() - first_ok <= 200, "prefix {first_ok} imported");
    assert!((first_ok..bytes.len()).all(|end| convert(&bytes[..end]).is_ok()));
    let mut copy = bytes.to_vec();
    for index in (0..copy.len()).step_by(stride) {
        for &mask in masks {
            copy[index] ^= mask;
            decode_any(&copy);
            copy[index] ^= mask;
        }
    }
}

#[test]
fn truncated_and_byte_flipped_written_files_never_panic() {
    let bytes = cube_file(vec![], true);
    assert!(convert(&bytes).is_ok());
    damaged_inputs_never_panic(&bytes, 1, &[0xff, 0x01, 0x80]);
    let uncompressed = write_fbx(&container::parse(&bytes).unwrap().nodes, 7500, false);
    assert!(convert(&uncompressed).is_ok());
    damaged_inputs_never_panic(&uncompressed, 1, &[0xff, 0x01, 0x80]);
}

#[test]
fn truncated_and_byte_flipped_blender_files_never_panic() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/fbx/textured_cube.fbx"
    );
    let bytes = std::fs::read(path).unwrap();
    assert!(convert(&bytes).is_ok());
    // Every fourth byte flips, which keeps the debug run near ten seconds;
    // the written-file test flips every byte with three masks.
    damaged_inputs_never_panic(&bytes, 4, &[0xff]);
}

// ---------------------------------------------------------------- scene

/// A unit cube of six quads, each with its own normal (by polygon).
fn cube_file(extra_layers: Vec<Node>, with_normals: bool) -> Vec<u8> {
    sized_cube_file(extra_layers, with_normals, 1.0)
}

fn sized_cube_file(extra_layers: Vec<Node>, with_normals: bool, size: f64) -> Vec<u8> {
    let vertices: Vec<f64> = (0..8)
        .flat_map(|i| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64])
        .map(|v| v * size)
        .collect();
    let quads: [[i32; 4]; 6] = [
        [0, 2, 3, 1], // -Z
        [4, 5, 7, 6], // +Z
        [0, 1, 5, 4], // -Y
        [2, 6, 7, 3], // +Y
        [0, 4, 6, 2], // -X
        [1, 3, 7, 5], // +X
    ];
    let polygons: Vec<i32> = quads
        .iter()
        .flat_map(|q| [q[0], q[1], q[2], !q[3]])
        .collect();
    let mut layers = Vec::new();
    if with_normals {
        layers.push(layer(
            "LayerElementNormal",
            "ByPolygon",
            "Direct",
            vec![array_f64(
                "Normals",
                &[
                    0., 0., -1., 0., 0., 1., 0., -1., 0., 0., 1., 0., -1., 0., 0., 1., 0., 0.,
                ],
            )],
        ));
    }
    layers.extend(extra_layers);
    file(
        y_up_metres(),
        vec![
            geometry(10, "Box", &vertices, &polygons, layers),
            model(1, "Box", "Mesh", vec![]),
        ],
        vec![connect(1, 0), connect(10, 1)],
    )
}

#[test]
fn cube_quads_triangulate_and_weld_by_corner_attributes() {
    let decoded = decode(&cube_file(vec![], true));
    let cube = mesh(&decoded, "Box");
    assert_eq!(cube.indices.len(), 36);
    // Each face has its own normal, so corners weld per face only.
    assert_eq!(cube.vertices.len(), 24);
    for triangle in cube.indices.chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|i| {
            DVec3::from_array(cube.vertices[triangle[i] as usize].position.map(f64::from))
        });
        let facing = (b - a).cross(c - a).normalize();
        let normal = DVec3::from_array(cube.vertices[triangle[0] as usize].normal.map(f64::from));
        assert!(facing.dot(normal) > 0.99, "winding disagrees with normal");
    }
    // Without normals the faces are flat, which welds the same way.
    let decoded = decode(&cube_file(vec![], false));
    let flat = mesh(&decoded, "Box");
    assert_eq!(flat.vertices.len(), 24);
    assert_eq!(flat.vertices, cube.vertices);
}

#[test]
fn normal_mapping_modes_and_references_agree() {
    let up = [0., 0., 1.];
    let cases = [
        layer(
            "LayerElementNormal",
            "ByPolygonVertex",
            "IndexToDirect",
            vec![
                array_f64("Normals", &up),
                array_i32("NormalsIndex", &[0, 0, 0]),
            ],
        ),
        layer(
            "LayerElementNormal",
            "ByVertice",
            "Direct",
            vec![array_f64("Normals", &[up, up, up].concat())],
        ),
        layer(
            "LayerElementNormal",
            "ByPolygon",
            "Direct",
            vec![array_f64("Normals", &up)],
        ),
        layer(
            "LayerElementNormal",
            "AllSame",
            "Direct",
            vec![array_f64("Normals", &up)],
        ),
    ];
    for case in cases {
        let bytes = file(
            y_up_metres(),
            vec![
                geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![case]),
                model(1, "Tri", "Mesh", vec![]),
            ],
            vec![connect(1, 0), connect(10, 1)],
        );
        let decoded = decode(&bytes);
        let tri = mesh(&decoded, "Tri");
        assert_eq!(tri.vertices.len(), 3);
        assert!(tri.vertices.iter().all(|v| v.normal == [0., 0., 1.]));
    }
    let broken = layer(
        "LayerElementNormal",
        "ByPolygonVertex",
        "IndexToDirect",
        vec![
            array_f64("Normals", &up),
            array_i32("NormalsIndex", &[0, 5, 0]),
        ],
    );
    let bytes = file(
        y_up_metres(),
        vec![
            geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![broken]),
            model(1, "Tri", "Mesh", vec![]),
        ],
        vec![connect(1, 0), connect(10, 1)],
    );
    let failure = convert(&bytes).unwrap_err().to_string();
    assert!(
        failure.contains("\"Tri\": normal layer refers to a missing entry"),
        "{failure}"
    );
}

#[test]
fn uvs_and_vertex_colours_follow_their_layers() {
    let uv = layer(
        "LayerElementUV",
        "ByPolygonVertex",
        "IndexToDirect",
        vec![
            array_f64("UV", &[0., 0., 1., 0., 0., 1.]),
            array_i32("UVIndex", &[0, 1, 2]),
        ],
    );
    let mut second_uv = uv.clone();
    second_uv.properties = vec![Property::I32(1)];
    let colour = layer(
        "LayerElementColor",
        "ByVertice",
        "Direct",
        vec![array_f64(
            "Colors",
            &[1., 0., 0., 1., 0., 1., 0., 1., 0.5, 0.5, 0.5, 0.25],
        )],
    );
    let bytes = file(
        y_up_metres(),
        vec![
            geometry(
                10,
                "Tri",
                &TRIANGLE,
                &[0, 1, !2],
                vec![uv, second_uv, colour],
            ),
            model(1, "Tri", "Mesh", vec![]),
        ],
        vec![connect(1, 0), connect(10, 1)],
    );
    let decoded = decode(&bytes);
    let tri = mesh(&decoded, "Tri");
    let uvs = tri.texcoords.as_ref().unwrap();
    for (vertex, uv) in tri.vertices.iter().zip(uvs) {
        // Mesh UVs use the OBJ convention, the same as FBX.
        assert_eq!([vertex.position[0], vertex.position[1]], *uv);
    }
    let colours = tri.colors.as_ref().unwrap();
    let grey = tri
        .vertices
        .iter()
        .position(|v| v.position == [0., 1., 0.])
        .unwrap();
    // sRGB 0.5 is linear 0.214.
    let expected = (0.214_f64 * 65535.).round();
    assert!((f64::from(colours[grey][0]) - expected).abs() < 70.);
    assert!(decoded
        .info
        .warnings
        .iter()
        .any(|w| w == "Mesh \"Tri\": only the first of 2 UV sets imported."));
}

#[test]
fn concave_polygons_ear_clip_and_split_by_material() {
    // An L shape (concave at corner 3), then a square on material slot 1.
    let vertices = [
        0., 0., 0., 2., 0., 0., 2., 1., 0., 1., 1., 0., 1., 2., 0., 0., 2., 0., //
        3., 0., 0., 4., 0., 0., 4., 1., 0., 3., 1., 0.,
    ];
    let polygons = [0, 1, 2, 3, 4, !5, 6, 7, 8, !9];
    let materials = layer(
        "LayerElementMaterial",
        "ByPolygon",
        "IndexToDirect",
        vec![array_i32("Materials", &[0, 1])],
    );
    let bytes = file(
        y_up_metres(),
        vec![
            geometry(10, "Panel", &vertices, &polygons, vec![materials]),
            model(1, "Panel", "Mesh", vec![]),
            material(
                20,
                "Left",
                "Lambert",
                vec![p3("DiffuseColor", [1., 0., 0.])],
            ),
            material(21, "Right", "Phong", vec![p3("DiffuseColor", [0., 0., 1.])]),
        ],
        vec![
            connect(1, 0),
            connect(10, 1),
            connect(20, 1),
            connect(21, 1),
        ],
    );
    let decoded = decode(&bytes);
    let left = mesh(&decoded, "Panel/ /Left/1");
    let right = mesh(&decoded, "Panel/ /Right/1");
    assert_eq!(left.indices.len(), 12);
    assert_eq!(right.indices.len(), 6);
    let area: f64 = left
        .indices
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [0, 1, 2]
                .map(|i| DVec3::from_array(left.vertices[t[i] as usize].position.map(f64::from)));
            let doubled = (b - a).cross(c - a);
            assert!(doubled.z > 0., "triangle flipped or empty");
            doubled.z / 2.
        })
        .sum();
    assert!((area - 3.0).abs() < 1e-9, "L area {area}");
    assert_eq!(decoded.info.materials["Left"].roughness, 1.0);
    assert_eq!(
        decoded.info.materials["Left"].base_color_factor,
        [1., 0., 0.]
    );
    assert_eq!(
        decoded.info.materials["Right"].base_color_factor,
        [0., 0., 1.]
    );
}

#[test]
fn z_up_centimetre_and_left_handed_axes_convert() {
    let z_up_cm = global_settings(vec![
        pi("UpAxis", 2),
        pi("FrontAxis", 1),
        pi("FrontAxisSign", -1),
        p1("UnitScaleFactor", 1.0),
    ]);
    let decoded = decode(&triangle_file(
        z_up_cm,
        vec![p3("Lcl Translation", [100., 200., 300.])],
    ));
    let points = world_points(&decoded, "Tri");
    // File (x, y, z) in centimetres is Rot (x, z, -y) in metres.
    assert_has(&points, DVec3::new(1., 3., -2.));
    assert_has(&points, DVec3::new(1.01, 3., -2.));
    assert_has(&points, DVec3::new(1., 3., -2.01));
    let tri = mesh(&decoded, "Tri");
    // The axis change is a rotation on the root; the mesh keeps file axes.
    let (_, rotation, _) = world(&decoded.info, "Tri");
    assert!(tri.vertices.iter().all(|v| close(
        rotation * DVec3::from_array(v.normal.map(f64::from)),
        DVec3::Y
    )));
    assert!(tri
        .vertices
        .iter()
        .all(|v| close(DVec3::from_array(v.normal.map(f64::from)), DVec3::Z)));

    // Right axis pointing -X: a mirrored file. Winding must flip with it.
    let mirrored = global_settings(vec![pi("CoordAxisSign", -1), p1("UnitScaleFactor", 100.)]);
    let decoded = decode(&triangle_file(mirrored, vec![]));
    let tri = mesh(&decoded, "Tri");
    let [a, b, c] = [0, 1, 2].map(|i| {
        DVec3::from_array(
            tri.vertices[tri.indices[i] as usize]
                .position
                .map(f64::from),
        )
    });
    let facing = (b - a).cross(c - a);
    assert!(facing.z > 0., "mirrored winding not flipped: {facing:?}");
    assert_has(&world_points(&decoded, "Tri"), DVec3::new(-1., 0., 0.));
}

#[test]
fn blender_style_root_scale_moves_units_onto_the_root() {
    // Blender centimetre files scale root objects by 100.
    let cm = global_settings(vec![p1("UnitScaleFactor", 1.0)]);
    let decoded = decode(&triangle_file(
        cm,
        vec![
            p3("Lcl Translation", [100., 0., 0.]),
            p3("Lcl Scaling", [100., 100., 100.]),
        ],
    ));
    assert_eq!(decoded.info.nodes["Tri"].scale, [1., 1., 1.]);
    let points = world_points(&decoded, "Tri");
    assert_has(&points, DVec3::new(2., 0., 0.));
    // Without the root scale the units bake into the vertices.
    let cm = global_settings(vec![p1("UnitScaleFactor", 1.0)]);
    let decoded = decode(&triangle_file(cm, vec![]));
    assert_eq!(decoded.info.nodes["Tri"].scale, [1., 1., 1.]);
    assert_has(&world_points(&decoded, "Tri"), DVec3::new(0.01, 0., 0.));
}

#[test]
fn pivots_offsets_pre_post_rotation_and_geometric_transforms() {
    // Rotating 90 degrees about Z around pivot (1, 0, 0) keeps that point.
    let decoded = decode(&triangle_file(
        y_up_metres(),
        vec![
            p3("Lcl Rotation", [0., 0., 90.]),
            p3("RotationPivot", [1., 0., 0.]),
        ],
    ));
    let points = world_points(&decoded, "Tri");
    assert_has(&points, DVec3::new(1., 0., 0.));
    assert_has(&points, DVec3::new(1., -1., 0.));
    assert_has(&points, DVec3::new(0., -1., 0.));

    // Scaling about pivot (0, 1, 0), plus offsets, pre and post rotation.
    let decoded = decode(&triangle_file(
        y_up_metres(),
        vec![
            p3("Lcl Scaling", [2., 2., 2.]),
            p3("ScalingPivot", [0., 1., 0.]),
            p3("ScalingOffset", [0., 0., 1.]),
            p3("RotationOffset", [5., 0., 0.]),
            p3("PreRotation", [0., 0., 90.]),
            p3("PostRotation", [0., 0., 90.]),
        ],
    ));
    let points = world_points(&decoded, "Tri");
    // S about the pivot: (0,0,0) -> (0,-1,0), (1,0,0) -> (2,-1,0), (0,1,0) -> (0,1,0).
    // Then +ScalingOffset z, Rpost^-1 (-90 Z) then Rpre (+90 Z) cancel, +RotationOffset.
    assert_has(&points, DVec3::new(5., -1., 1.));
    assert_has(&points, DVec3::new(7., -1., 1.));
    assert_has(&points, DVec3::new(5., 1., 1.));

    // Geometric transforms move the mesh only, not children.
    let bytes = file(
        y_up_metres(),
        vec![
            geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
            model(
                1,
                "Tri",
                "Mesh",
                vec![
                    p3("GeometricTranslation", [0., 0., 3.]),
                    p3("GeometricScaling", [2., 2., 2.]),
                ],
            ),
            geometry(11, "Child", &TRIANGLE, &[0, 1, !2], vec![]),
            model(
                2,
                "Child",
                "Mesh",
                vec![p3("Lcl Translation", [0., 5., 0.])],
            ),
        ],
        vec![connect(1, 0), connect(10, 1), connect(2, 1), connect(11, 2)],
    );
    let decoded = decode(&bytes);
    let points = world_points(&decoded, "Tri");
    assert_has(&points, DVec3::new(2., 0., 3.));
    assert_has(&world_points(&decoded, "Tri/Child"), DVec3::new(1., 5., 0.));
}

#[test]
fn rotation_orders_compose_with_the_first_axis_applied_first() {
    // ZYX order (5): Z is applied last. X 90 then Z 90 takes +Y to +X... check
    // against glam's intrinsic XYZ, which is the same as extrinsic ZYX.
    let decoded = decode(&triangle_file(
        y_up_metres(),
        vec![p3("Lcl Rotation", [90., 0., 90.]), pi("RotationOrder", 5)],
    ));
    let expected = DQuat::from_euler(
        EulerRot::XYZ,
        std::f64::consts::FRAC_PI_2,
        0.,
        std::f64::consts::FRAC_PI_2,
    );
    let points = world_points(&decoded, "Tri");
    assert_has(&points, expected * DVec3::X);
    assert_has(&points, expected * DVec3::Y);
    // Default XYZ: X first, so +Y goes to +Z, then Z 90 keeps +Z.
    let decoded = decode(&triangle_file(
        y_up_metres(),
        vec![p3("Lcl Rotation", [90., 0., 90.])],
    ));
    let points = world_points(&decoded, "Tri");
    assert_has(&points, DVec3::Z);
    assert_has(&points, DVec3::Y);
}

fn parented(parent_scale: [f64; 3], inherit: i32) -> Vec<u8> {
    file(
        y_up_metres(),
        vec![
            model(1, "Parent", "Null", vec![p3("Lcl Scaling", parent_scale)]),
            geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
            model(
                2,
                "Child",
                "Mesh",
                vec![
                    p3("Lcl Rotation", [0., 0., 30.]),
                    pi("InheritType", inherit),
                ],
            ),
        ],
        vec![connect(1, 0), connect(2, 1), connect(10, 2)],
    )
}

#[test]
fn inherit_types_import_when_equal_to_rsrs_and_fail_by_name_otherwise() {
    for inherit in [0, 1, 2] {
        assert!(convert(&parented([2., 2., 2.], inherit)).is_ok() || inherit == 2);
        assert!(convert(&parented([1., 1., 1.], inherit)).is_ok());
    }
    let failure = convert(&parented([1., 3., 1.], 0)).unwrap_err().to_string();
    assert!(
        failure.contains("\"Child\" uses inherit type RrSs"),
        "{failure}"
    );
    let failure = convert(&parented([2., 2., 2.], 2)).unwrap_err().to_string();
    assert!(
        failure.contains("\"Child\" uses inherit type Rrs"),
        "{failure}"
    );
    // RSrs under a non-uniform parent shears; the GLB importer names it.
    assert!(convert(&parented([1., 3., 1.], 1)).is_ok());
}

#[test]
fn mirrored_model_fails_with_its_name() {
    let failure = convert(&triangle_file(
        y_up_metres(),
        vec![p3("Lcl Scaling", [-1., 1., 1.])],
    ))
    .unwrap_err()
    .to_string();
    assert!(
        failure.contains("FBX model \"Tri\": transform mirrors"),
        "{failure}"
    );
}

fn textured(texture_children: Vec<Node>, video: Option<Node>, property: &str) -> Vec<u8> {
    let mut objects = vec![
        geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
        model(1, "Tri", "Mesh", vec![]),
        material(
            20,
            "Paint",
            "Phong",
            vec![
                p3("DiffuseColor", [0.5, 0.25, 1.0]),
                p1("ShininessExponent", 36.0),
                p1("TransparencyFactor", 0.25),
                p3("EmissiveColor", [1.0, 0.5, 0.0]),
                p1("EmissiveFactor", 2.0),
            ],
        ),
        n(
            "Texture",
            vec![Property::I64(30), class_name("Tex", "Texture"), s("")],
            texture_children,
        ),
    ];
    let mut connections = vec![
        connect(1, 0),
        connect(10, 1),
        connect(20, 1),
        connect_property(30, 20, property),
    ];
    if let Some(video) = video {
        objects.push(video);
        connections.push(connect(40, 30));
    }
    file(y_up_metres(), objects, connections)
}

fn tiny_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[200, 100, 50]).unwrap();
    }
    bytes
}

fn video(content: Vec<u8>, relative: &str) -> Node {
    n(
        "Video",
        vec![Property::I64(40), class_name("Clip", "Video"), s("Clip")],
        vec![
            text_child("RelativeFilename", relative),
            n("Content", vec![Property::Raw(content)], vec![]),
        ],
    )
}

#[test]
fn phong_material_values_and_embedded_texture() {
    let bytes = textured(vec![], Some(video(tiny_png(), "x.png")), "DiffuseColor");
    let decoded = decode(&bytes);
    let paint = &decoded.info.materials["Paint"];
    // The texture replaces the diffuse colour, as FBX defines it.
    assert_eq!(paint.base_color_factor, [1.0; 3]);
    assert!((paint.roughness - 0.4).abs() < 1e-6);
    assert_eq!(paint.metallic, 0.0);
    assert!((paint.opacity - 0.75).abs() < 1e-6);
    assert_eq!(paint.alpha_mode, glb::ModelAlphaMode::Blend);
    assert_eq!(paint.emission_color, [1.0, 0.5, 0.0]);
    assert_eq!(paint.emission_strength, 2.0);
    assert!(paint.base_color_texture.is_some());
}

#[test]
fn textures_beside_the_file_by_relative_name_or_file_name() {
    let png = tiny_png();
    let beside = |name: &str| -> Result<Vec<u8>, AssetError> {
        if name == "maps/paint.png" {
            Ok(tiny_png())
        } else {
            Err(super::super::error("missing"))
        }
    };
    let texture = vec![
        text_child("FileName", "C:\\Users\\artist\\maps\\paint.png"),
        text_child("RelativeFilename", "maps\\paint.png"),
    ];
    let bytes = textured(texture.clone(), None, "NormalMap");
    let glb = super::convert(&bytes, &beside).unwrap();
    let decoded = glb::decode("fbx-test", "Assets/test.fbx", &glb).unwrap();
    assert!(decoded.info.materials["Paint"].normal_texture.is_some());
    // Only the file name matches: found beside the file.
    let by_name = |name: &str| -> Result<Vec<u8>, AssetError> {
        (name == "paint.png")
            .then(tiny_png)
            .ok_or_else(|| super::super::error("missing"))
    };
    let glb = super::convert(&bytes, &by_name).unwrap();
    let decoded = glb::decode("fbx-test", "Assets/test.fbx", &glb).unwrap();
    assert!(decoded.info.materials["Paint"].normal_texture.is_some());
    // Missing: imported without it, with a warning naming what was tried.
    let decoded = decode(&bytes);
    assert!(decoded.info.materials["Paint"].normal_texture.is_none());
    assert!(
        decoded.info.warnings.iter().any(|w| w.starts_with(
            "Texture \"Tex\" on material \"Paint\" not found; looked for \"maps/paint.png\""
        )),
        "{:?}",
        decoded.info.warnings
    );
    // Not PNG or JPEG: a warning, not a failure.
    let bytes = textured(
        vec![],
        Some(video(b"DDS data".to_vec(), "x.dds")),
        "DiffuseColor",
    );
    let decoded = decode(&bytes);
    assert!(decoded.info.materials["Paint"].base_color_texture.is_none());
    assert!(decoded
        .info
        .warnings
        .iter()
        .any(|w| w.contains("only PNG and JPEG import")));
    // Other maps are named in a warning.
    let bytes = textured(vec![], Some(video(png, "x.png")), "SpecularColor");
    let decoded = decode(&bytes);
    assert!(decoded
        .info
        .warnings
        .iter()
        .any(|w| w == "Material \"Paint\": \"SpecularColor\" map omitted."));
    assert_eq!(
        decoded.info.materials["Paint"].base_color_factor,
        [0.5, 0.25, 1.0]
    );
}

#[test]
fn move_reader_resolves_fbx_fallbacks_and_hashes_embedded_content() {
    use crate::{model_resource_paths, self_contained_model_hash};

    let source = "Assets/Props/test.fbx";
    let names = vec![
        text_child("FileName", "C:\\Users\\artist\\maps\\paint.png"),
        text_child("RelativeFilename", "maps\\paint.png"),
    ];
    let external = textured(names.clone(), None, "DiffuseColor");
    assert_eq!(
        model_resource_paths(source, &external).unwrap(),
        ["Assets/Props/maps/paint.png", "Assets/Props/paint.png"]
    );
    assert!(self_contained_model_hash(source, &external)
        .unwrap_err()
        .to_string()
        .contains("Assets/Props/maps/paint.png"));
    let ignored = textured(names.clone(), None, "SpecularColor");
    assert!(model_resource_paths(source, &ignored).unwrap().is_empty());

    let embedded = textured(
        names,
        Some(video(tiny_png(), "maps/paint.png")),
        "DiffuseColor",
    );
    assert!(model_resource_paths(source, &embedded).unwrap().is_empty());
    let hash = self_contained_model_hash(source, &embedded).unwrap();
    assert_eq!(hash, decode(&embedded).info.hash);
    assert_eq!(
        hash,
        self_contained_model_hash("Assets/Moved/test.fbx", &embedded).unwrap()
    );
    let truncated = &external[..external.len() / 2];
    assert!(model_resource_paths(source, truncated).is_err());
    assert!(self_contained_model_hash(source, truncated).is_err());
}

#[test]
fn skins_blend_shapes_animation_lights_and_cameras_are_named_warnings() {
    let deformer = |id: i64, kind: &str| {
        n(
            "Deformer",
            vec![Property::I64(id), class_name("Deform", "Deformer"), s(kind)],
            vec![],
        )
    };
    let attribute = |id: i64, kind: &str| {
        n(
            "NodeAttribute",
            vec![Property::I64(id), class_name("", "NodeAttribute"), s(kind)],
            vec![],
        )
    };
    let bytes = file(
        y_up_metres(),
        vec![
            geometry(10, "Body", &TRIANGLE, &[0, 1, !2], vec![]),
            model(1, "Body", "Mesh", vec![]),
            deformer(50, "Skin"),
            deformer(51, "BlendShape"),
            model(2, "Lamp", "Light", vec![]),
            model(3, "Eye", "Null", vec![]),
            attribute(60, "Camera"),
            n(
                "AnimationStack",
                vec![Property::I64(70), class_name("Walk", "AnimStack"), s("")],
                vec![],
            ),
            n(
                "AnimationCurve",
                vec![Property::I64(71), class_name("", "AnimCurve"), s("")],
                vec![],
            ),
        ],
        vec![
            connect(1, 0),
            connect(10, 1),
            connect(50, 10),
            connect(51, 10),
            connect(2, 1),
            connect(3, 0),
            connect(60, 3),
        ],
    );
    let decoded = decode(&bytes);
    let warnings = &decoded.info.warnings;
    for expected in [
        "Skin on \"Body\" has no bones; the mesh imports unskinned.",
        "Blend shapes on \"Body\" not imported.",
        "Animation \"Walk\" has no layers; the clip is skipped.",
        "Light \"Lamp\" not imported; its node is kept.",
        "Camera \"Eye\" not imported; its node is kept.",
    ] {
        assert!(
            warnings.iter().any(|w| w == expected),
            "{expected}: {warnings:?}"
        );
    }
    assert!(decoded.info.nodes.contains_key("Body/Lamp"));
    assert!(decoded.info.nodes.contains_key("Eye"));
    // The warnings live in the generation, so a reopened model reports them.
    let glb = convert(&bytes).unwrap();
    let reopened = glb::decode("fbx-test", "Assets/test.fbx", &glb).unwrap();
    assert_eq!(&reopened.info.warnings, warnings);
    // A GLB source never reads them.
    let as_glb = glb::decode("fbx-test", "Assets/test.glb", &glb).unwrap();
    assert!(
        as_glb.info.warnings.is_empty(),
        "{:?}",
        as_glb.info.warnings
    );
    assert_eq!(super::WARNINGS_KEY, "rotFbxWarnings");
}

#[test]
fn conversion_is_deterministic_and_files_without_meshes_fail_by_name() {
    let bytes = cube_file(vec![], true);
    assert_eq!(convert(&bytes).unwrap(), convert(&bytes).unwrap());
    let empty = file(
        y_up_metres(),
        vec![model(1, "Empty", "Null", vec![])],
        vec![connect(1, 0)],
    );
    let failure = convert(&empty).unwrap_err().to_string();
    assert!(failure.contains("no polygon meshes"), "{failure}");
}

#[test]
fn fbx_import_refreshes_after_an_edit_and_reopens() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("Assets/maps")).unwrap();
    let source = root.path().join("Assets/box.fbx");
    std::fs::write(&source, cube_file(vec![], true)).unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    let first = store.import_glb_at(0, "box", "Assets/box.fbx").unwrap();
    let mesh_id = first.nodes["Box"].mesh_id.clone().unwrap();
    let first_mesh = store.mesh_snapshots()[&mesh_id].clone();
    let generation = root
        .path()
        .join(".rot-models")
        .join(format!("{}.glb", first.hash));
    assert!(std::fs::read(&generation).unwrap().starts_with(b"glTF"));

    // Same structure, larger box: Refresh accepts it.
    std::fs::write(&source, sized_cube_file(vec![], true, 2.0)).unwrap();
    let second = store.refresh_glb_at(1, "box").unwrap();
    assert_ne!(first.hash, second.hash);
    assert_eq!(first.nodes, second.nodes);
    let second_mesh = store.mesh_snapshots()[&mesh_id].clone();
    assert_ne!(first_mesh, second_mesh);
    assert!(second_mesh
        .vertices
        .iter()
        .any(|v| v.position == [2., 2., 2.]));
    drop(store);
    let reopened = AssetStore::open(root.path()).unwrap();
    assert_eq!(reopened.model("box"), Some(&second));
    assert_eq!(reopened.mesh_snapshots()[&mesh_id], second_mesh);

    // A texture beside the file, found by its relative name.
    let mut store = reopened;
    let texture = vec![text_child("RelativeFilename", "maps\\paint.png")];
    std::fs::write(root.path().join("Assets/maps/paint.png"), tiny_png()).unwrap();
    std::fs::write(
        root.path().join("Assets/tri.fbx"),
        textured(texture, None, "DiffuseColor"),
    )
    .unwrap();
    let textured = store.import_glb_at(2, "tri", "Assets/tri.fbx").unwrap();
    let texture = textured.materials["Paint"]
        .base_color_texture
        .clone()
        .unwrap();
    assert!(store.texture(&texture).is_some());
    // The triangle has no UV layer; the GLB importer says so.
    assert_eq!(
        textured.warnings,
        ["Generated default UVs for a textured primitive missing TEXCOORD_0."]
    );
    // Damaged source: Refresh fails by name and keeps the accepted model.
    std::fs::write(&source, b"Kaydara FBX Binary  \0\x1a\0").unwrap();
    let failure = store.refresh_glb_at(3, "box").unwrap_err().to_string();
    assert!(
        failure.starts_with("Assets/box.fbx: FBX file is truncated"),
        "{failure}"
    );
    assert_eq!(store.model("box"), Some(&second));
}

fn dump(node: &Node, depth: usize, out: &mut String) {
    use std::fmt::Write;
    let _ = write!(out, "{}{}:", "  ".repeat(depth), node.name);
    for property in &node.properties {
        let text = match property {
            Property::Str(b) | Property::Raw(b) if b.len() < 80 => {
                format!(" {:?}", String::from_utf8_lossy(b))
            }
            Property::Str(b) | Property::Raw(b) => format!(" <{} bytes>", b.len()),
            Property::F64s(v) if v.len() <= 24 => format!(" d{v:?}"),
            Property::I32s(v) if v.len() <= 48 => format!(" i{v:?}"),
            Property::F64s(v) => format!(" d[{}]", v.len()),
            Property::I32s(v) => format!(" i[{}]", v.len()),
            other => format!(" {other:?}"),
        };
        out.push_str(&text);
    }
    out.push('\n');
    for child in &node.children {
        dump(child, depth + 1, out);
    }
}

/// Development aid: print a file's records.
#[test]
#[ignore = "development aid: ROT_FBX_DUMP=<file>"]
fn dump_fbx() {
    let path = std::env::var("ROT_FBX_DUMP").unwrap();
    let document = container::parse(&std::fs::read(path).unwrap()).unwrap();
    let mut out = String::new();
    for node in &document.nodes {
        dump(node, 0, &mut out);
    }
    println!("{out}");
}
