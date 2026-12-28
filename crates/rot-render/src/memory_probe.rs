//! A memory snapshot lists each texture and mesh the renderer holds, and its
//! rows add up to the Profiler's Tracked Assets total.
use super::{particle_probe::Harness, *};
use profiler::memory::{compare, MemoryKind, MemorySnapshot};
use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};

/// A base colour texture `size` texels square with its full mip chain.
fn texture(size: u32) -> Arc<rot_assets::Texture> {
    let role = rot_assets::TextureRole::BaseColor;
    let mut mips = Vec::new();
    let mut side = size;
    loop {
        mips.push(rot_assets::TextureMip {
            width: side,
            height: side,
            bytes: vec![200; (side * side * 4) as usize],
        });
        if side == 1 {
            break;
        }
        side /= 2;
    }
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role,
        format: rot_assets::TextureFormat::for_role(role),
        width: size,
        height: size,
        mips,
    })
}

fn triangle(radius: f32) -> Arc<rot_assets::Mesh> {
    Arc::new(
        rot_assets::parse_obj(
            format!("v -{radius} -0.7 0\nv {radius} -0.7 0\nv 0 0.8 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n")
                .as_bytes(),
        )
        .unwrap(),
    )
}

struct Fixture {
    scene: Scene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: BTreeMap<String, Arc<rot_assets::Texture>>,
}

impl Fixture {
    /// `count` objects, each with its own mesh and texture of `size` texels.
    fn new(count: usize, size: u32) -> Self {
        let mut fixture = Self {
            scene: Scene::empty("memory"),
            meshes: BTreeMap::new(),
            textures: BTreeMap::new(),
        };
        for index in 0..count {
            fixture.add(index, size);
        }
        fixture
    }

    fn add(&mut self, index: usize, size: u32) {
        let (mesh, texture, material) = (
            format!("mesh-{index}"),
            format!("texture-{index}"),
            format!("paint-{index}"),
        );
        let mut object = Object::cube(format!("object-{index}"), None);
        object.mesh = Some(mesh.clone());
        object.material = Some(material.clone());
        object.transform.translation = [(index % 40) as f32 * 0.05 - 1.0, 0.0, 0.0];
        self.scene.objects.push(object);
        self.scene.materials.insert(
            material,
            rot_scene::OpaqueMaterial {
                base_color_texture: Some(texture.clone()),
                ..Default::default()
            },
        );
        self.meshes
            .insert(mesh, triangle(0.2 + (index % 7) as f32 * 0.01));
        self.textures.insert(texture, self::texture(size));
    }

    /// Draw until the frame shows every asset, as the Profiler's chart would.
    fn draw(&self, harness: &Harness) -> Metrics {
        for _ in 0..40 {
            maintain_assets(&harness.render, &harness.context).unwrap();
            let mut receipt = FrameReceipt::default();
            harness.composite(false, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    let mut navigation = NavigationOptions {
                        view_key: ViewKey::Game,
                        player_view: true,
                        show_controls: false,
                        shading_mode: ShadingMode::Unlit,
                        ..Default::default()
                    };
                    let mut surface = allocate_viewport(ui, &self.scene, &[], &mut navigation);
                    surface.set_transform_camera(Some(TransformCameraPose {
                        eye: [0., 0., 5.],
                        forward: [0., 0., -1.],
                        up: [0., 1., 0.],
                        projection: TransformProjection::Orthographic { vertical_size: 3. },
                        aspect_ratio: None,
                        clip: Some(CameraClip {
                            near: 0.1,
                            far: Some(100.),
                        }),
                    }));
                    receipt = render_viewport_with_materials(
                        ui,
                        &self.scene,
                        &[],
                        &self.meshes,
                        &self.textures,
                        &mut navigation,
                        surface,
                    )
                    .receipt;
                });
            });
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            maintain_assets(&harness.render, &harness.context).unwrap();
            let metrics = view_metrics(&harness.render, ViewKey::Game)
                .unwrap()
                .lock()
                .unwrap()
                .clone();
            let settled = metrics.asset_retired_mesh_bytes == 0
                && metrics.asset_retired_texture_bytes == 0
                && !metrics.asset_pending;
            if receipt.is_fresh_painted() && settled {
                return metrics;
            }
        }
        panic!("the Game view never painted every asset");
    }
}

fn snapshot(harness: &Harness) -> MemorySnapshot {
    MemorySnapshot::new("Probe", None, memory_rows(&harness.render), Vec::new())
}

#[test]
#[ignore = "offscreen Vulkan memory snapshot rows against Tracked Assets"]
fn memory_snapshot_gpu_probe() {
    let harness = Harness::new([256, 160], 1);
    let mut fixture = Fixture::new(6, 16);
    let metrics = fixture.draw(&harness);
    let first = snapshot(&harness);
    let tracked = profiler::AssetBytes {
        mesh_source: metrics.asset_source_mesh_bytes,
        mesh_live: metrics.asset_live_mesh_bytes,
        mesh_retired: metrics.asset_retired_mesh_bytes,
        texture_live: metrics.asset_live_texture_bytes,
        texture_retired: metrics.asset_retired_texture_bytes,
    }
    .gpu_total();
    // A row for each texture and mesh, with the GPU bytes the chart counts.
    for index in 0..6 {
        for (kind, id) in [
            (MemoryKind::Texture, format!("texture-{index}")),
            (MemoryKind::Mesh, format!("mesh-{index}")),
        ] {
            let row = first
                .rows
                .iter()
                .find(|row| row.kind == kind && row.asset.as_deref() == Some(id.as_str()))
                .unwrap_or_else(|| panic!("no row for {id}: {:?}", first.rows));
            assert!(row.bytes > 0, "{id}");
        }
    }
    // Six textures of the same size, each counted once.
    let texture = first
        .rows
        .iter()
        .find(|row| row.kind == MemoryKind::Texture)
        .unwrap();
    assert_eq!(first.total(MemoryKind::Texture), 6 * texture.bytes);
    assert_eq!(
        first.total(MemoryKind::Texture) + first.total(MemoryKind::Mesh),
        tracked,
        "texture and mesh rows add up to Tracked Assets"
    );
    assert_eq!(first.tracked_assets, Some(tracked));
    for name in [
        "Built-in meshes",
        "Fallback textures",
        "Game view color and depth",
    ] {
        assert!(
            first.rows.iter().any(|row| row.name == name),
            "{name}: {:?}",
            first.rows
        );
    }
    assert!(first.rows.iter().all(|row| row.kind != MemoryKind::Other));

    // A texture loaded between two snapshots is the largest growth.
    fixture.add(6, 256);
    let metrics = fixture.draw(&harness);
    let second = snapshot(&harness);
    let changes = compare(&first, &second);
    assert_eq!(changes[0].asset.as_deref(), Some("texture-6"));
    assert_eq!(changes[0].kind, MemoryKind::Texture);
    assert_eq!(changes[0].before, None, "a new row");
    assert_eq!(
        second.tracked_assets,
        Some(metrics.asset_live_mesh_bytes + metrics.asset_live_texture_bytes)
    );
    eprintln!(
        "Memory snapshot: {} rows, tracked {} bytes, then {} rows",
        first.rows.len(),
        tracked,
        second.rows.len()
    );
}

/// How long a snapshot of a 1,000-asset scene takes: 1,000 meshes and
/// 1,000 textures. Debug build; run on a quiet machine for a figure.
#[test]
#[ignore = "offscreen Vulkan timing of a memory snapshot of 1,000 assets"]
fn memory_snapshot_of_1000_assets_timing() {
    let harness = Harness::new([256, 160], 1);
    let fixture = Fixture::new(1000, 4);
    fixture.draw(&harness);
    let mut times = Vec::new();
    for _ in 0..20 {
        let start = std::time::Instant::now();
        let snapshot = std::hint::black_box(snapshot(&harness));
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(
            snapshot
                .rows
                .iter()
                .filter(|row| row.asset.is_some())
                .count(),
            2000
        );
    }
    times.sort_by(f64::total_cmp);
    println!(
        "Memory snapshot of 1,000 meshes and 1,000 textures on {}: min {:.3} ms, median {:.3} ms, max {:.3} ms (n=20)",
        harness.render.adapter.get_info().name,
        times[0],
        times[10],
        times[19]
    );
}
