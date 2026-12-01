use super::{at, error, u32_at, AssetError, Decoder};

impl Decoder<'_> {
    pub(super) fn decode_vertex_colors(
        &mut self,
        index: usize,
        position_count: usize,
    ) -> Result<Option<Vec<[u16; 4]>>, AssetError> {
        let accessor = at(&self.doc.accessors, index, "COLOR_0 accessor")?;
        if accessor.sparse.is_some() {
            // Preserve old placements of unsupported sparse streams. Dense
            // streams on other primitives still use the current interpretation.
            self.omitted_sparse_vertex_colors = true;
            return Ok(None);
        }
        let channels = match accessor.shape.as_str() {
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return Err(error("GLB COLOR_0 requires a VEC3 or VEC4 accessor")),
        };
        let normalized = match accessor.component_type {
            5126 => false,
            5121 | 5123 => true,
            _ => return Err(error("GLB COLOR_0 requires FLOAT, UBYTE or USHORT")),
        };
        if accessor.count != position_count {
            return Err(error("GLB COLOR_0 count must match POSITION"));
        }
        if !accessor.byte_offset.is_multiple_of(4) {
            return Err(error("GLB COLOR_0 requires four-byte aligned vertex data"));
        }
        self.raw_rows(
            index,
            &accessor.shape,
            channels,
            accessor.component_type,
            Some(normalized),
            position_count,
        )?
        .map(|row| {
            let mut color = [u16::MAX; 4];
            for (channel, value) in color[..channels].iter_mut().enumerate() {
                *value = match accessor.component_type {
                    5121 => u16::from(row[channel]) * 257,
                    5123 => u16::from_le_bytes([row[channel * 2], row[channel * 2 + 1]]),
                    _ => {
                        let value = f32::from_bits(u32_at(row, channel * 4));
                        if !value.is_finite() {
                            return Err(error("GLB COLOR_0 contains a nonfinite value"));
                        }
                        (value.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
                    }
                }
            }
            Ok(color)
        })
        .collect::<Result<_, _>>()
        .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        fixtures::pack_glb,
        glb::{decode, DecodedModel},
        Mesh, Payload,
    };
    use serde_json::{json, Value};

    const POSITIONS: [[f32; 3]; 5] = [
        [0., 0., 0.],
        [2., 2., 2.], // referenced only by a degenerate triangle
        [1., 0., 0.],
        [0., 1., 0.],
        [1., 1., 0.],
    ];

    fn color_glb(
        component: u32,
        channels: usize,
        authored_normals: bool,
        edit: impl FnOnce(&mut Value, &mut [u8]),
    ) -> Vec<u8> {
        let mut bin = Vec::new();
        bin.extend(
            POSITIONS
                .iter()
                .flatten()
                .flat_map(|value| value.to_le_bytes()),
        );
        bin.extend(
            (0..POSITIONS.len()).flat_map(|_| [0_f32, 0., 1.].map(f32::to_le_bytes).concat()),
        );
        bin.extend(
            [2_u16, 4, 3, 0, 2, 3, 1, 1, 2]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
        bin.resize(bin.len().next_multiple_of(4), 0);
        let colors = bin.len();
        let width = match component {
            5121 => channels,
            5123 => channels * 2,
            _ => channels * 4,
        };
        let stride = width.next_multiple_of(4) + 4;
        for i in 0..POSITIONS.len() {
            bin.extend([0xa5; 4]);
            match component {
                5121 => bin.extend(&[i as u8 * 32, 128, 255, 63][..channels]),
                5123 => bin.extend(
                    [i as u16 * 8000, 32768, 65535, 12345][..channels]
                        .iter()
                        .flat_map(|v| v.to_le_bytes()),
                ),
                _ => bin.extend(
                    [i as f32 * 0.25, 0.5, 1.25, -1.][..channels]
                        .iter()
                        .flat_map(|v| v.to_le_bytes()),
                ),
            }
            bin.resize(bin.len().next_multiple_of(4), 0);
        }
        let mut doc = json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"name":"Paint","mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"COLOR_0":3},"indices":2}]}],
            "buffers":[{"byteLength":bin.len()}],
            "bufferViews":[
                {"buffer":0,"byteLength":60},
                {"buffer":0,"byteOffset":60,"byteLength":60},
                {"buffer":0,"byteOffset":120,"byteLength":18},
                {"buffer":0,"byteOffset":colors,"byteLength":bin.len()-colors,"byteStride":stride,"target":34962},
            ],
            "accessors":[
                {"bufferView":0,"componentType":5126,"type":"VEC3","count":5},
                {"bufferView":1,"componentType":5126,"type":"VEC3","count":5},
                {"bufferView":2,"componentType":5123,"type":"SCALAR","count":9},
                {"bufferView":3,"byteOffset":4,"componentType":component,"type":format!("VEC{channels}"),"count":5,"normalized":component != 5126},
            ],
        });
        if authored_normals {
            doc["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(1);
        }
        edit(&mut doc, &mut bin[colors..]);
        pack_glb(&doc, &bin)
    }

    fn mesh(model: &DecodedModel) -> &Mesh {
        match &model.resources.values().next().unwrap().payload {
            Payload::Mesh(mesh) => mesh,
            _ => panic!("expected mesh"),
        }
    }

    #[test]
    fn vertex_colors_decode_all_dense_encodings_and_follow_source_remapping() {
        for component in [5121, 5123, 5126] {
            for channels in [3, 4] {
                for authored_normals in [true, false] {
                    let glb = color_glb(component, channels, authored_normals, |_, _| {});
                    let model = decode("paint", "paint.glb", &glb).unwrap();
                    assert!(!model.info.omitted_vertex_colors());
                    let mesh = mesh(&model);
                    let sources = if authored_normals {
                        assert_eq!(mesh.indices, [1, 3, 2, 0, 1, 2]);
                        &[0, 2, 3, 4][..]
                    } else {
                        assert_eq!(mesh.indices, [0, 1, 2, 3, 4, 5]);
                        &[2, 4, 3, 0, 2, 3][..]
                    };
                    let expected = sources
                        .iter()
                        .map(|i| {
                            let (red, green, alpha) = match component {
                                5121 => (*i as u16 * 32 * 257, 128 * 257, 63 * 257),
                                5123 => (*i as u16 * 8000, 32768, 12345),
                                _ => ([0, 16384, 32768, 49151, 65535][*i], 32768, 0),
                            };
                            [red, green, 65535, if channels == 3 { 65535 } else { alpha }]
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(mesh.colors.as_deref(), Some(expected.as_slice()));
                    assert!(mesh
                        .vertices
                        .iter()
                        .zip(sources)
                        .all(|(v, &source)| v.position == POSITIONS[source]));
                }
            }
        }
    }

    #[test]
    fn vertex_colors_drop_neutral_emitted_streams_but_keep_alpha() {
        let set_colors = |doc: &Value, colors: &mut [u8], translucent: bool| {
            let stride = doc["bufferViews"][3]["byteStride"].as_u64().unwrap() as usize;
            for row in colors.chunks_exact_mut(stride) {
                row[4..8].fill(u8::MAX);
            }
            colors[stride + 4] = 0; // Only the degenerate triangle references this vertex.
            if translucent {
                colors[2 * stride + 7] = 254;
            }
        };
        for authored_normals in [true, false] {
            let import = |bytes: Vec<u8>| decode("paint", "paint.glb", &bytes).unwrap();
            let without_colors = import(color_glb(5121, 4, authored_normals, |doc, _| {
                doc["meshes"][0]["primitives"][0]["attributes"]
                    .as_object_mut()
                    .unwrap()
                    .remove("COLOR_0");
            }));
            let white = import(color_glb(5121, 4, authored_normals, |doc, colors| {
                set_colors(doc, colors, false);
            }));
            assert!(white
                .info
                .warnings
                .iter()
                .all(|warning| !warning.contains("colors")));
            assert_eq!(mesh(&white), mesh(&without_colors));
            let alpha = import(color_glb(5121, 4, authored_normals, |doc, colors| {
                set_colors(doc, colors, true);
            }));
            for (vertex, color) in mesh(&alpha)
                .vertices
                .iter()
                .zip(mesh(&alpha).colors.as_ref().unwrap())
            {
                let alpha = if vertex.position == POSITIONS[2] {
                    254 * 257
                } else {
                    u16::MAX
                };
                assert_eq!(*color, [u16::MAX, u16::MAX, u16::MAX, alpha]);
            }
        }
    }

    #[test]
    fn sparse_vertex_colors_leave_the_rest_of_the_model_importable() {
        let glb = color_glb(5121, 4, true, |doc, _| {
            let mut sparse = doc["accessors"][3].clone();
            // The sparse values view has no target or byte stride.
            let offset = doc["bufferViews"][3]["byteOffset"].as_u64().unwrap() + 4;
            doc["bufferViews"].as_array_mut().unwrap().push(json!({
                "buffer":0,"byteOffset":offset,"byteLength":4
            }));
            sparse["sparse"] = json!({
                "count":1, "indices":{"bufferView":2,"componentType":5123},
                "values":{"bufferView":4}
            });
            doc["accessors"].as_array_mut().unwrap().push(sparse);
            let mut primitive = doc["meshes"][0]["primitives"][0].clone();
            primitive["attributes"]["COLOR_0"] = json!(4);
            doc["meshes"][0]["primitives"]
                .as_array_mut()
                .unwrap()
                .push(primitive);
        });
        let model = decode("paint", "paint.glb", &glb).unwrap();
        assert!(!model.info.omitted_vertex_colors());
        assert!(model
            .info
            .warnings
            .iter()
            .any(|warning| warning == "Sparse vertex colors omitted."));
        let mut streams = model
            .resources
            .values()
            .filter_map(|resource| match &resource.payload {
                Payload::Mesh(mesh) => Some(mesh.colors.is_some()),
                _ => None,
            })
            .collect::<Vec<_>>();
        streams.sort_unstable();
        assert_eq!(streams, [false, true]);
    }

    #[test]
    fn vertex_colors_reject_malformed_accessors() {
        for (section, index, key, value) in [
            ("accessors", 3, "count", json!(4)),
            ("accessors", 3, "normalized", json!(true)),
            ("accessors", 3, "componentType", json!(5125)),
            ("accessors", 3, "type", json!("VEC2")),
            ("accessors", 3, "byteOffset", json!(2)),
            ("accessors", 3, "bufferView", json!(12)),
            ("bufferViews", 3, "byteLength", json!(16)),
            ("bufferViews", 3, "byteStride", json!(13)),
            ("bufferViews", 3, "target", json!(34963)),
        ] {
            let glb = color_glb(5126, 3, true, |doc, _| doc[section][index][key] = value);
            assert!(
                decode("paint", "paint.glb", &glb).is_err(),
                "{section}[{index}].{key}"
            );
        }
        let unnormalized = color_glb(5121, 4, true, |doc, _| {
            doc["accessors"][3]["normalized"] = json!(false);
        });
        assert!(decode("paint", "paint.glb", &unnormalized).is_err());
        let nonfinite = color_glb(5126, 4, true, |_, colors| {
            colors[4..8].copy_from_slice(&f32::NAN.to_le_bytes());
        });
        let Err(error) = decode("paint", "paint.glb", &nonfinite) else {
            panic!("nonfinite vertex color was accepted");
        };
        assert!(error.0.contains("nonfinite"));
    }
}
