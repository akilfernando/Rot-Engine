//! Indirect light baked into static Mesh Renderers.
//!
//! A scene's `baked_lighting` names one generated `.hdr` texture that holds
//! one RGB texel per baked vertex, in the units of the surface shader's sky
//! `irr` term, and where each static renderer's vertices start in it. After
//! the vertices come lightmaps: a rectangle of texels for each renderer that
//! has one, stored row by row from its `offset`.
use crate::SceneError;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

/// Most renderers one bake holds.
pub const MAX_BAKED_RENDERERS: usize = 65_536;
/// Most texels one bake holds: a 4096 by 4096 texture.
pub const MAX_BAKED_TEXELS: u64 = 4096 * 4096;
/// Most lightmap texels one bake writes: 32 MiB on the GPU.
pub const MAX_LIGHTMAP_TEXELS: u64 = 4096 * 1024;
/// Texels per Metre when the scene sets none.
pub const DEFAULT_TEXELS_PER_METRE: u32 = 8;
/// The Texels per Metre a scene may set.
pub const TEXELS_PER_METRE_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

pub fn validate_texels_per_metre(value: Option<u32>) -> Result<(), SceneError> {
    match value {
        Some(value) if !TEXELS_PER_METRE_RANGE.contains(&value) => Err(invalid(format!(
            "lightmap_texels_per_metre must be {} to {}",
            TEXELS_PER_METRE_RANGE.start(),
            TEXELS_PER_METRE_RANGE.end()
        ))),
        _ => Ok(()),
    }
}

/// The scene's baked indirect light.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakedLighting {
    /// Asset ID of the `Assets/BakedLighting/<sha>.hdr` texture.
    pub texture: String,
    /// Hex SHA-256 of what the bake read: static transforms, meshes,
    /// materials, lights and sky. A different value means out of date.
    pub inputs: String,
    /// The lightmap layout version the entries' lightmaps were laid out
    /// with; 0 when no entry has one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layout: u32,
    /// The renderers the texture holds, in texture order.
    pub renderers: Vec<BakedRenderer>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Where one static Mesh Renderer's vertices are in the texture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakedRenderer {
    /// The Mesh Renderer component's ID.
    pub component: String,
    /// A digest of the mesh the bake read.
    pub mesh: String,
    pub vertices: u32,
    /// The texel of its first vertex.
    pub offset: u32,
    /// Its lightmap, when its mesh has flat charts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap: Option<BakedLightmap>,
}

/// Where one renderer's lightmap is in the texture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakedLightmap {
    /// The texel of its first row.
    pub offset: u32,
    pub width: u32,
    pub height: u32,
    /// Texels along each of the mesh's axes, which the layout was made for.
    pub density: [f32; 3],
}

// Validated finite.
impl Eq for BakedLightmap {}

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

impl BakedLighting {
    pub fn validate(&self) -> Result<(), SceneError> {
        crate::validate_id(&self.texture)?;
        if self.inputs.len() != 64 || !self.inputs.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid("baked_lighting inputs must be a SHA-256 in hex"));
        }
        if self.renderers.len() > MAX_BAKED_RENDERERS {
            return Err(invalid(format!(
                "baked_lighting holds at most {MAX_BAKED_RENDERERS} renderers"
            )));
        }
        let mut seen = std::collections::HashSet::with_capacity(self.renderers.len());
        for renderer in &self.renderers {
            crate::validate_id(&renderer.component)?;
            if !seen.insert(renderer.component.as_str()) {
                return Err(invalid(format!(
                    "baked_lighting names component {} twice",
                    renderer.component
                )));
            }
            if renderer.mesh.is_empty()
                || renderer.mesh.len() > 64
                || !renderer
                    .mesh
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b':')
            {
                return Err(invalid("baked_lighting mesh digests are short plain text"));
            }
            let end = u64::from(renderer.offset) + u64::from(renderer.vertices);
            if renderer.vertices == 0 || end > MAX_BAKED_TEXELS {
                return Err(invalid(format!(
                    "baked_lighting entry for {} is outside the texture",
                    renderer.component
                )));
            }
            if let Some(map) = &renderer.lightmap {
                let end = u64::from(map.offset) + u64::from(map.width) * u64::from(map.height);
                if map.width == 0
                    || map.height == 0
                    || map.width > 4096
                    || map.height > 4096
                    || end > MAX_BAKED_TEXELS
                    || !map
                        .density
                        .iter()
                        .all(|value| value.is_finite() && *value > 0.0 && *value <= 1.0e6)
                {
                    return Err(invalid(format!(
                        "baked_lighting lightmap for {} is outside the texture",
                        renderer.component
                    )));
                }
            }
        }
        Ok(())
    }

    /// Texels the renderers use.
    pub fn texels(&self) -> u64 {
        self.renderers
            .iter()
            .flat_map(|renderer| {
                let map = renderer.lightmap.map(|map| {
                    u64::from(map.offset) + u64::from(map.width) * u64::from(map.height)
                });
                [u64::from(renderer.offset) + u64::from(renderer.vertices)]
                    .into_iter()
                    .chain(map)
            })
            .max()
            .unwrap_or(0)
    }
}

/// Where a baked renderer's vertices start in the texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakedSpan {
    pub offset: u32,
    pub vertices: u32,
    /// Its lightmap, laid out with [`StaticRows::layout`].
    pub lightmap: Option<BakedLightmap>,
}

/// One static Mesh Renderer's draw row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticRow {
    pub component: Arc<str>,
    /// Its entry in the scene's bake, when it has one.
    pub baked: Option<BakedSpan>,
}

#[derive(Debug, PartialEq, Eq)]
struct StaticTable {
    texture: Option<Arc<str>>,
    layout: u32,
    rows: Vec<Option<StaticRow>>,
}

/// Static Mesh Renderers aligned with projected draw rows. No vector is
/// allocated for a projection without a static renderer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaticRows(Option<Arc<StaticTable>>);

impl StaticRows {
    pub fn row(&self, index: usize) -> Option<&StaticRow> {
        self.0.as_deref()?.rows.get(index)?.as_ref()
    }

    /// The bake's texture asset ID, when the scene has a bake.
    pub fn texture(&self) -> Option<&str> {
        self.0.as_deref()?.texture.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The lightmap layout version of the bake's lightmaps.
    pub fn layout(&self) -> u32 {
        self.0.as_deref().map_or(0, |table| table.layout)
    }

    /// Whether any row has baked light to draw.
    pub fn has_baked(&self) -> bool {
        self.0.as_deref().is_some_and(|table| {
            table.texture.is_some()
                && table
                    .rows
                    .iter()
                    .any(|row| row.as_ref().is_some_and(|row| row.baked.is_some()))
        })
    }

    /// The rows of `kept`, in order: draw rows a frame kept.
    pub fn kept(&self, kept: &[usize]) -> Self {
        let Some(table) = self.0.as_deref() else {
            return Self::default();
        };
        let rows: Vec<_> = kept
            .iter()
            .map(|&slot| table.rows.get(slot).cloned().flatten())
            .collect();
        if rows.iter().all(Option::is_none) {
            return Self::default();
        }
        Self(Some(Arc::new(StaticTable {
            texture: table.texture.clone(),
            layout: table.layout,
            rows,
        })))
    }
}

/// Collects static rows while a projection walks the renderers.
pub struct StaticRowsBuilder<'a> {
    entries: HashMap<&'a str, BakedSpan>,
    texture: Option<Arc<str>>,
    layout: u32,
    rows: Vec<Option<StaticRow>>,
}

impl<'a> StaticRowsBuilder<'a> {
    pub fn new(baked: Option<&'a BakedLighting>) -> Self {
        Self {
            entries: baked
                .map(|baked| {
                    baked
                        .renderers
                        .iter()
                        .map(|renderer| {
                            (
                                renderer.component.as_str(),
                                BakedSpan {
                                    offset: renderer.offset,
                                    vertices: renderer.vertices,
                                    lightmap: renderer.lightmap,
                                },
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
            texture: baked.map(|baked| Arc::from(baked.texture.as_str())),
            layout: baked.map_or(0, |baked| baked.layout),
            rows: Vec::new(),
        }
    }

    /// Record draw row `index` as the static renderer `component`.
    pub fn set(&mut self, index: usize, component: &str) {
        if self.rows.len() <= index {
            self.rows.resize(index + 1, None);
        }
        self.rows[index] = Some(StaticRow {
            component: Arc::from(component),
            baked: self.entries.get(component).copied(),
        });
    }

    pub fn finish(self) -> StaticRows {
        StaticRows((!self.rows.is_empty()).then(|| {
            Arc::new(StaticTable {
                texture: self.texture,
                layout: self.layout,
                rows: self.rows,
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bake() -> BakedLighting {
        BakedLighting {
            texture: "baked".into(),
            inputs: "0".repeat(64),
            renderers: vec![
                BakedRenderer {
                    component: "floor-mesh".into(),
                    mesh: "builtin:cube".into(),
                    vertices: 24,
                    offset: 0,
                    lightmap: None,
                },
                BakedRenderer {
                    component: "wall-mesh".into(),
                    mesh: "0123456789abcdef".into(),
                    vertices: 8,
                    offset: 24,
                    lightmap: None,
                },
            ],
            layout: 0,
        }
    }

    #[test]
    fn baked_lighting_validates_and_rows_find_their_entries() {
        let baked = bake();
        baked.validate().unwrap();
        assert_eq!(baked.texels(), 32);
        let mut twice = baked.clone();
        twice.renderers[1].component = "floor-mesh".into();
        assert!(twice.validate().is_err());
        let mut hash = baked.clone();
        hash.inputs = "xyz".into();
        assert!(hash.validate().is_err());
        let mut outside = baked.clone();
        outside.renderers[0].offset = u32::MAX;
        assert!(outside.validate().is_err());

        let mut builder = StaticRowsBuilder::new(Some(&baked));
        builder.set(2, "wall-mesh");
        builder.set(0, "crate-mesh");
        let rows = builder.finish();
        assert_eq!(rows.texture(), Some("baked"));
        assert!(rows.has_baked());
        assert_eq!(rows.row(0).unwrap().baked, None);
        assert!(rows.row(1).is_none());
        assert_eq!(
            rows.row(2).unwrap().baked,
            Some(BakedSpan {
                offset: 24,
                vertices: 8,
                lightmap: None,
            })
        );
        let kept = rows.kept(&[2, 1]);
        assert_eq!(&*kept.row(0).unwrap().component, "wall-mesh");
        assert!(kept.row(1).is_none());
        assert!(rows.kept(&[1]).is_empty());
        assert!(StaticRowsBuilder::new(None).finish().is_empty());
    }

    fn renderer(id: &str, is_static: bool) -> serde_json::Value {
        serde_json::json!({"id": id, "name": id, "enabled": true, "parent": null,
            "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "components": [{"id": format!("{id}-mesh"), "enabled": true, "type": "mesh_renderer",
                "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1], "static": is_static}]})
    }

    fn scene(baked: Option<&BakedLighting>) -> crate::component_scene::ComponentScene {
        let mut scene = serde_json::json!({"id": "baked", "objects": [
            renderer("floor", true), renderer("crate", false), renderer("wall", true)]});
        if let Some(baked) = baked {
            scene["baked_lighting"] = serde_json::to_value(baked).unwrap();
        }
        let file = serde_json::json!({"format": "rot-scene", "format_version": 23, "scene": scene});
        crate::component_scene::ComponentScene::read_json(file.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn baked_lighting_reaches_static_draw_rows_and_saves_only_when_set() {
        use crate::component_scene::ComponentSession;
        use crate::draw_frame::ComponentDrawPlan;
        let mut baked = bake();
        baked.renderers.push(BakedRenderer {
            component: "crate-mesh".into(),
            mesh: "builtin:cube".into(),
            vertices: 24,
            offset: 32,
            lightmap: None,
        });
        let plain = scene(None);
        let mut written = Vec::new();
        plain.write_json(&mut written).unwrap();
        assert!(!String::from_utf8(written)
            .unwrap()
            .contains("baked_lighting"));

        let frame =
            ComponentDrawPlan::build_initial_frame(&scene(Some(&baked)), 0, &Default::default())
                .unwrap();
        let rows = frame.hierarchy().unwrap().static_rows();
        assert_eq!(rows.texture(), Some("baked"));
        assert_eq!(
            rows.row(0).unwrap().baked,
            Some(BakedSpan {
                offset: 0,
                vertices: 24,
                lightmap: None,
            })
        );
        // Only static renderers take their entries; a moving one has none.
        assert!(rows.row(1).is_none());
        assert_eq!(&*rows.row(2).unwrap().component, "wall-mesh");
        let unbaked =
            ComponentDrawPlan::build_initial_frame(&plain, 0, &Default::default()).unwrap();
        assert!(!unbaked.hierarchy().unwrap().static_rows().has_baked());

        let mut session = ComponentSession::new(plain).unwrap();
        let revision = session.set_baked_lighting(0, Some(baked.clone())).unwrap();
        assert_eq!(revision, 1);
        session.label_edit(0, "Bake Lighting");
        assert_eq!(session.history_label(true), Some("Bake Lighting"));
        assert_eq!(
            session
                .set_baked_lighting(revision, Some(baked.clone()))
                .unwrap(),
            revision,
            "the same bake is not a new edit"
        );
        let mut written = Vec::new();
        session.scene().write_json(&mut written).unwrap();
        let read = crate::component_scene::ComponentScene::read_json(written.as_slice()).unwrap();
        assert_eq!(read.baked_lighting.as_ref(), Some(&baked));
        let undone = session.undo(revision).unwrap();
        assert_eq!(session.scene().baked_lighting, None);
        let mut invalid = baked;
        invalid.inputs.clear();
        assert!(session.set_baked_lighting(undone, Some(invalid)).is_err());
        assert_eq!(session.revision(), undone);
    }

    #[test]
    fn baked_lightmaps_validate_count_and_texels_per_metre_is_one_undo_step() {
        use crate::component_scene::ComponentSession;
        let mut baked = bake();
        baked.layout = 1;
        baked.renderers[1].lightmap = Some(BakedLightmap {
            offset: 32,
            width: 10,
            height: 4,
            density: [4.0, 0.5, 2.0],
        });
        baked.validate().unwrap();
        assert_eq!(baked.texels(), 72);
        let written = serde_json::to_string(&baked).unwrap();
        assert!(
            written.contains(
                r#""lightmap":{"offset":32,"width":10,"height":4,"density":[4.0,0.5,2.0]}"#
            ),
            "{written}"
        );
        assert_eq!(
            serde_json::from_str::<BakedLighting>(&written).unwrap(),
            baked
        );
        // A bake from before lightmaps reads with none.
        let old = r#"{"texture":"t","inputs":"0000000000000000000000000000000000000000000000000000000000000000","renderers":[{"component":"c","mesh":"m","vertices":4,"offset":0}]}"#;
        let old: BakedLighting = serde_json::from_str(old).unwrap();
        assert_eq!((old.layout, old.renderers[0].lightmap), (0, None));
        for broken in [
            BakedLightmap {
                offset: u32::MAX,
                width: 10,
                height: 4,
                density: [1.0; 3],
            },
            BakedLightmap {
                offset: 0,
                width: 0,
                height: 4,
                density: [1.0; 3],
            },
            BakedLightmap {
                offset: 0,
                width: 1,
                height: 4,
                density: [f32::NAN, 1.0, 1.0],
            },
        ] {
            let mut bad = baked.clone();
            bad.renderers[0].lightmap = Some(broken);
            assert!(bad.validate().is_err(), "{broken:?}");
        }

        let mut session = ComponentSession::new(scene(None)).unwrap();
        assert_eq!(session.scene().texels_per_metre(), DEFAULT_TEXELS_PER_METRE);
        assert!(session.set_lightmap_texels_per_metre(0, Some(0)).is_err());
        assert!(session.set_lightmap_texels_per_metre(0, Some(65)).is_err());
        let revision = session.set_lightmap_texels_per_metre(0, Some(16)).unwrap();
        assert_eq!(revision, 1);
        assert_eq!(session.scene().texels_per_metre(), 16);
        let mut written = Vec::new();
        session.scene().write_json(&mut written).unwrap();
        assert!(String::from_utf8_lossy(&written).contains(r#""lightmap_texels_per_metre": 16"#));
        let undone = session.undo(revision).unwrap();
        assert_eq!(session.scene().lightmap_texels_per_metre, None);
        assert_eq!(
            session.set_lightmap_texels_per_metre(undone, None).unwrap(),
            undone
        );
    }
}
