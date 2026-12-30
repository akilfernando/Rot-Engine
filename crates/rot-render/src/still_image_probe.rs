//! An unchanged view keeps its image, and every change draws it again.
use super::{particle_probe::Harness, *};
use rot_scene::{Ambient, DisplayProfile, Lighting, OpaqueMaterial, PostProcess};

const SIZE: [u32; 2] = [320, 160];

fn scene() -> Scene {
    let mut scene = Scene::empty("still");
    let mut lights = BTreeMap::new();
    let mut sun = rot_scene::Light::point(None);
    sun.kind = rot_scene::LightKind::Directional {
        shadow: Default::default(),
    };
    lights.insert("sun".into(), sun);
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [1.0; 3],
            intensity: 0.4,
        },
        lights,
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(PostProcess::default());
    scene.materials.insert(
        "red".into(),
        OpaqueMaterial {
            tint: [0.9, 0.1, 0.1],
            ..Default::default()
        },
    );
    for (index, x) in [-1.5_f32, 0.0, 1.5].into_iter().enumerate() {
        let mut cube = Object::cube(format!("cube-{index}"), None);
        cube.transform.translation = [x, 0.0, 0.0];
        cube.material = Some("red".into());
        scene.objects.push(cube);
    }
    scene
}

struct Probe {
    harness: Harness,
    views: [NavigationOptions; 2],
}

impl Probe {
    fn new() -> Self {
        let view = |view_key, yaw| NavigationOptions {
            view_key,
            show_controls: false,
            show_editor_grid: true,
            keep_still: true,
            lens_effects: false,
            camera: Some(CameraState {
                target: [0.0; 3],
                yaw,
                pitch: 0.4,
                distance: 6.0,
                orthographic: false,
            }),
            ..Default::default()
        };
        Self {
            harness: Harness::new(SIZE, 1),
            views: [view(ViewKey::Scene, 0.6), view(ViewKey::Scene2, 2.0)],
        }
    }

    fn metrics(&self, view: usize) -> Metrics {
        view_metrics(&self.harness.render, self.views[view].view_key)
            .unwrap()
            .lock()
            .unwrap()
            .clone()
    }

    /// One frame of both views side by side.
    fn draw(&mut self, scene: &Scene, selected: &[&str]) -> Vec<u8> {
        let keys = self.views.each_ref().map(|view| view.view_key);
        maintain_views(&self.harness.render, &self.harness.context, &keys).unwrap();
        let views = &mut self.views;
        self.harness.composite(true, |ui| {
            for (index, navigation) in views.iter_mut().enumerate() {
                let half = SIZE[0] as f32 / 2.0;
                let rect = egui::Rect::from_min_size(
                    egui::pos2(index as f32 * half, 0.0),
                    egui::vec2(half, SIZE[1] as f32),
                );
                let mut child = ui.new_child(egui::UiBuilder::new().id_salt(index).max_rect(rect));
                child.set_clip_rect(rect);
                let surface = allocate_viewport(&mut child, scene, selected, navigation);
                render_viewport_with_materials(
                    &mut child,
                    scene,
                    selected,
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    navigation,
                    surface,
                );
            }
        })
    }

    /// Draw until both views keep their image, and return it.
    fn settle(&mut self, scene: &Scene, selected: &[&str]) -> Vec<u8> {
        for _ in 0..40 {
            let before = [self.metrics(0).frames, self.metrics(1).frames];
            let pixels = self.draw(scene, selected);
            if before == [self.metrics(0).frames, self.metrics(1).frames] {
                return pixels;
            }
        }
        panic!("the views never settled");
    }

    /// The frame drew view 0 and 1 again, or kept them.
    fn drew(&mut self, scene: &Scene, selected: &[&str]) -> [bool; 2] {
        let before = [self.metrics(0).frames, self.metrics(1).frames];
        self.draw(scene, selected);
        [0, 1].map(|view| self.metrics(view).frames != before[view])
    }
}

#[test]
#[ignore = "requires a Vulkan adapter for viewport readback"]
fn a_still_view_keeps_its_image_gpu_probe() {
    let mut probe = Probe::new();
    let mut scene = scene();
    let still = probe.settle(&scene, &[]);
    assert!(probe.metrics(1).kept_frames > 0);
    // The kept image is the drawn one.
    probe
        .views
        .iter_mut()
        .for_each(|view| view.keep_still = false);
    assert_eq!(
        probe.drew(&scene, &[]),
        [true, true],
        "off draws each frame"
    );
    assert!(
        probe.draw(&scene, &[]) == still,
        "a kept image is the drawn one"
    );
    probe
        .views
        .iter_mut()
        .for_each(|view| view.keep_still = true);
    probe.settle(&scene, &[]);

    // One view's camera draws that view alone.
    probe.views[0].camera.as_mut().unwrap().yaw += 0.2;
    assert_eq!(probe.drew(&scene, &[]), [true, false]);
    probe.settle(&scene, &[]);
    probe.views[1].shading_mode = ShadingMode::Unlit;
    assert_eq!(probe.drew(&scene, &[]), [false, true]);
    probe.settle(&scene, &[]);
    probe.views[1].show_editor_grid = false;
    assert_eq!(probe.drew(&scene, &[]), [false, true]);
    probe.settle(&scene, &[]);

    // What both show draws both.
    scene.objects[1].transform.translation[1] += 0.3;
    assert_eq!(probe.drew(&scene, &[]), [true, true], "a moved object");
    probe.settle(&scene, &[]);
    scene.materials.get_mut("red").unwrap().tint = [0.1, 0.9, 0.1];
    assert_eq!(probe.drew(&scene, &[]), [true, true], "a material");
    probe.settle(&scene, &[]);
    if let Lighting::Authored { ambient, .. } = &mut scene.lighting {
        ambient.intensity = 0.9;
    }
    assert!(probe.drew(&scene, &[])[0], "the light");
    probe.settle(&scene, &[]);
    scene.background = rot_scene::BackgroundColor::new([0.2, 0.3, 0.6]).ok();
    assert_eq!(probe.drew(&scene, &[]), [true, true], "the background");
    probe.settle(&scene, &[]);

    // A view that was closed starts over: its image is gone with it.
    let render = probe.harness.render.clone();
    let context = probe.harness.context.clone();
    for _ in 0..50 {
        if !maintain_views(&render, &context, &[ViewKey::Scene]).unwrap() {
            break;
        }
        render
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }
    assert_eq!(probe.metrics(1).target_bytes, 0, "its memory is freed");
    assert_eq!(probe.drew(&scene, &[]), [false, true]);

    // So does every view after the renderer is installed again.
    let last = probe.settle(&scene, &[]);
    probe.harness.reinstall();
    assert_eq!(probe.drew(&scene, &[]), [true, true], "a new renderer");
    assert!(probe.settle(&scene, &[]) == last, "and shows the same");
}

/// What one, two and four views of 5,000 objects cost a frame, from the
/// interface pass to the end of the GPU's work. Prints them, and asserts
/// which images were kept.
#[test]
#[ignore = "prints frame costs; run alone on a quiet machine"]
fn several_views_frame_cost() {
    const SIZE: [u32; 2] = [1600, 1000];
    let at = |height: f32| {
        let mut scene = crate::benchmark::scene(5_000).unwrap();
        // In the middle, so every view shows it. A view that does not show the
        // object that moves keeps its image.
        scene.objects[2_550].transform.translation[1] = height;
        crate::component_preview::project(&scene).unwrap()
    };
    let scenes = [at(0.0), at(0.5)];
    let harness = Harness::new(SIZE, 4);
    println!("adapter {}", harness.render.adapter.get_info().name);
    for count in [1, 2, 4] {
        let mut views: Vec<_> = (0..count)
            .map(|slot| NavigationOptions {
                view_key: ViewKey::SCENES[slot],
                show_controls: false,
                show_editor_grid: true,
                keep_still: slot > 0,
                camera: Some(CameraState {
                    target: [0.0; 3],
                    yaw: slot as f32,
                    pitch: 0.7,
                    distance: 60.0,
                    orthographic: slot > 0,
                }),
                ..Default::default()
            })
            .collect();
        let keys: Vec<_> = views.iter().map(|view| view.view_key).collect();
        let [across, down] = [if count > 1 { 2 } else { 1 }, if count > 2 { 2 } else { 1 }];
        let size = egui::vec2(SIZE[0] as f32 / across as f32, SIZE[1] as f32 / down as f32);
        for (what, orbit, moves) in [
            ("nothing changes", false, false),
            ("the view in use orbits", true, false),
            ("an object moves", false, true),
        ] {
            let mut times = Vec::new();
            let kept = |key| {
                let metrics = view_metrics(&harness.render, key);
                metrics.map_or(0, |metrics| metrics.lock().unwrap().kept_frames)
            };
            let mut before = Vec::new();
            for index in 0..70 {
                if index == 10 {
                    before = keys.iter().map(|key| kept(*key)).collect();
                }
                if orbit {
                    views[0].camera.as_mut().unwrap().yaw += 0.01;
                }
                let scene = &scenes[if moves { index % 2 } else { 0 }];
                let start = std::time::Instant::now();
                maintain_views(&harness.render, &harness.context, &keys).unwrap();
                harness.composite(false, |ui| {
                    for (slot, navigation) in views.iter_mut().enumerate() {
                        let corner = egui::pos2(
                            (slot % across) as f32 * size.x,
                            (slot / across) as f32 * size.y,
                        );
                        let rect = egui::Rect::from_min_size(corner, size);
                        let mut child =
                            ui.new_child(egui::UiBuilder::new().id_salt(slot).max_rect(rect));
                        child.set_clip_rect(rect);
                        let surface = allocate_viewport(&mut child, scene.scene(), &[], navigation);
                        let none = BTreeMap::new();
                        scene.render(
                            &mut child,
                            &[],
                            &none,
                            &BTreeMap::new(),
                            navigation,
                            surface,
                        );
                    }
                });
                harness
                    .render
                    .device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                if index >= 10 {
                    times.push(start.elapsed().as_secs_f64() * 1_000.0);
                }
            }
            times.sort_by(f64::total_cmp);
            let images: Vec<_> = keys
                .iter()
                .zip(before)
                .map(|(key, before)| kept(*key) - before)
                .collect();
            println!(
                "{count} views, {what}: median {:.1} ms, p95 {:.1} ms, images kept {images:?} of 60",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
            );
            // An unused view is drawn when something in it changes and at no
            // other time.
            for images in &images[1..] {
                assert_eq!(*images, if moves { 0 } else { 60 }, "{what}");
            }
        }
        let metrics = view_metrics(&harness.render, keys[0]).unwrap();
        println!(
            "  first view target {:?}",
            metrics.lock().unwrap().target_size
        );
    }
}
