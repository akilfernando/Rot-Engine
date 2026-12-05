//! Observe distinct viewport color and identity in a single egui submission.
use super::{particle_probe::Harness, *};
use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
use std::sync::atomic::Ordering;

struct Fixture {
    key: ViewKey,
    scene: Scene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: BTreeMap<String, Arc<rot_assets::Texture>>,
    eye_z: f32,
    eye_x: f32,
    channel: usize,
}

impl Fixture {
    fn new(
        key: ViewKey,
        eye_z: f32,
        channel: usize,
        shared: (&Arc<rot_assets::Mesh>, &Arc<rot_assets::Texture>),
    ) -> Self {
        let (shared_mesh, shared_texture) = shared;
        let mut scene = Scene::empty("view-probe");
        let mut foreground = Object::cube("foreground", None);
        foreground.transform.translation = [0., 0., eye_z.signum()];
        foreground.transform.rotation = if eye_z < 0. { [0., 180., 0.] } else { [0.; 3] };
        foreground.mesh = Some("view-shape".into());
        foreground.material = Some("view-paint".into());
        let mut shared = Object::cube("shared", None);
        shared.mesh = Some("shared-shape".into());
        shared.material = Some("shared-paint".into());
        shared.transform.translation = [1.1, 0., 0.];
        shared.transform.rotation = foreground.transform.rotation;
        scene.objects.extend([foreground, shared]);
        scene.materials.insert(
            "view-paint".into(),
            rot_scene::OpaqueMaterial {
                base_color_texture: Some("view-ink".into()),
                ..Default::default()
            },
        );
        scene.materials.insert(
            "shared-paint".into(),
            rot_scene::OpaqueMaterial {
                base_color_texture: Some("shared-ink".into()),
                ..Default::default()
            },
        );
        let mut rgba = [0, 0, 0, 255];
        rgba[channel] = 255;
        let textures = BTreeMap::from([
            ("view-ink".into(), solid(rgba)),
            ("shared-ink".into(), shared_texture.clone()),
        ]);
        let meshes = BTreeMap::from([
            ("view-shape".into(), triangle(0.65 + 0.1 * channel as f32)),
            ("shared-shape".into(), shared_mesh.clone()),
        ]);
        Self {
            key,
            scene,
            meshes,
            textures,
            eye_z,
            eye_x: if key == ViewKey::CameraPreview {
                0.65
            } else {
                0.
            },
            channel,
        }
    }

    fn draw(&self, parent: &mut egui::Ui, rect: egui::Rect) -> FrameReceipt {
        let mut ui = parent.new_child(egui::UiBuilder::new().id_salt(self.channel).max_rect(rect));
        ui.set_clip_rect(rect);
        let mut navigation = NavigationOptions {
            view_key: self.key,
            player_view: true,
            enabled: false,
            show_controls: false,
            selection_feedback: self.key == ViewKey::Scene,
            shading_mode: ShadingMode::Unlit,
            ..Default::default()
        };
        let mut surface = allocate_viewport(&mut ui, &self.scene, &[], &mut navigation);
        surface.set_transform_camera(Some(TransformCameraPose {
            eye: [self.eye_x, 0., self.eye_z],
            forward: [0., 0., -self.eye_z.signum()],
            up: [0., 1., 0.],
            projection: TransformProjection::Orthographic { vertical_size: 3. },
            aspect_ratio: None,
            clip: Some(CameraClip {
                near: 0.1,
                far: Some(100.),
            }),
        }));
        let selected: &[&str] = if self.key == ViewKey::Scene {
            &["foreground"]
        } else {
            &["shared"]
        };
        render_viewport_with_materials(
            &mut ui,
            &self.scene,
            selected,
            &self.meshes,
            &self.textures,
            &mut navigation,
            surface,
        )
        .receipt
    }
}

fn solid(rgba: [u8; 4]) -> Arc<rot_assets::Texture> {
    let role = rot_assets::TextureRole::BaseColor;
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role,
        format: rot_assets::TextureFormat::for_role(role),
        width: 1,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: 1,
            height: 1,
            bytes: rgba.to_vec(),
        }],
    })
}

fn triangle(radius: f32) -> Arc<rot_assets::Mesh> {
    Arc::new(rot_assets::parse_obj(format!(
        "v -{radius} -0.7 0\nv {radius} -0.7 0\nv 0 0.8 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n"
    ).as_bytes()).unwrap())
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn simultaneous_views_gpu_probe() {
    let harness = Harness::new([384, 192], 1);
    let shared = (&triangle(0.24), &solid([128, 128, 128, 255]));
    let fixtures = [
        Fixture::new(ViewKey::Scene, 5., 0, shared),
        Fixture::new(ViewKey::Game, -5., 1, shared),
        Fixture::new(ViewKey::CameraPreview, 3., 2, shared),
    ];
    let metrics = |key| {
        view_metrics(&harness.render, key)
            .unwrap()
            .lock()
            .unwrap()
            .clone()
    };
    let mesh_uploads = metrics(ViewKey::Scene).mesh_uploads;
    let maintain =
        |keys: &[ViewKey]| maintain_views(&harness.render, &harness.context, keys).unwrap();
    let drain = |keys: &[ViewKey]| {
        for _ in 0..50 {
            if !maintain(keys) {
                return;
            }
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
        }
        panic!("view retirement did not finish");
    };
    let draw = |layout: &[(usize, [f32; 4])]| {
        let mut receipts = Vec::new();
        let pixels = harness.composite(true, |ui| {
            receipts.clear();
            for &(index, [x, y, width, height]) in layout {
                let rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height));
                receipts.push(fixtures[index].draw(ui, rect));
            }
        });
        for (&(index, [x, y, width, height]), receipt) in layout.iter().zip(&receipts) {
            let expected = fixtures[index].channel;
            assert_eq!(receipt.view_key(), fixtures[index].key);
            assert!(
                receipt.is_fresh_painted(),
                "slot {index} painted its own target"
            );
            let offset = ((y + height * 0.5) as usize * harness.size[0] as usize
                + (x + width * 0.5 - fixtures[index].eye_x * height / 3.) as usize)
                * 4;
            let pixel = &pixels[offset..offset + 3];
            assert!(
                pixel[expected] > 150
                    && pixel
                        .iter()
                        .enumerate()
                        .all(|(i, &value)| i == expected || value < 35),
                "slot {index}: {pixel:?}"
            );
            assert_eq!(
                metrics(receipt.view_key()).target_size,
                [width as u32, height as u32]
            );
        }
        (receipts, pixels)
    };
    let original = [
        (0, [0., 0., 132., 168.]),
        (1, [132., 0., 146., 130.]),
        (2, [278., 0., 106., 94.]),
    ];
    let (first, image) = draw(&original);
    let contour = |pixel: &[u8]| {
        pixel[0] > 170 && (15..90).contains(&pixel[1]) && (15..95).contains(&pixel[2])
    };
    assert!(
        image
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .any(|(i, p)| i % 384 < 132 && contour(p)),
        "Scene draws its own selection contour"
    );
    assert!(
        !image
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .any(|(i, p)| i % 384 >= 132 && contour(p)),
        "Scene selection does not leak to the other views"
    );
    maintain(&ViewKey::ALL);
    assert_eq!(metrics(ViewKey::Scene).mesh_uploads, mesh_uploads + 4);
    assert_eq!(metrics(ViewKey::Scene).texture_uploads, 4);
    assert_eq!(metrics(ViewKey::Game).target_allocations, 1);

    let reordered = [
        (2, [0., 0., 106., 94.]),
        (0, [106., 0., 132., 168.]),
        (1, [238., 0., 144., 112.]),
    ];
    draw(&reordered);
    maintain(&ViewKey::ALL);
    assert_eq!(metrics(ViewKey::Scene).mesh_uploads, mesh_uploads + 4);
    assert_eq!(metrics(ViewKey::Scene).texture_uploads, 4);
    assert_eq!(metrics(ViewKey::Scene).target_allocations, 1);
    assert_eq!(metrics(ViewKey::Game).target_allocations, 2);
    assert_eq!(metrics(ViewKey::CameraPreview).target_allocations, 1);

    drain(&[ViewKey::Scene, ViewKey::Game]);
    assert_eq!(metrics(ViewKey::CameraPreview).target_bytes, 0);
    let (reopened, _) = draw(&reordered);
    assert_ne!(
        first[2].0.generation.load(Ordering::Acquire),
        reopened[0].0.generation.load(Ordering::Acquire),
    );
    drain(&[]);
    for key in ViewKey::ALL {
        assert_eq!(metrics(key).target_bytes, 0);
        assert_eq!(metrics(key).target_retiring_bytes, 0);
        assert_eq!(metrics(key).asset_live_mesh_bytes, 0);
        assert_eq!(metrics(key).asset_live_texture_bytes, 0);
    }
}
