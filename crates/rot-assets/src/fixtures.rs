//! Hand-built GLB bytes shared by tests across crates. Not a creator API.
use serde_json::json;

/// What the `Swing` clip of [`animated_glb`] does to the `Rig/Arm` node.
#[derive(Clone, Copy, Debug)]
pub struct AnimatedFixture {
    /// Rotation about +Z at one second, in radians. Zero at zero and two seconds.
    pub mid_angle: f32,
    /// X translation reached at two seconds, linear from zero.
    pub end_x: f32,
    pub clip_name: &'static str,
    pub second_clip_name: Option<&'static str>,
    /// `LINEAR`, `STEP` or `CUBICSPLINE` for the rotation sampler.
    pub rotation_interpolation: &'static str,
    /// glTF channel path for the first channel, normally `rotation`.
    pub rotation_path: &'static str,
    pub split_materials: bool,
    pub reverse_primitives: bool,
    pub material_fallbacks: bool,
    pub sibling_name: &'static str,
}

impl Default for AnimatedFixture {
    fn default() -> Self {
        Self {
            mid_angle: std::f32::consts::FRAC_PI_2,
            end_x: 2.0,
            clip_name: "Swing",
            second_clip_name: None,
            rotation_interpolation: "LINEAR",
            rotation_path: "rotation",
            split_materials: false,
            reverse_primitives: false,
            material_fallbacks: false,
            sibling_name: "Base",
        }
    }
}

/// `Rig` (Group) with two one-triangle mesh children, `Arm` and `Base`, and a
/// two second clip animating Arm rotation (three keys) and translation (two keys).
pub fn animated_glb(fixture: AnimatedFixture) -> Vec<u8> {
    let half = fixture.mid_angle / 2.0;
    let cubic = fixture.rotation_interpolation == "CUBICSPLINE";
    let rot_keys = [
        [0., 0., 0., 1.],
        [0., 0., half.sin(), half.cos()],
        [0., 0., 0., 1.],
    ];
    let rotations: Vec<f32> = rot_keys
        .into_iter()
        .flat_map(|key| {
            if cubic {
                vec![
                    0., 0., 0., 0., key[0], key[1], key[2], key[3], 0., 0., 0., 0.,
                ]
            } else {
                key.to_vec()
            }
        })
        .collect();
    let rot_count = if cubic { 9 } else { 3 };
    let rot_bytes = rot_count * 16;
    let trans_time_offset = 48 + rot_bytes;
    let trans_val_offset = trans_time_offset + 8;
    let floats: Vec<f32> = [
        // 0: positions, 36 bytes
        vec![0., 0., 0., 1., 0., 0., 0., 1., 0.],
        // 36: rotation times, 12 bytes
        vec![0., 1., 2.],
        // 48: rotation quaternions XYZW (3 or 9 VEC4s)
        rotations,
        // translation times, 8 bytes
        vec![0., 2.],
        // translations, 24 bytes
        vec![0., 0., 0., fixture.end_x, 0., 0.],
    ]
    .concat();
    let bin: Vec<u8> = floats.into_iter().flat_map(f32::to_le_bytes).collect();
    let mut document = json!({
        "asset":{"version":"2.0"},
        "scenes":[{"nodes":[0]}],
        "nodes":[
            {"name":"Rig","children":[1,2]},
            {"name":"Arm","mesh":0},
            {"name":fixture.sibling_name,"mesh":0,"translation":[0,-1,0]},
        ],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
        "materials":[{"name":"Paint","pbrMetallicRoughness":{"metallicFactor":0,"roughnessFactor":0.6}}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":12},
            {"buffer":0,"byteOffset":48,"byteLength":rot_bytes},
            {"buffer":0,"byteOffset":trans_time_offset,"byteLength":8},
            {"buffer":0,"byteOffset":trans_val_offset,"byteLength":24},
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5126,"count":3,"type":"SCALAR"},
            {"bufferView":2,"componentType":5126,"count":rot_count,"type":"VEC4"},
            {"bufferView":3,"componentType":5126,"count":2,"type":"SCALAR"},
            {"bufferView":4,"componentType":5126,"count":2,"type":"VEC3"},
        ],
        "animations":[{
            "name":fixture.clip_name,
            "channels":[
                {"sampler":0,"target":{"node":1,"path":fixture.rotation_path}},
                {"sampler":1,"target":{"node":1,"path":"translation"}},
            ],
            "samplers":[
                {"input":1,"output":2,"interpolation":fixture.rotation_interpolation},
                {"input":3,"output":4},
            ],
        }],
    });
    if let Some(name) = fixture.second_clip_name {
        let mut second = document["animations"][0].clone();
        second["name"] = json!(name);
        document["animations"].as_array_mut().unwrap().push(second);
    }
    if fixture.material_fallbacks {
        document["materials"][0] = json!({
            "pbrMetallicRoughness":{"roughnessFactor":0.0},
            "alphaMode":"BLEND",
            "doubleSided":true,
            "emissiveFactor":[0.2,0.1,0.0]
        });
    }
    if fixture.split_materials {
        document["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .push(json!({"attributes":{"POSITION":0},"material":1}));
        document["materials"].as_array_mut().unwrap().push(json!({
            "name":"Accent",
            "pbrMetallicRoughness":{"baseColorFactor":[0.1,0.6,0.8,1.0],"metallicFactor":0}
        }));
    }
    if fixture.reverse_primitives {
        document["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .reverse();
    }
    pack_glb(&document, &bin)
}

/// Static split mesh nodes sharing one point, plus a directional and a spot.
pub fn punctual_glb(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let template = animated_glb(AnimatedFixture {
        split_materials: true,
        ..Default::default()
    });
    let json_length = u32::from_le_bytes(template[12..16].try_into().unwrap()) as usize;
    let mut document: serde_json::Value =
        serde_json::from_slice(&template[20..20 + json_length]).unwrap();
    document.as_object_mut().unwrap().remove("animations");
    document["extensionsUsed"] = json!(["KHR_lights_punctual"]);
    document["extensionsRequired"] = json!(["KHR_lights_punctual"]);
    document["extensions"] = json!({"KHR_lights_punctual":{"lights":[
        {"type":"point","name":"Paint Lamp","intensity":2000,"range":0.04,"color":[0.25,0.5,1.0]},
        {"type":"directional","intensity":500},
        {"type":"spot","name":"Edge Lamp","spot":{}},
    ]}});
    let node_extension = |index| json!({"KHR_lights_punctual":{"light":index}});
    document["nodes"][1]["extensions"] = node_extension(0);
    document["nodes"][2]["extensions"] = node_extension(0);
    let nodes = document["nodes"].as_array_mut().unwrap();
    nodes.push(json!({"name":"Sun","extensions":node_extension(1),
        "rotation":[-std::f64::consts::FRAC_1_SQRT_2,0,0,std::f64::consts::FRAC_1_SQRT_2]}));
    nodes.push(json!({"name":"Spot","extensions":node_extension(2),"translation":[1,2,3]}));
    document["nodes"][0]["children"] = json!([1, 2, 3, 4]);
    edit(&mut document);
    pack_glb(&document, &template[28 + json_length..])
}

/// `Ball`, a smooth UV sphere of `rings` by `segments` with a UV seam, and
/// `Tag`, one triangle beside it. Neither is skinned.
pub fn sphere_glb(rings: usize, segments: usize) -> Vec<u8> {
    sphere_model(rings, segments, true)
}

/// `Ball` alone: the model of the `auto-lod` sample.
pub fn smooth_sphere_glb(rings: usize, segments: usize) -> Vec<u8> {
    sphere_model(rings, segments, false)
}

fn sphere_model(rings: usize, segments: usize, tag: bool) -> Vec<u8> {
    let mut positions: Vec<f32> = Vec::new();
    let mut uvs: Vec<f32> = Vec::new();
    let mut push = |p: [f32; 3], uv: [f32; 2]| {
        positions.extend(p);
        uvs.extend(uv);
        (positions.len() / 3 - 1) as u32
    };
    let top = push([0.0, 1.0, 0.0], [0.5, 0.0]);
    for ring in 1..rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        for column in 0..=segments {
            let phi = std::f32::consts::TAU * (column % segments) as f32 / segments as f32;
            push(
                [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ],
                [column as f32 / segments as f32, ring as f32 / rings as f32],
            );
        }
    }
    let bottom = push([0.0, -1.0, 0.0], [0.5, 1.0]);
    let at = |ring: usize, column: usize| (1 + ring * (segments + 1) + column) as u32;
    let mut indices: Vec<u32> = Vec::new();
    for column in 0..segments {
        indices.extend([top, at(0, column + 1), at(0, column)]);
        for ring in 0..rings - 2 {
            let (a, b) = (at(ring, column), at(ring, column + 1));
            let (c, d) = (at(ring + 1, column), at(ring + 1, column + 1));
            indices.extend([a, b, d, a, d, c]);
        }
        indices.extend([bottom, at(rings - 2, column), at(rings - 2, column + 1)]);
    }
    let count = positions.len() / 3;
    let normals: Vec<f32> = positions
        .chunks(3)
        .flat_map(|p| {
            let length = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            [p[0] / length, p[1] / length, p[2] / length]
        })
        .collect();
    let mut bin: Vec<u8> = Vec::new();
    let mut view = |bytes: Vec<u8>| {
        let offset = bin.len();
        let length = bytes.len();
        bin.extend(bytes);
        json!({"buffer":0,"byteOffset":offset,"byteLength":length})
    };
    let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let views = vec![
        view(floats(&positions)),
        view(floats(&normals)),
        view(floats(&uvs)),
        view(indices.iter().flat_map(|i| i.to_le_bytes()).collect()),
        view(floats(&[0., 0., 0., 0.2, 0., 0., 0., 0.2, 0.])),
    ];
    let mut document = json!({
        "asset":{"version":"2.0"},
        "scenes":[{"nodes":[0,1]}],
        "nodes":[
            {"name":"Ball","mesh":0},
            {"name":"Tag","mesh":1,"translation":[2,0,0]},
        ],
        "meshes":[
            {"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3,"material":0}]},
            {"primitives":[{"attributes":{"POSITION":4},"material":0}]},
        ],
        "materials":[{"name":"Paint","pbrMetallicRoughness":{"metallicFactor":0,"roughnessFactor":0.6}}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":views,
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":count,"type":"VEC3",
             "min":[-1,-1,-1],"max":[1,1,1]},
            {"bufferView":1,"componentType":5126,"count":count,"type":"VEC3"},
            {"bufferView":2,"componentType":5126,"count":count,"type":"VEC2"},
            {"bufferView":3,"componentType":5125,"count":indices.len(),"type":"SCALAR"},
            {"bufferView":4,"componentType":5126,"count":3,"type":"VEC3"},
        ],
    });
    if !tag {
        document["scenes"][0]["nodes"] = json!([0]);
        document["nodes"].as_array_mut().unwrap().pop();
        document["meshes"].as_array_mut().unwrap().pop();
        document["accessors"].as_array_mut().unwrap().pop();
        document["bufferViews"].as_array_mut().unwrap().pop();
        bin.truncate(bin.len() - 36);
        document["buffers"][0]["byteLength"] = json!(bin.len());
    }
    pack_glb(&document, &bin)
}

pub(crate) fn pack_glb(document: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let mut document = serde_json::to_vec(document).expect("fixture JSON");
    document.resize(document.len().next_multiple_of(4), b' ');
    let total = 28 + document.len() + bin.len();
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend((total as u32).to_le_bytes());
    bytes.extend((document.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(document);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend_from_slice(bin);
    bytes
}

/// Appends accessors to a glTF document and the bytes they read.
#[derive(Debug, Default)]
pub struct GlbParts {
    pub bin: Vec<u8>,
    pub views: Vec<serde_json::Value>,
    pub accessors: Vec<serde_json::Value>,
}

impl GlbParts {
    /// A buffer view of its own over `bytes`.
    pub fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views
            .push(json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":bytes.len()}));
        self.bin.extend_from_slice(bytes);
        self.views.len() - 1
    }

    /// 32-bit numbers, `width` of them to an element.
    pub fn floats(&mut self, shape: &str, width: usize, values: &[f32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        self.accessors.push(json!({
            "bufferView":view,"componentType":5126,"count":values.len()/width,"type":shape
        }));
        self.accessors.len() - 1
    }

    pub fn vectors(&mut self, values: &[[f32; 3]]) -> usize {
        self.floats("VEC3", 3, values.as_flattened())
    }

    /// Fill in the document's buffers and pack it.
    pub fn pack(mut self, mut document: serde_json::Value) -> Vec<u8> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        document["buffers"] = json!([{"byteLength":self.bin.len()}]);
        document["bufferViews"] = json!(self.views);
        document["accessors"] = json!(self.accessors);
        pack_glb(&document, &self.bin)
    }
}

/// How far `Smile` moves the corners of [`face_glb`]'s mouth along +Z, and
/// `Blink` its lids along -Z.
pub const FACE_MOVE: f32 = 0.25;

/// A flat 5 by 5 grid of vertices, one unit wide, that faces +Z on the node
/// `Face`. `Smile` moves the lowest row and `Blink` the highest. The clips
/// `Smile` and `Blink` play their shape from 0 to 1 in one second and hold
/// it for another; `Nod` turns the node and holds both shapes at 0. With
/// `rig`, a Group `Rig` holds the face and a joint `Head` that skins it.
pub fn face_glb(rig: bool, edit: impl FnOnce(&mut serde_json::Value, &mut GlbParts)) -> Vec<u8> {
    let mut parts = GlbParts::default();
    let positions: Vec<[f32; 3]> = (0..25)
        .map(|at| {
            [
                (at % 5) as f32 / 4.0 - 0.5,
                (at / 5) as f32 / 4.0 - 0.5,
                0.0,
            ]
        })
        .collect();
    let indices: Vec<u8> = (0..16)
        .flat_map(|cell| {
            let corner = (cell / 4 * 5 + cell % 4) as u16;
            [0, 1, 6, 0, 6, 5].map(|step| corner + step)
        })
        .flat_map(u16::to_le_bytes)
        .collect();
    let position = parts.vectors(&positions);
    let normal = parts.vectors(&[[0.0, 0.0, 1.0]; 25]);
    let view = parts.view(&indices);
    parts
        .accessors
        .push(json!({"bufferView":view,"componentType":5123,"count":96,"type":"SCALAR"}));
    let index = parts.accessors.len() - 1;
    let moved = |row: usize, z: f32| -> Vec<[f32; 3]> {
        (0..25)
            .map(|at| [0.0, 0.0, if at / 5 == row { z } else { 0.0 }])
            .collect()
    };
    let smile = parts.vectors(&moved(0, FACE_MOVE));
    let blink = parts.vectors(&moved(4, -FACE_MOVE));
    let turned = |row: usize| -> Vec<[f32; 3]> {
        (0..25)
            .map(|at| {
                if at / 5 == row {
                    [0.0, 0.5, -0.5]
                } else {
                    [0.0; 3]
                }
            })
            .collect()
    };
    let smile_turn = parts.vectors(&turned(0));
    let blink_turn = parts.vectors(&turned(4));
    let times = parts.floats("SCALAR", 1, &[0.0, 1.0, 2.0]);
    let smiling = parts.floats("SCALAR", 1, &[0.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
    let blinking = parts.floats("SCALAR", 1, &[0.0, 0.0, 0.0, 1.0, 0.0, 1.0]);
    let still = parts.floats("SCALAR", 1, &[0.0; 6]);
    let half = 0.25_f32;
    let turn = [
        [0.0, 0.0, 0.0, 1.0],
        [half.sin(), 0.0, 0.0, half.cos()],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let turning = parts.floats("VEC4", 4, turn.as_flattened());
    let face = usize::from(rig);
    let weights = |name: &str, output: usize| {
        json!({
            "name":name,
            "channels":[{"sampler":0,"target":{"node":face,"path":"weights"}}],
            "samplers":[{"input":times,"output":output}]
        })
    };
    let mut nod = weights("Nod", still);
    nod["channels"]
        .as_array_mut()
        .unwrap()
        .push(json!({"sampler":1,"target":{"node":if rig { 2 } else { 0 },"path":"rotation"}}));
    nod["samplers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"input":times,"output":turning}));
    let mut document = json!({
        "asset":{"version":"2.0"},
        "scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Face","mesh":0}],
        "meshes":[{
            "name":"Face",
            "extras":{"targetNames":["Smile","Blink"]},
            "primitives":[{
                "attributes":{"POSITION":position,"NORMAL":normal},
                "indices":index,
                "material":0,
                "targets":[
                    {"POSITION":smile,"NORMAL":smile_turn},
                    {"POSITION":blink,"NORMAL":blink_turn}
                ]
            }]
        }],
        "materials":[{"name":"Skin","pbrMetallicRoughness":{"metallicFactor":0}}],
        "animations":[weights("Blink", blinking), nod, weights("Smile", smiling)]
    });
    if rig {
        let view = parts.view(&[0; 100]);
        parts
            .accessors
            .push(json!({"bufferView":view,"componentType":5121,"count":25,"type":"VEC4"}));
        document["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] =
            json!(parts.accessors.len() - 1);
        let full: Vec<f32> = (0..25).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect();
        document["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] =
            json!(parts.floats("VEC4", 4, &full));
        document["nodes"] = json!([
            {"name":"Rig","children":[1,2]},
            {"name":"Face","mesh":0,"skin":0},
            {"name":"Head"}
        ]);
        document["skins"] = json!([{"joints":[2]}]);
    }
    edit(&mut document, &mut parts);
    parts.pack(document)
}
