//! Simulate on GPU on a graphics card: particles read back and compared with
//! the CPU's rule, and pictures compared with the CPU path's.
use super::*;
use crate::{
    particle_probe::Harness,
    profiler::{Gpu, GpuPass, Receipt, Sample},
    shadow_controls_probe::{at, node, scene},
    *,
};
use glam::{DMat4, Quat};
use rot_scene::{
    camera_output::CameraOutput,
    component_scene::{
        CameraClip, CameraView, Component, ComponentInstance, ComponentScene, OrthographicClip,
        TransformCameraPose, TransformLens, TransformOrthographic, TransformProjection,
    },
    particles::{
        gpu_rule::GpuParticle,
        gpu_run::{GpuSystem, Moment},
        noise::NoiseField,
        DrawParticleSystem, ParticleBlend, ParticleNoise,
    },
    wind_zone::{WindField, WindShape, WindZone},
    SceneDrawFrame,
};
use std::time::Instant;

const TICK: f64 = 1.0 / 60.0;
const SIZE: [u32; 2] = [256, 192];

/// A system, its object's pose and its air, played by hand.
pub(super) struct Game {
    system: GpuSystem,
    settings: ParticleSystem,
    pose: Mat4,
    air: Option<WindField>,
    births: u32,
    clock: f64,
}

impl Game {
    fn new(settings: ParticleSystem, pose: Mat4, births: u32) -> Self {
        Self {
            system: GpuSystem::new(0x1234_5678_9abc_def0, &settings),
            settings,
            pose,
            air: None,
            births,
            clock: 0.0,
        }
    }

    pub(super) fn tick(&mut self) {
        self.system.begin();
        self.system.step(Moment {
            dt: TICK,
            pose: self.pose,
            acceleration: Vec3::new(0.1, -0.4, 0.0),
            noise: NoiseField::new(self.settings.noise, self.clock),
            air: self.air.as_ref(),
        });
        self.clock += TICK;
        self.system.emit(self.births, self.pose);
    }

    /// An edit in Play, from the next tick on.
    fn change(&mut self, change: impl FnOnce(&mut ParticleSystem)) {
        change(&mut self.settings);
        self.system.set(&self.settings);
    }

    pub(super) fn frame(&self) -> DrawGpuSystem {
        let texture = self.settings.texture.as_deref().map(Arc::from);
        self.system
            .frame(None, texture, self.pose)
            .expect("a particle")
    }
}

fn gpu_frame(systems: Vec<DrawGpuSystem>) -> Arc<ParticleFrame> {
    Arc::new(ParticleFrame {
        gpu: systems,
        ..Default::default()
    })
}

/// The same particles as the CPU path publishes them, placed by the rule.
fn cpu_frame(system: &DrawGpuSystem) -> Arc<ParticleFrame> {
    let settings = &*system.settings;
    let mut frame = ParticleFrame::default();
    let looks = shows_looks(settings);
    for particle in gpu_rule::particles(system) {
        let (particle, look) = gpu_rule::drawn(&particle, settings, &system.pose);
        frame.particles.push(particle);
        if looks {
            frame.looks.push(look);
        }
    }
    frame.systems.push(DrawParticleSystem {
        count: frame.particles.len(),
        center: system.center,
        texture: system.texture.clone(),
        blend: settings.blend,
        looks: looks.then_some(0),
        sheet: settings.sheet_frames() > 1,
        ..Default::default()
    });
    Arc::new(frame)
}

/// An empty scene, and one with fog and the HDR display.
fn backdrop(hdr: bool) -> Scene {
    let mut scene = Scene::empty("gpu-particles");
    scene.background = Some(rot_scene::BackgroundColor::new([0.05, 0.1, 0.05]).unwrap());
    if hdr {
        scene.display = rot_scene::DisplayProfile::SurfaceHdr {
            exposure_stops: 0.0,
        };
        scene.fog = Some(rot_scene::Fog {
            density: 0.15,
            ..rot_scene::Fog::mist()
        });
    }
    scene
}

fn draw(harness: &Harness, frame: Arc<ParticleFrame>, hdr: bool) -> Vec<u8> {
    let mut scene = SceneDrawFrame::new(backdrop(hdr), None);
    scene.set_particles(Some(frame));
    let textures = [("sheet".to_owned(), sheet())].into();
    harness.draw(&scene, &textures, true)
}

/// Four texels, one a frame, each a colour of its own.
fn sheet() -> Arc<rot_assets::Texture> {
    let mip = |edge: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width: edge,
        height: edge,
        bytes,
    };
    let texels = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255; 4],
    ];
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 2,
        height: 2,
        mips: vec![mip(2, texels.concat()), mip(1, vec![128, 128, 128, 255])],
    })
}

/// The particles of the only system, oldest first, from the card.
fn read(harness: &Harness) -> Vec<GpuParticle> {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    let shared = resources.shared.particle_pipelines.as_ref().unwrap();
    let [sim] = &shared.simulated.sims[..] else {
        panic!("one system");
    };
    let buffers = sim.record.state.buffers.as_ref().unwrap();
    let (device, queue) = (&harness.render.device, &harness.render.queue);
    let copy = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Particle readback"),
        size: buffers.particles.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&buffers.particles, 0, &copy, 0, copy.size());
    queue.submit([encoder.finish()]);
    copy.slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = copy.slice(..).get_mapped_range().unwrap();
    let words: Vec<u32> = bytemuck::pod_collect_to_vec(&mapped[..]);
    (buffers.held.places().into_iter().flatten())
        .map(|place| {
            let row = &words[place as usize * 12..][..12];
            let vector =
                |at: usize| Vec3::from_array([0, 1, 2].map(|i| f32::from_bits(row[at + i])));
            GpuParticle {
                position: vector(0),
                age: row[3],
                velocity: vector(4),
                lifetime: f32::from_bits(row[7]),
                size: f32::from_bits(row[8]),
                rotation: f32::from_bits(row[9]),
                spin: f32::from_bits(row[10]),
                frame: row[11],
            }
        })
        .collect()
}

/// Settings that between them take every branch of the shader.
pub(super) fn kinds() -> Vec<(&'static str, Game)> {
    let base = ParticleSystem {
        simulate_on_gpu: true,
        start_lifetime: [9.0, 12.0],
        start_speed: [0.2, 0.8],
        start_size: [0.1, 0.3],
        max_particles: 100_000,
        ..Default::default()
    };
    let turned = Mat4::from_scale_rotation_translation(
        Vec3::new(1.2, 0.9, 1.0),
        Quat::from_euler(glam::EulerRot::XYZ, 0.3, -0.8, 0.2),
        Vec3::new(0.4, -0.2, 0.1),
    );
    let cone = Game::new(
        ParticleSystem {
            simulation_space: SimulationSpace::World,
            ..base.clone()
        },
        turned,
        2,
    );
    let ball = Game::new(
        ParticleSystem {
            shape: ParticleShape::Sphere { radius: 0.6 },
            drag: 0.8,
            noise: Some(ParticleNoise::default()),
            spin: [20.0, 90.0],
            random_spin_direction: true,
            ..base.clone()
        },
        turned,
        2,
    );
    let mut blown = Game::new(
        ParticleSystem {
            shape: ParticleShape::Box {
                size: [2.0, 1.0, 0.5],
            },
            drag: 0.5,
            wind: 0.4,
            sheet_columns: 2,
            sheet_rows: 2,
            sheet_mode: SheetMode::Random,
            ..base
        },
        turned,
        2,
    );
    let zone = |shape, outward| WindZone {
        shape,
        outward,
        size: [4.0; 3],
        radius: 3.0,
        ..Default::default()
    };
    let wind = rot_scene::wind::Wind {
        strength: 0.3,
        ..Default::default()
    };
    let zones = [zone(WindShape::Box, false), zone(WindShape::Sphere, true)]
        .iter()
        .filter_map(|zone| zone.placed(&DMat4::IDENTITY, 0.4))
        .collect();
    blown.air = Some(WindField::new(wind, zones, 0.4));
    vec![
        ("cone in the world", cone),
        ("ball with noise", ball),
        ("box in the wind", blown),
    ]
}

/// How far a position or speed may be off, over 1 + its distance from the
/// middle. Each card rounds 600 ticks its own way, so nearly every particle
/// is this near the rule. `rounding_stays_within_what_a_card_is_allowed`
/// works out on the CPU what rounding alone does.
const NEAR: f32 = 5e-4;
/// Of a hundred particles this many may be farther off, up to [`FAR`]: one
/// that reaches the hard edge of a wind zone a tick later, or that noise
/// carries away from where it was. A mistake in the rule moves them all.
const STRAYS_IN_100: usize = 2;
const FAR: f32 = 0.05;

/// The farthest off of nearly all particles, and of all.
#[derive(Debug)]
pub(super) struct Off {
    nearly_all: f32,
    farthest: f32,
}

fn compare(name: &str, card: &[GpuParticle], rule: &[GpuParticle]) -> Off {
    judge(name, card, rule).unwrap_or_else(|error| panic!("{error}"))
}

/// How far the card's particles are from the rule's, or that they are too far.
pub(super) fn judge(name: &str, card: &[GpuParticle], rule: &[GpuParticle]) -> Result<Off, String> {
    assert_eq!(card.len(), rule.len(), "{name}");
    let mut offs = Vec::new();
    for (index, (card, rule)) in card.iter().zip(rule).enumerate() {
        assert_eq!(
            (card.age, card.frame),
            (rule.age, rule.frame),
            "{name} {index}"
        );
        for (card, rule) in [
            (card.lifetime, rule.lifetime),
            (card.size, rule.size),
            (card.rotation, rule.rotation),
            (card.spin, rule.spin),
        ] {
            assert!(
                (card - rule).abs() <= 1e-5 * (1.0 + rule.abs()),
                "{name} {index}"
            );
        }
        let off = |card: Vec3, rule: Vec3| (card - rule).length() / (1.0 + rule.length());
        let (place, speed) = (
            off(card.position, rule.position),
            off(card.velocity, rule.velocity),
        );
        assert!(
            place.is_finite() && speed.is_finite(),
            "{name} {index}: {card:?}"
        );
        offs.push(place.max(speed));
    }
    offs.sort_by(f32::total_cmp);
    let strays = offs.len() * STRAYS_IN_100 / 100;
    let at = |back: usize| offs.len().checked_sub(back).map_or(0.0, |at| offs[at]);
    let off = Off {
        nearly_all: at(1 + strays),
        farthest: at(1),
    };
    if off.nearly_all > NEAR || off.farthest > FAR {
        let count = offs.len();
        return Err(format!(
            "{name}: {strays} of {count} may be farther off than {NEAR}, and none than {FAR}: {off:?}"
        ));
    }
    Ok(off)
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn the_card_moves_particles_as_the_rule_does_gpu_probe() {
    let harness = Harness::new([64, 64], 1);
    for (name, mut game) in kinds() {
        for tick in 1..=600 {
            game.tick();
            // One frame a tick for a while, then one for every ten, as a
            // slow machine draws.
            if tick > 100 && tick % 10 != 0 {
                continue;
            }
            let frame = game.frame();
            draw(&harness, gpu_frame(vec![frame.clone()]), false);
            if matches!(tick, 1 | 60 | 600) {
                let off = compare(name, &read(&harness), &gpu_rule::particles(&frame));
                eprintln!("GPU probe: {name}, tick {tick}: {off:?}");
            }
        }
    }
}

/// Drawing a frame again, as a pause and a second view do, moves nothing.
/// A new renderer, a restart and a clear all give what the rule gives.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_pause_a_lost_renderer_and_a_restart_keep_the_particles_gpu_probe() {
    let harness = Harness::new([64, 64], 1);
    let (name, mut game) = kinds().remove(1);
    for _ in 0..90 {
        game.tick();
        draw(&harness, gpu_frame(vec![game.frame()]), false);
    }
    let before = read(&harness);
    let picture = draw(&harness, gpu_frame(vec![game.frame()]), false);
    for _ in 0..3 {
        game.system.begin();
        let again = draw(&harness, gpu_frame(vec![game.frame()]), false);
        assert!(again == picture, "a pause draws the same picture");
    }
    assert_eq!(read(&harness), before);

    harness.reinstall();
    draw(&harness, gpu_frame(vec![game.frame()]), false);
    compare(name, &read(&harness), &before);

    game.system.clear();
    game.tick();
    draw(&harness, gpu_frame(vec![game.frame()]), false);
    assert_eq!(read(&harness).len(), 2);
    compare(name, &read(&harness), &gpu_rule::particles(&game.frame()));

    game.system.restart();
    game.tick();
    draw(&harness, gpu_frame(vec![game.frame()]), false);
    compare(name, &read(&harness), &gpu_rule::particles(&game.frame()));

    // An ended system's memory goes, though no view is drawn again.
    drop(game);
    maintain_assets(&harness.render, &harness.context).unwrap();
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    let shared = resources.shared.particle_pipelines.as_ref().unwrap();
    assert_eq!(shared.simulated.bytes(), 0);
}

/// Frames dropped after they are encoded, as while a window is resized: the
/// first ones, one that makes larger buffers, twenty in a row, and the last
/// one before a pause.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_dropped_frame_loses_no_ticks_gpu_probe() {
    for (name, mut game) in kinds() {
        let harness = Harness::new(SIZE, 1);
        for tick in 1..=120 {
            game.tick();
            if tick == 60 {
                game.system.emit(2_000, game.pose);
            }
            let dropped = tick <= 2 || tick % 7 == 0 || matches!(tick, 60 | 80..100 | 120);
            harness.drop_next.set(dropped);
            draw(&harness, gpu_frame(vec![game.frame()]), false);
        }
        let paused = game.frame();
        let picture = draw(&harness, gpu_frame(vec![paused.clone()]), false);
        let off = compare(name, &read(&harness), &gpu_rule::particles(&paused));
        eprintln!("GPU probe: {name}, with dropped frames: {off:?}");
        harness.reinstall();
        let again = draw(&harness, gpu_frame(vec![paused]), false);
        assert!(
            apart(&picture, &again) <= 1,
            "{name}: a new renderer shows the same"
        );
    }
}

/// Settings edited in play, several times between two drawn frames, so one
/// frame moves its particles by several sets of them.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn settings_changed_in_play_follow_the_rule_gpu_probe() {
    let harness = Harness::new([64, 64], 1);
    for (name, mut game) in kinds() {
        for turn in 0..60 {
            for change in 0..3 {
                game.change(|settings| match (turn + change) % 5 {
                    0 => settings.drag = 1.5 - settings.drag,
                    1 => settings.start_speed = [0.1, 0.4 + change as f32],
                    2 => {
                        let noise = settings.noise.take();
                        settings.noise = noise.xor(Some(ParticleNoise::default()));
                    }
                    3 => settings.shape = ParticleShape::Sphere { radius: 0.5 },
                    _ => settings.spin = [turn as f32, 90.0],
                });
                game.tick();
                game.tick();
            }
            draw(&harness, gpu_frame(vec![game.frame()]), false);
        }
        let off = compare(name, &read(&harness), &gpu_rule::particles(&game.frame()));
        eprintln!("GPU probe: {name}, settings changed in play: {off:?}");
    }
}

/// Turning and a sheet turned on, and off, while particles live: at once in
/// a paused game, and as it plays on.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn turning_and_a_sheet_turned_on_in_mid_life_show_gpu_probe() {
    type Change = fn(&mut ParticleSystem);
    let harness = Harness::new(SIZE, 1);
    let empty = draw(&harness, Arc::default(), false);
    let mut game = Game::new(
        ParticleSystem {
            simulate_on_gpu: true,
            texture: Some("sheet".into()),
            start_lifetime: [1.0, 2.0],
            start_speed: [0.2, 0.6],
            start_size: [0.2, 0.4],
            shape: ParticleShape::Sphere { radius: 0.8 },
            max_particles: 1_000,
            ..Default::default()
        },
        Mat4::IDENTITY,
        1,
    );
    let changes: [(&str, Change); 5] = [
        ("plain", |_| ()),
        ("spin on", |settings| settings.spin = [90.0, 200.0]),
        ("sheet on", |settings| {
            (settings.sheet_columns, settings.sheet_rows) = (2, 2);
            settings.sheet_mode = SheetMode::Lifetime;
        }),
        ("spin off", |settings| settings.spin = [0.0; 2]),
        ("sheet off", |settings| {
            (settings.sheet_columns, settings.sheet_rows) = (1, 1);
        }),
    ];
    for (name, change) in changes {
        game.change(change);
        for ticks in [0, 40] {
            for _ in 0..ticks {
                game.tick();
                draw(&harness, gpu_frame(vec![game.frame()]), false);
            }
            if game.system.held() == 0 {
                continue;
            }
            let frame = game.frame();
            let card = draw(&harness, gpu_frame(vec![frame.clone()]), false);
            let cpu = draw(&harness, cpu_frame(&frame), false);
            let (off, seen) = (apart(&card, &cpu), apart(&card, &empty));
            eprintln!(
                "GPU probe: {name}, {ticks} ticks on: {off} apart, {seen} from an empty view"
            );
            assert!(seen > 40, "{name} shows");
            assert!(off <= 3, "{name}, {ticks} ticks on: {off} apart");
        }
    }
}

/// The most two pictures differ in a channel.
fn apart(left: &[u8], right: &[u8]) -> u8 {
    (left.iter().zip(right))
        .map(|(left, right)| left.abs_diff(*right))
        .max()
        .unwrap()
}

/// Billboards, sheets, colour and size over life, turning, both spaces, both
/// blends, fog and both displays draw as the CPU path draws the particles.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn it_looks_as_the_cpu_path_does_gpu_probe() {
    let curve = rot_scene::Curve {
        keys: vec![
            rot_scene::CurveKey::new(0.0, 0.2, rot_scene::CurveEase::EaseOut),
            rot_scene::CurveKey::new(0.4, 1.5, rot_scene::CurveEase::Smooth),
            rot_scene::CurveKey::new(1.0, 0.5, rot_scene::CurveEase::Linear),
        ],
    };
    let keys = [
        (0.0, [1.0, 0.3, 0.1, 1.0]),
        (0.5, [0.2, 1.0, 0.4, 0.8]),
        (1.0, [0.1, 0.2, 1.0, 0.0]),
    ]
    .map(|(time, color)| rot_scene::particles::ColorKey { time, color });
    let base = ParticleSystem {
        simulate_on_gpu: true,
        start_lifetime: [0.8, 2.0],
        start_speed: [0.2, 0.6],
        start_size: [0.2, 0.4],
        size_curve: Some(curve),
        color_over_lifetime: keys.to_vec(),
        shape: ParticleShape::Sphere { radius: 0.8 },
        max_particles: 1_000,
        ..Default::default()
    };
    let sheet = ParticleSystem {
        texture: Some("sheet".into()),
        sheet_columns: 2,
        sheet_rows: 2,
        start_rotation: [0.0, 360.0],
        spin: [30.0, 200.0],
        ..base.clone()
    };
    let cases = [
        ("soft", base.clone()),
        (
            "additive",
            ParticleSystem {
                blend: ParticleBlend::Additive,
                ..base.clone()
            },
        ),
        (
            "world",
            ParticleSystem {
                simulation_space: SimulationSpace::World,
                ..base.clone()
            },
        ),
        (
            "textured",
            ParticleSystem {
                texture: Some("sheet".into()),
                ..base.clone()
            },
        ),
        (
            "turning",
            ParticleSystem {
                spin: [90.0, 90.0],
                ..base
            },
        ),
        (
            "sheet over life",
            ParticleSystem {
                sheet_mode: SheetMode::Lifetime,
                ..sheet.clone()
            },
        ),
        (
            "sheet loop",
            ParticleSystem {
                sheet_mode: SheetMode::Loop,
                sheet_frame_rate: 7.0,
                ..sheet.clone()
            },
        ),
        (
            "sheet random",
            ParticleSystem {
                sheet_mode: SheetMode::Random,
                ..sheet
            },
        ),
    ];
    let pose =
        Mat4::from_rotation_translation(Quat::from_rotation_z(0.5), Vec3::new(0.2, 0.1, 0.0));
    for hdr in [false, true] {
        let harness = Harness::new(SIZE, 1);
        let empty = draw(&harness, Arc::default(), hdr);
        for (name, settings) in &cases {
            let mut game = Game::new(settings.clone(), pose, 1);
            for _ in 0..90 {
                game.tick();
            }
            let frame = game.frame();
            let card = draw(&harness, gpu_frame(vec![frame.clone()]), hdr);
            let cpu = draw(&harness, cpu_frame(&frame), hdr);
            let (off, seen) = (apart(&card, &cpu), apart(&card, &empty));
            eprintln!("GPU probe: {name}, HDR {hdr}: {off} apart, {seen} from an empty view");
            assert!(seen > 40, "{name} shows");
            assert!(off <= 3, "{name}, HDR {hdr}: {off} apart");
        }
    }
}

/// Both halves of a split screen show one set of particles, moved once.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn both_halves_of_a_split_screen_share_the_particles_gpu_probe() {
    let harness = Harness::new([256, 128], 1);
    let camera = |id: &str, x: f32, primary| {
        let lens = TransformOrthographic::new(
            2.0,
            None,
            OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        );
        let kind = Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            priority: 0,
            output: Some(CameraOutput::Viewport {
                rect: [x, 0.0, 0.5, 1.0],
                primary,
                order: 0,
            }),
            post_processing: Default::default(),
            hidden_layers: 0,
        };
        let camera = ComponentInstance {
            id: format!("{id}-camera"),
            enabled: true,
            kind,
        };
        node(id, at([0.0, 0.0, 5.0], [1.0; 3]), vec![camera])
    };
    let scene = scene(vec![camera("left", 0.0, true), camera("right", 0.5, false)]);
    let (name, mut game) = kinds().remove(0);
    let shoot = |frame: Arc<ParticleFrame>| render_game(&harness, &scene, frame, None).0;
    for _ in 0..30 {
        game.tick();
        shoot(gpu_frame(vec![game.frame()]));
    }
    let frame = game.frame();
    let picture = shoot(gpu_frame(vec![frame.clone()]));
    compare(name, &read(&harness), &gpu_rule::particles(&frame));
    let half = |start: usize| -> Vec<u8> {
        (picture.as_chunks::<{ 256 * 4 }>().0.iter())
            .flat_map(|row| row[start * 4..][..128 * 4].to_vec())
            .collect()
    };
    assert!(
        apart(&half(0), &half(128)) <= 1,
        "both halves look the same"
    );
    let empty = shoot(Arc::default());
    assert!(apart(&picture, &empty) > 40, "and show the particles");
}

/// Draws the Game view until it paints.
fn render_game(
    harness: &Harness,
    scene: &ComponentScene,
    particles: Arc<ParticleFrame>,
    camera: Option<TransformCameraPose>,
) -> (Vec<u8>, Sample) {
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.set_particles(Some(particles));
    let textures = BTreeMap::new();
    let meshes = BTreeMap::new();
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let profile = Receipt::default();
        // A timed picture is not read back.
        let pixels = harness.composite(camera.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    profiler: Some(profile.clone()),
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                let ports = (&meshes, &textures);
                receipt = match camera {
                    Some(camera) => {
                        surface.set_transform_camera(Some(camera));
                        render_viewport_draw_frame(
                            ui,
                            &frame,
                            &[],
                            ports.0,
                            ports.1,
                            &mut navigation,
                            surface,
                        )
                    }
                    None => render_game_draw_frame(
                        ui,
                        &frame,
                        &[],
                        ports.0,
                        ports.1,
                        &mut navigation,
                        surface,
                    ),
                }
                .receipt;
            });
        });
        let waited = (harness.render.renderer.write().callback_resources)
            .get_mut::<Resources>()
            .is_some_and(|resources| resources.surface_banks.finish_pending());
        if receipt.is_fresh_painted() && !waited {
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            return (pixels, profile.sample());
        }
    }
    panic!("the Game view never painted a fresh picture");
}

/// What 100,000 and 1,000,000 particles cost a frame at 1920x1080, moved and
/// drawn by the card, and uploaded as the CPU path does. How long the CPU
/// path takes to move them is `gpu_particle_tick_timing` in rot-behavior.
#[test]
#[ignore = "benchmark: 100,000 and 1,000,000 particles at 1920x1080 on a GPU"]
fn gpu_particle_cost_timing() {
    const WARMUP: usize = 30;
    const SAMPLES: usize = 60;
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    eprintln!(
        "{} ({}), 1920x1080, 1x, {SAMPLES} samples",
        info.name, info.driver_info
    );
    let camera = TransformCameraPose {
        eye: [0.0, 0.0, 30.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(200.0),
        }),
    };
    let scene = scene(Vec::new());
    for count in [100_000_u32, 1_000_000] {
        let settings = ParticleSystem {
            simulate_on_gpu: true,
            start_lifetime: [600.0, 600.0],
            start_speed: [0.1, 0.5],
            start_size: [0.03, 0.06],
            shape: ParticleShape::Box {
                size: [40.0, 25.0, 20.0],
            },
            max_particles: count,
            ..Default::default()
        };
        for on_card in [true, false] {
            let mut game = Game::new(settings.clone(), Mat4::IDENTITY, count);
            game.tick();
            let still = (!on_card).then(|| cpu_frame(&game.frame()));
            let (mut game_us, mut prepare, mut wall) = (Vec::new(), Vec::new(), Vec::new());
            let (mut moved, mut drawn) = (Vec::new(), Vec::new());
            for step in 0..WARMUP + SAMPLES {
                let start = Instant::now();
                let frame = match &still {
                    // A new frame each time, so it is uploaded each time.
                    Some(still) => Arc::new(rot_scene::ribbon::merged(still, &Default::default())),
                    None => {
                        game.tick();
                        gpu_frame(vec![game.frame()])
                    }
                };
                let game_time = start.elapsed().as_secs_f64() * 1e6;
                let start = Instant::now();
                let (_, sample) = render_game(&harness, &scene, frame, Some(camera));
                if step < WARMUP {
                    continue;
                }
                // Copying a still frame is not what the game does.
                game_us.extend(on_card.then_some(game_time));
                wall.push(start.elapsed().as_secs_f64() * 1e3);
                prepare.extend(sample.prepare_us.map(|us| us / 1e3));
                assert!(!matches!(sample.gpu, Gpu::Failed));
                moved.extend(sample.passes.get(GpuPass::Particles).map(|us| us / 1e3));
                drawn.extend(sample.passes.get(GpuPass::Scene).map(|us| us / 1e3));
            }
            let median = |values: &mut Vec<f64>| {
                values.sort_by(f64::total_cmp);
                values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
            };
            let bytes = match on_card {
                true => {
                    let renderer = harness.render.renderer.read();
                    let resources = renderer.callback_resources.get::<Resources>().unwrap();
                    let shared = resources.shared.particle_pipelines.as_ref().unwrap();
                    shared.simulated.bytes()
                }
                false => u64::from(count) * INSTANCE_BYTES,
            };
            eprintln!(
                "{count:>9} {}: game {:.1} us, prepare {:.3} ms, GPU moving {:.3} ms, GPU scene \
                 {:.3} ms, frame to idle {:.3} ms, {:.1} MiB; load {}",
                if on_card {
                    "on the GPU "
                } else {
                    "uploaded   "
                },
                median(&mut game_us),
                median(&mut prepare),
                median(&mut moved),
                median(&mut drawn),
                median(&mut wall),
                bytes as f64 / f64::from(1 << 20),
                load().trim()
            );
        }
    }
}

/// How long the frames take that bring a new renderer up to date, with one
/// to eight systems of about 250,000 particles and 4,096 ticks each. They
/// share one allowance, so more systems take more frames, not longer ones.
#[test]
#[ignore = "benchmark: replaying up to 2,000,000 particles on a GPU"]
fn gpu_particle_replay_timing() {
    let harness = Harness::new([64, 64], 1);
    let settings = ParticleSystem {
        simulate_on_gpu: true,
        start_lifetime: [70.0, 70.0],
        start_size: [0.01, 0.02],
        max_particles: 250_000,
        ..Default::default()
    };
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    eprintln!(
        "{}; load {}",
        harness.render.adapter.get_info().name,
        load.trim()
    );
    for systems in [1, 2, 4, 8] {
        let mut games: Vec<_> = (0..systems)
            .map(|_| Game::new(settings.clone(), Mat4::IDENTITY, 61))
            .collect();
        for game in &mut games {
            (0..4_096).for_each(|_| game.tick());
        }
        harness.reinstall();
        let shoot = || {
            let frame = gpu_frame(games.iter().map(Game::frame).collect());
            let start = Instant::now();
            draw(&harness, frame, false);
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            let shared = resources.shared.particle_pipelines.as_ref().unwrap();
            let unfinished = shared.simulated.unfinished();
            (start.elapsed().as_secs_f64() * 1e3, unfinished)
        };
        let mut times = Vec::new();
        loop {
            let (time, unfinished) = shoot();
            times.push(time);
            if !unfinished {
                break;
            }
            assert!(times.len() < 600, "it catches up");
        }
        let still = shoot().0;
        let total: f64 = times.iter().sum();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{systems} systems: {} frames, median {:.1} ms, longest {:.1} ms, {:.2} s in all; a \
             frame that moves nothing {still:.1} ms",
            times.len(),
            times[times.len() / 2],
            times[times.len() - 1],
            total / 1e3
        );
    }
}
