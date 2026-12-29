//! Per-view mesh LOD selection from authored render geometry.
use crate::{frustum, lod_fade::Share, object_mesh, primitives};
use glam::{Mat4, Vec3};
use rot_assets::Mesh;
use rot_scene::{
    component_scene::{Geometry, MeshLodLevel},
    Object, Primitive,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) type MeshBoundsCache<'a> = BTreeMap<&'a str, Option<(Vec3, Vec3)>>;

#[derive(Clone, Copy)]
pub(super) struct EffectiveGeometry<'a> {
    pub asset: Option<&'a str>,
    pub primitive: Option<Primitive>,
    pub mesh: Option<&'a Arc<Mesh>>,
}

impl<'a> EffectiveGeometry<'a> {
    pub fn base(object: &'a Object, meshes: &'a BTreeMap<String, Arc<Mesh>>) -> Self {
        Self {
            asset: object.mesh.as_deref(),
            primitive: object.mesh.is_none().then_some(object.primitive).flatten(),
            mesh: object_mesh(object, meshes),
        }
    }

    /// Whether this is the object's own geometry, not a level of detail.
    pub fn is_base_of(self, object: &Object) -> bool {
        self.asset == object.mesh.as_deref()
            && self.primitive == object.mesh.is_none().then_some(object.primitive).flatten()
    }

    pub fn from_level(geometry: &'a Geometry, meshes: &'a BTreeMap<String, Arc<Mesh>>) -> Self {
        match geometry {
            Geometry::Cube => Self {
                asset: None,
                primitive: None,
                mesh: None,
            },
            Geometry::Primitive { shape } => Self {
                asset: None,
                primitive: Some(*shape),
                mesh: Some(rot_scene::builtin_mesh(*shape)),
            },
            Geometry::Imported { asset } => Self {
                asset: Some(asset),
                primitive: None,
                mesh: meshes.get(asset),
            },
        }
    }

    pub fn bounds(self, cache: &mut MeshBoundsCache<'a>) -> (Vec3, Vec3) {
        match (self.asset, self.mesh, self.primitive) {
            (Some(id), Some(mesh), _) => cache
                .entry(id)
                .or_insert_with(|| frustum::mesh_local_bounds(mesh))
                .unwrap_or(primitives::CUBE_BOUNDS),
            (_, _, Some(primitive)) => primitives::builtin_bounds(primitive),
            _ => primitives::CUBE_BOUNDS,
        }
    }

    fn is_available(self) -> bool {
        self.asset.is_none() || self.mesh.is_some()
    }
}

/// How far past a level's screen height an object must go before the level
/// it shows changes, as a share of that height.
pub(super) const MARGIN: f32 = 0.1;

/// Where an object's height on screen puts it among its levels, 0 being its
/// own geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    /// The share of the view's height it covers, LOD bias included; none
    /// when it reaches the near plane.
    pub height: Option<f32>,
    /// The level for that height alone.
    pub level: usize,
    /// The finest and coarsest levels a view that already shows one keeps.
    pub kept: [usize; 2],
    /// How many levels the renderer has after its own geometry.
    pub levels: usize,
}

impl Wanted {
    fn new(height: Option<f32>, levels: &[MeshLodLevel]) -> Self {
        let below = |share: f32| {
            height.map_or(0, |height| {
                levels
                    .iter()
                    .take_while(|level| height < level.screen_height * share)
                    .count()
            })
        };
        Self {
            height,
            level: below(1.0),
            kept: [below(1.0 - MARGIN), below(1.0 + MARGIN)],
            levels: levels.len(),
        }
    }
}

/// The level to draw and, while it fades in, the one it replaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Choice {
    pub level: usize,
    pub leaving: Option<Leaving>,
}

/// The level an object fades from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Leaving {
    pub level: usize,
    /// The pixels of the level it fades to.
    pub arriving: Share,
}

pub(super) struct Selected<'a> {
    pub geometry: EffectiveGeometry<'a>,
    /// The union of the available levels' local bounds.
    pub bounds: Option<[Vec3; 2]>,
    /// The geometry it fades from and the share `geometry` has.
    pub leaving: Option<(EffectiveGeometry<'a>, Share)>,
}

/// Returns the effective asset and the union of the available local bounds,
/// for a view that does not remember what it showed.
pub(super) fn select<'a>(
    object: &'a Object,
    levels: &'a [MeshLodLevel],
    meshes: &'a BTreeMap<String, Arc<Mesh>>,
    clip_from_local: Mat4,
    bias: f32,
    cache: &mut MeshBoundsCache<'a>,
) -> (EffectiveGeometry<'a>, Option<[Vec3; 2]>) {
    let selected = select_with(
        object,
        levels,
        meshes,
        clip_from_local,
        bias,
        cache,
        |wanted| Choice {
            level: wanted.level,
            leaving: None,
        },
    );
    (selected.geometry, selected.bounds)
}

/// [`select`], with the level taken from `choose`. Missing levels prefer the
/// nearest available level, finer first at a tie.
pub(super) fn select_with<'a>(
    object: &'a Object,
    levels: &'a [MeshLodLevel],
    meshes: &'a BTreeMap<String, Arc<Mesh>>,
    clip_from_local: Mat4,
    bias: f32,
    cache: &mut MeshBoundsCache<'a>,
    choose: impl FnOnce(Wanted) -> Choice,
) -> Selected<'a> {
    let base = EffectiveGeometry::base(object, meshes);
    let variants = || {
        std::iter::once(base).chain(
            levels
                .iter()
                .map(|level| EffectiveGeometry::from_level(&level.geometry, meshes)),
        )
    };
    let Some([lo, hi]) = union_bounds(variants(), cache) else {
        return Selected {
            geometry: base,
            bounds: None,
            leaving: None,
        };
    };
    let height = projected_height(clip_from_local, lo, hi).map(|height| height * bias);
    let choice = choose(Wanted::new(height, levels));
    let nearest = |level: usize| {
        variants()
            .enumerate()
            .filter(|(_, geometry)| geometry.is_available())
            .min_by_key(|(index, _)| (index.abs_diff(level), *index))
            .map_or(base, |(_, geometry)| geometry)
    };
    let geometry = nearest(choice.level);
    Selected {
        geometry,
        bounds: Some([lo, hi]),
        // Two levels may draw the same mesh, one of them while its own is
        // missing.
        leaving: choice
            .leaving
            .map(|leaving| (nearest(leaving.level), leaving.arriving))
            .filter(|(from, _)| {
                (from.asset, from.primitive) != (geometry.asset, geometry.primitive)
            }),
    }
}

pub(super) fn level_bounds<'a>(
    levels: &'a [MeshLodLevel],
    meshes: &'a BTreeMap<String, Arc<Mesh>>,
    cache: &mut MeshBoundsCache<'a>,
) -> Option<[Vec3; 2]> {
    union_bounds(
        levels
            .iter()
            .map(|level| EffectiveGeometry::from_level(&level.geometry, meshes)),
        cache,
    )
}

fn union_bounds<'a>(
    variants: impl Iterator<Item = EffectiveGeometry<'a>>,
    cache: &mut MeshBoundsCache<'a>,
) -> Option<[Vec3; 2]> {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for geometry in variants.filter(|geometry| geometry.is_available()) {
        let (center, extent) = geometry.bounds(cache);
        lo = lo.min(center - extent);
        hi = hi.max(center + extent);
    }
    (lo.is_finite() && hi.is_finite()).then_some([lo, hi])
}

fn projected_height(clip_from_local: Mat4, lo: Vec3, hi: Vec3) -> Option<f32> {
    let mut bottom = f32::INFINITY;
    let mut top = f32::NEG_INFINITY;
    for x in [lo.x, hi.x] {
        for y in [lo.y, hi.y] {
            for z in [lo.z, hi.z] {
                let clip = clip_from_local * Vec3::new(x, y, z).extend(1.0);
                if !clip.is_finite() || clip.w <= 0.0 || clip.z <= 0.0 {
                    return None;
                }
                let vertical = clip.y / clip.w;
                bottom = bottom.min(vertical);
                top = top.max(vertical);
            }
        }
    }
    let height = (top - bottom) * 0.5;
    height.is_finite().then_some(height)
}

#[cfg(test)]
pub(super) fn verify_vulkan(device: &wgpu::Device, queue: &wgpu::Queue) {
    use crate::*;
    use rot_scene::MeshLodRows;

    let vertices = b"v -0.5 -0.5 0\nv 0.5 -0.5 0\nv 0.5 0.5 0\nv -0.5 0.5 0\n";
    let mesh = |faces: &[u8]| {
        Arc::new(rot_assets::parse_obj(&[vertices.as_slice(), faces].concat()).unwrap())
    };
    let meshes = BTreeMap::from([
        ("quad".into(), mesh(b"f 1 2 3\nf 1 3 4\n")),
        ("triangle".into(), mesh(b"f 1 2 4\n")),
    ]);
    let mut scene = Scene::empty("lod-vulkan");
    let mut object = Object::cube("prop", None);
    object.mesh = Some("quad".into());
    scene.objects.push(object);
    let lod_rows = MeshLodRows::new(vec![Some(rot_scene::MeshLods::new(&[MeshLodLevel {
        screen_height: 0.3,
        geometry: Geometry::Imported {
            asset: "triangle".into(),
        },
    }]))]);
    let context = egui::Context::default();
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(Resources::new(device, queue, COLOR, 1));
    for (distance, enabled, expected_key, expected_triangles) in [
        (1., true, "quad", 2),
        (3., true, "triangle", 1),
        (3., false, "quad", 2),
    ] {
        context
            .run_pass(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        material_probe::complete_submitted_assets(device, queue, &context, &mut resources);
        let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 256. / 192., 0.1, 100.);
        let view = Mat4::look_at_rh(Vec3::new(0., 0., distance), Vec3::ZERO, Vec3::Y);
        let vp = projection * view;
        let draw = DrawScene {
            lod_rows: enabled.then_some(&lod_rows),
            ..DrawScene::from(&scene)
        };
        let result = build_draw_groups::<false>(
            &draw,
            &scene,
            &meshes,
            &BTreeMap::new(),
            &[],
            false,
            vp,
            [0., 0., distance, 1.],
            false,
        );
        assert_eq!(result.groups[0].key.as_deref(), Some(expected_key));
        assert_eq!(result.triangles, expected_triangles);
        let callback = SceneCallback {
            motion: None,
            flares: None,
            underwater: None,
            velocity: None,
            particles: None,
            background: None,
            skin_matrices: Vec::new(),
            sky: None,
            sky_image: None,
            reflection_probes: Default::default(),
            light_probes: Default::default(),
            baked_lighting: Default::default(),
            fog: None,
            post_process: None,
            post_extras: Default::default(),
            shading_mode: ShadingMode::Lit,
            screen_color: None,
            inv_camera: vp.inverse().to_cols_array(),
            show_editor_grid: false,
            groups: result.groups,
            camera: vp.to_cols_array(),
            cluster_camera: ClusterCamera::default(),
            camera_view: view.to_cols_array(),
            camera_projection: projection.to_cols_array(),
            camera_eye_mode: [0., 0., distance, 1.],
            display: rot_scene::DisplayProfile::LegacySdr,
            lighting: PackedLighting::legacy(),
            size: egui::vec2(256., 192.),
            cpu_us: 0.,
            culled_objects: result.culled_objects,
            shadow: None,
            context: context.clone(),
            receipt: FrameReceipt::default(),
            prepared: std::sync::atomic::AtomicBool::new(false),
            debug_lines: None,
            quality: Default::default(),
            fixed_size: None,
            shadow_distance: None,
            wind: [0.0; 4],
        };
        let pixels = selection_probe::render(device, queue, &mut resources, &callback, COLOR);
        let sample = |point: Vec3| {
            let ndc = vp.project_point3(point);
            let x = ((ndc.x + 1.) * 128.) as usize;
            let y = ((1. - ndc.y) * 96.) as usize;
            pixels[(y * 256 + x) * 4]
        };
        let bottom_left = sample(Vec3::new(-0.28, -0.28, 0.));
        let top_right = sample(Vec3::new(0.28, 0.28, 0.));
        assert!(
            i16::from(bottom_left) > 100,
            "{expected_key}: {bottom_left}"
        );
        if expected_key == "triangle" {
            assert!(
                i16::from(bottom_left) - i16::from(top_right) > 50,
                "far missing corner: {top_right}"
            );
        } else {
            assert!(
                top_right.abs_diff(bottom_left) <= 2,
                "near/control quad corner: {top_right}"
            );
        }
    }
}

/// The `auto-lod` sample: its rock model generates two LOD meshes on import,
/// and the far rock draws fewer triangles than the near one on Vulkan.
#[cfg(test)]
pub(super) fn verify_sample(device: &wgpu::Device, queue: &wgpu::Queue) {
    use crate::*;
    use std::{fs, path::Path};

    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/auto-lod");
    let project = tempfile::tempdir().unwrap();
    fs::create_dir(project.path().join("Assets")).unwrap();
    for name in ["Rock.glb", "Rock.glb.rotmeta"] {
        fs::copy(
            sample.join("Assets").join(name),
            project.path().join("Assets").join(name),
        )
        .unwrap();
    }
    let (store, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let meshes = store.mesh_snapshots();
    let scene = rot_scene::component_scene::ComponentScene::read_json(
        fs::File::open(sample.join("auto-lod.scene.json")).unwrap(),
    )
    .unwrap();
    let frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let rock = store
        .model("lod-rock")
        .unwrap()
        .nodes
        .values()
        .find(|node| node.name == "Rock")
        .unwrap();
    let base = rock.mesh_id.clone().unwrap();
    let coarsest = rock.lod_mesh_ids.last().unwrap().clone();
    let triangles = |id: &str| meshes[id].indices.len() / 3;
    assert!(triangles(&coarsest) * 3 < triangles(&base));

    let context = egui::Context::default();
    let mut resources = egui_wgpu::CallbackResources::default();
    resources.insert(Resources::new(device, queue, COLOR, 1));
    context
        .run_pass(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    material_probe::complete_submitted_assets(device, queue, &context, &mut resources);
    let eye = Vec3::new(0., 1., 6.);
    let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_4, 256. / 192., 0.1, 200.);
    let view = Mat4::look_at_rh(eye, Vec3::new(0., 0., -20.), Vec3::Y);
    let vp = projection * view;
    let result = build_draw_groups::<false>(
        &DrawScene::from_frame(&frame),
        frame.scene(),
        &meshes,
        &BTreeMap::new(),
        &[],
        false,
        vp,
        eye.extend(1.).to_array(),
        false,
    );
    let drawn = |id: &str| {
        result
            .groups
            .iter()
            .filter(|group| group.key.as_deref() == Some(id))
            .map(|group| group.visible_range.len())
            .sum::<usize>()
    };
    // The near rock keeps the full mesh; the far rock uses LOD 2.
    assert_eq!(drawn(&base), 1, "near rock");
    assert_eq!(drawn(&coarsest), 1, "far rock");
    assert_eq!(
        result.triangles as usize,
        triangles(&base) + triangles(&coarsest) + 12,
        "rocks and the ground"
    );
    let callback = SceneCallback {
        motion: None,
        flares: None,
        underwater: None,
        velocity: None,
        particles: None,
        background: None,
        skin_matrices: Vec::new(),
        sky: None,
        sky_image: None,
        reflection_probes: Default::default(),
        light_probes: Default::default(),
        baked_lighting: Default::default(),
        fog: None,
        post_process: None,
        post_extras: Default::default(),
        shading_mode: ShadingMode::Lit,
        screen_color: None,
        inv_camera: vp.inverse().to_cols_array(),
        show_editor_grid: false,
        groups: result.groups,
        camera: vp.to_cols_array(),
        cluster_camera: ClusterCamera::default(),
        camera_view: view.to_cols_array(),
        camera_projection: projection.to_cols_array(),
        camera_eye_mode: eye.extend(1.).to_array(),
        display: rot_scene::DisplayProfile::LegacySdr,
        lighting: PackedLighting::legacy(),
        size: egui::vec2(256., 192.),
        cpu_us: 0.,
        culled_objects: result.culled_objects,
        shadow: None,
        context: context.clone(),
        receipt: FrameReceipt::default(),
        prepared: std::sync::atomic::AtomicBool::new(false),
        debug_lines: None,
        quality: Default::default(),
        fixed_size: None,
        shadow_distance: None,
        wind: [0.0; 4],
    };
    let pixels = selection_probe::render(device, queue, &mut resources, &callback, COLOR);
    let sample = |point: Vec3| {
        let ndc = vp.project_point3(point);
        let x = ((ndc.x + 1.) * 128.) as usize;
        let y = ((1. - ndc.y) * 96.) as usize;
        let at = (y * 256 + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    let background = sample(Vec3::new(0., 30., -150.));
    for (name, centre) in [
        ("near", Vec3::new(-1.2, 0., 0.)),
        ("far", Vec3::new(4., 0., -60.)),
    ] {
        let rock = sample(centre);
        let difference: i32 = rock
            .iter()
            .zip(background)
            .map(|(a, b)| (i32::from(*a) - i32::from(b)).abs())
            .sum();
        assert!(
            difference > 30,
            "{name} rock not drawn: {rock:?} on {background:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_draw_groups, DrawScene};
    use rot_scene::{MeshLodRows, Scene};

    fn level(screen_height: f32, geometry: Geometry) -> MeshLodLevel {
        MeshLodLevel {
            screen_height,
            geometry,
        }
    }

    #[test]
    fn mesh_lod_projection_is_strict_and_handles_missing_levels_and_near_plane() {
        let mut object = Object::cube("grass", None);
        object.primitive = Some(Primitive::Sphere);
        let levels = [
            level(
                0.5,
                Geometry::Imported {
                    asset: "missing".into(),
                },
            ),
            level(
                0.25,
                Geometry::Primitive {
                    shape: Primitive::TriangularPrism,
                },
            ),
        ];
        let projection = Mat4::orthographic_rh(-1., 1., -1., 1., 0.1, 100.0);
        let shifted = |distance: f32, scale| {
            projection
                * Mat4::from_translation(Vec3::new(0., 0., -distance))
                * Mat4::from_scale(Vec3::splat(scale))
        };
        let meshes = BTreeMap::new();
        let mut cache = MeshBoundsCache::new();
        let mut biased = |clip, bias| {
            select(&object, &levels, &meshes, clip, bias, &mut cache)
                .0
                .primitive
        };
        // A quality level's LOD bias scales the height on screen: below 1
        // changes to the coarser mesh sooner, above 1 keeps the finer one.
        assert_eq!(
            biased(shifted(2., 1.), 0.25),
            Some(Primitive::TriangularPrism)
        );
        assert_eq!(biased(shifted(2., 0.4), 4.0), Some(Primitive::Sphere));
        let mut selected = |clip| biased(clip, 1.0);
        assert_eq!(selected(shifted(2., 1.)), Some(Primitive::Sphere));
        assert_eq!(
            selected(shifted(20., 1.)),
            Some(Primitive::Sphere),
            "ortho size ignores distance"
        );
        assert_eq!(
            selected(shifted(2., 0.8)),
            Some(Primitive::Sphere),
            "missing middle level ties to the finer mesh"
        );
        assert_eq!(selected(shifted(2., 0.4)), Some(Primitive::TriangularPrism));
        assert_eq!(
            selected(shifted(0.12, 0.4)),
            Some(Primitive::Sphere),
            "near-plane crossing needs the finer mesh"
        );
        assert_eq!(selected(Mat4::NAN), Some(Primitive::Sphere));
    }

    #[test]
    fn mesh_lod_keeps_geometry_identity_and_counts_per_instance() {
        let scene_body = |entries: [(&str, f32); 3]| {
            let mut scene = Scene::empty("lods");
            scene.objects = entries
                .map(|(id, z)| {
                    let mut object = Object::cube(id, None);
                    object.primitive = Some(Primitive::Sphere);
                    object.transform.translation[2] = z;
                    object
                })
                .into();
            scene
        };
        let scene = scene_body([("near", -2.0), ("far", -12.0), ("hidden", 3.0)]);
        let levels = rot_scene::MeshLods::new(&[level(0.2, Geometry::Cube)]);
        let lods = MeshLodRows::new(vec![
            Some(levels.clone()),
            Some(levels.clone()),
            Some(levels),
        ]);
        let meshes = BTreeMap::new();
        let textures = BTreeMap::new();
        let vp = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., 0.1, 100.0);
        let draw = DrawScene {
            lod_rows: Some(&lods),
            ..DrawScene::from(&scene)
        };
        let result = build_draw_groups::<true>(
            &draw,
            &scene,
            &meshes,
            &textures,
            &["far"],
            true,
            vp,
            [0., 0., 0., 1.],
            true,
        );
        let sphere = result
            .groups
            .iter()
            .find(|group| group.primitive == Some(Primitive::Sphere))
            .unwrap();
        let cube = result
            .groups
            .iter()
            .find(|group| group.primitive.is_none())
            .unwrap();
        assert_eq!(
            result.triangles,
            rot_scene::builtin_mesh(Primitive::Sphere).indices.len() as u64 / 3 + 12
        );
        assert_eq!(sphere.visible_range.len(), 1);
        assert_eq!(
            sphere.instances.len(),
            2,
            "near-plane fallback still casts shadows"
        );
        assert_eq!(cube.visible_range.len(), 1);
        assert!(cube.lod_bounds.is_some() && sphere.lod_bounds.is_some());
        let ids = result
            .debug_sources
            .unwrap()
            .iter()
            .map(|source| source.object.to_string())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["far", "near", "hidden"]);
        assert!((cube.instances[0].response[3] - 1.0).abs() < f32::EPSILON);
        assert_eq!(
            crate::pick(draw, &meshes, vp, 0., 0.).as_deref(),
            Some("near")
        );
    }
}
