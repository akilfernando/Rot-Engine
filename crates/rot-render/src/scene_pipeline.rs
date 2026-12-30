use super::*;
use rot_scene::AlphaMode;
use std::sync::OnceLock;

const VARIANT_COUNT: usize = 32;

#[derive(Clone)]
pub(super) struct ScenePipelines(Arc<PipelineBank>);

struct PipelineBank {
    /// Filled up front, or on first use when `lazy` holds how to make them.
    eager: [OnceLock<wgpu::RenderPipeline>; VARIANT_COUNT],
    lazy: Option<(PipelineFactory, VertexAttributes)>,
    painted: Option<PaintedBank>,
    /// Whether its material function reads the opaque scene's depth, so a
    /// blended draw with it needs the scene pass split.
    reads_depth: bool,
}

/// The surface shader's scene depth binding as written, for one sample.
const SCENE_DEPTH_SINGLE: &str = "var scene_depth_texture: texture_depth_2d;";
/// The same binding for a multisampled target.
const SCENE_DEPTH_MULTI: &str = "var scene_depth_texture: texture_depth_multisampled_2d;";

/// A source with its scene depth binding declared for `sample_count`, so
/// it matches the pipeline layout of that count. Sources without the
/// binding are returned unchanged.
pub(super) fn with_depth_declaration(source: &str, sample_count: u32) -> std::borrow::Cow<'_, str> {
    if sample_count > 1 && source.contains(SCENE_DEPTH_SINGLE) {
        source
            .replacen(SCENE_DEPTH_SINGLE, SCENE_DEPTH_MULTI, 1)
            .into()
    } else {
        source.into()
    }
}

struct PaintedBank {
    factory: PipelineFactory,
    attributes: VertexAttributes,
    variants: [OnceLock<wgpu::RenderPipeline>; VARIANT_COUNT],
}

impl ScenePipelines {
    pub(super) fn for_mesh(
        &self,
        mesh: &GpuMesh,
        double_sided: bool,
        alpha_mode: AlphaMode,
    ) -> &wgpu::RenderPipeline {
        self.pipeline(Self::warm_key(mesh, double_sided, alpha_mode))
    }

    /// Which pipeline a draw of this mesh uses, for preparing it ahead.
    pub(super) fn warm_key(mesh: &GpuMesh, double_sided: bool, alpha_mode: AlphaMode) -> WarmKey {
        Self::warm_key_for(MeshLayout::of_gpu(mesh), double_sided, alpha_mode)
    }

    /// The same for a mesh that may not have been uploaded yet.
    pub(super) fn warm_key_for(
        layout: MeshLayout,
        double_sided: bool,
        alpha_mode: AlphaMode,
    ) -> WarmKey {
        WarmKey {
            variant: PipelineVariant::for_layout(layout, double_sided, alpha_mode).0,
            painted: layout.colors,
        }
    }

    /// Compile a pipeline before the first draw that needs it.
    pub(super) fn warm(&self, key: WarmKey) {
        self.pipeline(key);
    }

    /// Whether a pipeline is compiled, without waiting for it.
    pub(super) fn is_warm(&self, key: WarmKey) -> bool {
        let slots = match &self.0.painted {
            Some(painted) if key.painted => &painted.variants,
            _ => &self.0.eager,
        };
        slots[key.variant].get().is_some()
    }

    fn pipeline(&self, key: WarmKey) -> &wgpu::RenderPipeline {
        let variant = PipelineVariant(key.variant);
        if key.painted {
            if let Some(painted) = &self.0.painted {
                return painted.variants[variant.0]
                    .get_or_init(|| painted.factory.create(variant, "vs", &painted.attributes));
            }
        }
        self.0.eager[variant.0].get_or_init(|| {
            let (factory, attributes) = self.0.lazy.as_ref().expect("an eager bank is full");
            factory.create(variant, "vs_white", attributes)
        })
    }

    /// Whether its material function reads the opaque scene's depth.
    pub(super) fn reads_depth(&self) -> bool {
        self.0.reads_depth
    }

    /// Whether two handles are the same bank.
    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[cfg(test)]
    pub(super) fn built_variant_count(&self) -> usize {
        self.0
            .eager
            .iter()
            .filter(|slot| slot.get().is_some())
            .count()
    }

    #[cfg(test)]
    pub(super) fn painted_variant_count(&self) -> usize {
        self.0.painted.as_ref().map_or(0, |painted| {
            painted
                .variants
                .iter()
                .filter(|slot| slot.get().is_some())
                .count()
        })
    }
}

/// One pipeline of a bank: its variant bits and whether the mesh is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct WarmKey {
    variant: usize,
    painted: bool,
}

/// Which optional vertex attributes a mesh has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MeshLayout {
    uvs: bool,
    tangents: bool,
    skin: bool,
    colors: bool,
}

impl MeshLayout {
    pub(super) fn of(mesh: &rot_assets::Mesh) -> Self {
        let whole = |count: Option<usize>| count == Some(mesh.vertices.len());
        Self {
            uvs: mesh.texcoords.is_some(),
            tangents: mesh.tangents.is_some(),
            skin: whole(mesh.skin_joints.as_ref().map(Vec::len))
                && whole(mesh.skin_weights.as_ref().map(Vec::len)),
            colors: mesh.colors.is_some(),
        }
    }

    pub(super) fn of_gpu(mesh: &GpuMesh) -> Self {
        Self {
            uvs: mesh.uvs.is_some(),
            tangents: mesh.tangents.is_some(),
            skin: mesh.skin.is_some(),
            colors: mesh.has_colors,
        }
    }
}

#[derive(Clone, Copy)]
struct PipelineVariant(usize);

impl PipelineVariant {
    const SKIN: usize = 1 << 0;
    const TANGENT: usize = 1 << 1;
    const UV: usize = 1 << 2;
    const DOUBLE_SIDED: usize = 1 << 3;
    const BLEND: usize = 1 << 4;

    fn for_layout(layout: MeshLayout, double_sided: bool, alpha_mode: AlphaMode) -> Self {
        Self(
            usize::from(layout.skin) * Self::SKIN
                + usize::from(layout.tangents) * Self::TANGENT
                + usize::from(layout.uvs) * Self::UV
                + usize::from(double_sided) * Self::DOUBLE_SIDED
                + usize::from(alpha_mode == AlphaMode::Blend) * Self::BLEND,
        )
    }

    fn has(self, flag: usize) -> bool {
        self.0 & flag != 0
    }
}

struct VertexAttributes {
    mesh: Vec<wgpu::VertexAttribute>,
    uv: Vec<wgpu::VertexAttribute>,
    tangent: Vec<wgpu::VertexAttribute>,
    skin: Vec<wgpu::VertexAttribute>,
}

impl VertexAttributes {
    fn for_entry(module: Option<&wgpu::naga::Module>, vertex_entry: &str) -> Self {
        // Avoid feeding undeclared attributes to built-in and custom shaders.
        let locations = module.map(|module| {
            let mut locations = BTreeSet::new();
            if let Some(entry) = module.entry_points.iter().find(|entry| {
                entry.name == vertex_entry && entry.stage == wgpu::naga::ShaderStage::Vertex
            }) {
                for argument in &entry.function.arguments {
                    if let Some(wgpu::naga::Binding::Location { location, .. }) = argument.binding {
                        locations.insert(location);
                    } else if let wgpu::naga::TypeInner::Struct { ref members, .. } =
                        module.types[argument.ty].inner
                    {
                        for member in members {
                            if let Some(wgpu::naga::Binding::Location { location, .. }) =
                                member.binding
                            {
                                locations.insert(location);
                            }
                        }
                    }
                }
            }
            locations
        });
        let used = |attributes: &[wgpu::VertexAttribute]| {
            attributes
                .iter()
                .copied()
                .filter(|attribute| {
                    locations
                        .as_ref()
                        .is_none_or(|locations| locations.contains(&attribute.shader_location))
                })
                .collect()
        };
        Self {
            mesh: used(&[
                MESH_POSITION_ATTRIBUTE,
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: std::mem::offset_of!(Vertex, normal) as u64,
                    shader_location: 1,
                },
                MESH_COLOR_ATTRIBUTE,
            ]),
            uv: used(&wgpu::vertex_attr_array![2=>Float32x2]),
            tangent: used(&wgpu::vertex_attr_array![3=>Float32x4]),
            skin: used(&wgpu::vertex_attr_array![4=>Uint16x4,5=>Float32x4]),
        }
    }
}

#[derive(Clone)]
struct PipelineFactory {
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    sample_count: u32,
    format: wgpu::TextureFormat,
    polygon_mode: wgpu::PolygonMode,
    force_no_cull: bool,
    builtin: bool,
    /// Blended draws mark the pixels whose shading a material position
    /// function moves to the opaque surface behind: they draw back faces
    /// only and untested, so each pixel inside the mesh's outline shades
    /// once, with the camera outside the mesh or inside it.
    volume: bool,
    /// Draws what a surface mirrors, for `screen_reflections`: one sample,
    /// no depth of its own and nothing blended.
    mirror: bool,
}

impl PipelineFactory {
    fn create(
        &self,
        variant: PipelineVariant,
        vertex_entry: &str,
        attributes: &VertexAttributes,
    ) -> wgpu::RenderPipeline {
        let alpha_blend = variant.has(PipelineVariant::BLEND);
        let double_sided = variant.has(PipelineVariant::DOUBLE_SIDED);
        let volume = self.volume && alpha_blend;
        let stride = |flag, size| if variant.has(flag) { size as u64 } else { 0 };
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if self.mirror {
                    "Screen Reflections surfaces"
                } else if alpha_blend {
                    "Rot Engine blended depth-tested instanced meshes"
                } else {
                    "Rot Engine shared depth-tested instanced meshes"
                }),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some(vertex_entry),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &attributes.mesh,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: stride(PipelineVariant::UV, size_of::<[f32; 2]>()),
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &attributes.uv,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: stride(PipelineVariant::TANGENT, size_of::<[f32; 4]>()),
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &attributes.tangent,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: stride(PipelineVariant::SKIN, size_of::<SkinVertex>()),
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &attributes.skin,
                        }),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(if double_sided && self.builtin {
                        "fs_double_sided"
                    } else {
                        "fs"
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: alpha_blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: if volume {
                        Some(wgpu::Face::Front)
                    } else {
                        (!double_sided && !self.force_no_cull).then_some(wgpu::Face::Back)
                    },
                    polygon_mode: self.polygon_mode,
                    ..Default::default()
                },
                depth_stencil: (!self.mirror).then(|| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!alpha_blend),
                    depth_compare: Some(if volume {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.sample_count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
    }
}

pub(super) fn scene_pipeline_format_mode(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    sample_count: u32,
    format: wgpu::TextureFormat,
    polygon_mode: wgpu::PolygonMode,
    force_no_cull: bool,
) -> ScenePipelines {
    let builtin = source == default_shader() || source == surface_shader();
    let factory = PipelineFactory {
        device: device.clone(),
        layout: layout.clone(),
        shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Rot Engine refreshable scene shader"),
            source: wgpu::ShaderSource::Wgsl(with_depth_declaration(source, sample_count)),
        }),
        sample_count,
        format,
        polygon_mode,
        force_no_cull,
        builtin,
        volume: false,
        mirror: false,
    };
    let module = wgpu::naga::front::wgsl::parse_str(source).ok();
    let eager_entry = if builtin { "vs_white" } else { "vs" };
    let eager_attributes = VertexAttributes::for_entry(module.as_ref(), eager_entry);
    let eager = std::array::from_fn(|key| {
        OnceLock::from(factory.create(PipelineVariant(key), eager_entry, &eager_attributes))
    });
    // Keep custom shaders fully eager so validation can reject a bad
    // candidate before publication. Built-in painted variants are compiled
    // at most once per stream/culling/blending key and shared across clones.
    let painted = builtin.then(|| PaintedBank {
        factory,
        attributes: VertexAttributes::for_entry(module.as_ref(), "vs"),
        variants: std::array::from_fn(|_| OnceLock::new()),
    });
    ScenePipelines(Arc::new(PipelineBank {
        eager,
        lazy: None,
        painted,
        reads_depth: false,
    }))
}

/// A bank for a variation of the built-in surface shader whose every
/// variant compiles on first use: a material's surface function is drawn
/// with one or two variants, not thirty-two.
pub(super) fn scene_pipeline_lazy(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    sample_count: u32,
    format: wgpu::TextureFormat,
    reads_depth: bool,
    volume: bool,
) -> ScenePipelines {
    let factory = PipelineFactory {
        device: device.clone(),
        layout: layout.clone(),
        shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Rot Engine material surface shader"),
            source: wgpu::ShaderSource::Wgsl(with_depth_declaration(source, sample_count)),
        }),
        sample_count,
        format,
        polygon_mode: wgpu::PolygonMode::Fill,
        force_no_cull: false,
        builtin: true,
        volume,
        mirror: false,
    };
    lazy_bank(factory, source, reads_depth)
}

/// The bank of a pass that writes what surfaces mirror for a scene of
/// `scene_samples`, whose depth it reads.
pub(super) fn mirror_bank(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    scene_samples: u32,
    format: wgpu::TextureFormat,
) -> ScenePipelines {
    let factory = PipelineFactory {
        device: device.clone(),
        layout: layout.clone(),
        shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Screen Reflections surface shader"),
            source: wgpu::ShaderSource::Wgsl(with_depth_declaration(source, scene_samples)),
        }),
        sample_count: 1,
        format,
        polygon_mode: wgpu::PolygonMode::Fill,
        force_no_cull: false,
        builtin: true,
        volume: false,
        mirror: true,
    };
    lazy_bank(factory, source, true)
}

fn lazy_bank(factory: PipelineFactory, source: &str, reads_depth: bool) -> ScenePipelines {
    let module = wgpu::naga::front::wgsl::parse_str(source).ok();
    ScenePipelines(Arc::new(PipelineBank {
        eager: std::array::from_fn(|_| OnceLock::new()),
        lazy: Some((
            factory.clone(),
            VertexAttributes::for_entry(module.as_ref(), "vs_white"),
        )),
        painted: Some(PaintedBank {
            factory,
            attributes: VertexAttributes::for_entry(module.as_ref(), "vs"),
            variants: std::array::from_fn(|_| OnceLock::new()),
        }),
        reads_depth,
    }))
}
