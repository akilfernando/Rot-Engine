//! Offscreen scene-linear capture for edit-time reflection probe bakes.
use crate::{
    camera_presentation::scene_packet, DrawScene, NavigationOptions, SharedResources, ViewKey,
    ViewResources, COLOR, HDR_COLOR,
};
use glam::{Mat4, Vec3};
use half::f16;
use rot_assets::{Mesh, Texture};
use rot_scene::{DisplayProfile, SceneDrawFrame};
use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI, TAU},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const FACE_SIZE: u32 = 128;
const WIDTH: usize = 512;
const HEIGHT: usize = 256;
const PIXEL_BYTES: usize = 8;
const ROW_BYTES: usize = FACE_SIZE as usize * PIXEL_BYTES;
const ROW_PITCH: usize = ROW_BYTES.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
const FACE_BYTES: usize = ROW_PITCH * FACE_SIZE as usize;
const TIMEOUT: Duration = Duration::from_secs(60);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y),
    (Vec3::Y, Vec3::NEG_Z),
    (Vec3::NEG_Y, Vec3::Z),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
];

/// An immutable edit-time snapshot with its accepted asset contents.
pub struct ProbeCaptureInputs<'a> {
    pub frame: &'a SceneDrawFrame,
    pub meshes: &'a BTreeMap<String, Arc<Mesh>>,
    pub textures: &'a BTreeMap<String, Arc<Texture>>,
    pub position: [f64; 3],
}

/// Private, reusable capture resources. Create and use on a background worker
/// with clones of the host's device and queue. The worker owns no live view.
pub struct ProbeBaker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    gpu: Option<CaptureGpu>,
}

impl ProbeBaker {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            gpu: None,
        }
    }

    /// Render six faces, reporting the number completed. Returns Radiance HDR
    /// bytes. Validation, cancellation and readback errors leave publication to
    /// the caller, which can keep the last successfully authored probe.
    pub fn bake(
        &mut self,
        inputs: ProbeCaptureInputs<'_>,
        cancel: &AtomicBool,
        progress: impl FnMut(u8),
    ) -> Result<Vec<u8>, String> {
        self.capture(
            "Reflection probe",
            inputs,
            cancel,
            progress,
            encode_panorama,
        )
    }

    /// Render the same six faces and project them to the nine diffuse
    /// irradiance coefficients a Light Probe stores.
    pub fn bake_irradiance(
        &mut self,
        inputs: ProbeCaptureInputs<'_>,
        cancel: &AtomicBool,
        progress: impl FnMut(u8),
    ) -> Result<rot_scene::LightProbeSh, String> {
        self.capture("Light probe", inputs, cancel, progress, |faces, job| {
            job.check()?;
            Ok(irradiance_sh(faces))
        })
    }

    fn capture<T>(
        &mut self,
        kind: &'static str,
        inputs: ProbeCaptureInputs<'_>,
        cancel: &AtomicBool,
        progress: impl FnMut(u8),
        finish: impl FnOnce(&[Vec3], &Job<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let eye = Vec3::from_array(inputs.position.map(|value| value as f32));
        if !eye.is_finite() {
            return Err(format!("{kind} position is outside renderer limits"));
        }
        let job = Job {
            kind,
            cancel,
            start: Instant::now(),
        };
        job.check()?;
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = self
            .gpu
            .get_or_insert_with(|| CaptureGpu::new(&self.device, &self.queue))
            .capture(&self.device, &self.queue, inputs, eye, &job, progress);
        let validation = pollster::block_on(scope.pop());
        if result.is_err() || validation.is_some() {
            // A failed operation may have encoded resource work without submitting it.
            self.gpu = None;
        }
        if let Some(error) = validation {
            return Err(format!("{kind} renderer rejected capture: {error}"));
        }
        finish(&result?, &job)
    }
}

struct Job<'a> {
    kind: &'static str,
    cancel: &'a AtomicBool,
    start: Instant,
}

impl Job<'_> {
    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(format!("{} bake cancelled", self.kind));
        }
        if self.start.elapsed() >= TIMEOUT {
            return Err(format!("{} bake timed out", self.kind));
        }
        Ok(())
    }

    fn receive<T>(&self, device: &wgpu::Device, receiver: mpsc::Receiver<T>) -> Result<T, String> {
        loop {
            self.check()?;
            device
                .poll(wgpu::PollType::Poll)
                .map_err(|error| format!("{} GPU readback failed: {error}", self.kind))?;
            match receiver.recv_timeout(POLL_INTERVAL) {
                Ok(value) => return Ok(value),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(format!("{} GPU readback disconnected", self.kind));
                }
            }
        }
    }
}

struct CaptureGpu {
    shared: SharedResources,
    view: ViewResources,
    context: eframe::egui::Context,
    readback: wgpu::Buffer,
}

impl CaptureGpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let mut shared = SharedResources::new(device, queue, COLOR, 1);
        shared.enable_hdr(device, 1);
        shared.occlusion_enabled = false;
        let mut view = ViewResources::new(&shared, device, queue, ViewKey::Scene);
        view.scene_readback = true;
        view.timestamps = None;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("reflection probe scene-linear readback"),
            size: (FACES.len() * FACE_BYTES) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            shared,
            view,
            context: Default::default(),
            readback,
        }
    }

    fn capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        inputs: ProbeCaptureInputs<'_>,
        eye: Vec3,
        job: &Job<'_>,
        mut progress: impl FnMut(u8),
    ) -> Result<Vec<Vec3>, String> {
        let draw = DrawScene {
            particles: None,
            shader_time: 0.0,
            camera_outputs: &[],
            reflection_probes: &[],
            light_probes: &[],
            light_probe_volumes: &[],
            post_volumes: &[],
            flares: &[],
            waters: &[],
            // A picture kept in a file shows every terrain in full.
            pixels: [f32::INFINITY; 2],
            ..DrawScene::from_frame(inputs.frame)
        };
        let navigation = NavigationOptions::default();
        let screen = eframe::egui_wgpu::ScreenDescriptor {
            size_in_pixels: [FACE_SIZE; 2],
            pixels_per_point: 1.0,
        };
        let projection = Mat4::perspective_rh(FRAC_PI_2, 1.0, 0.05, 10_000.0);
        for (face, (forward, up)) in FACES.into_iter().enumerate() {
            job.check()?;
            let view = Mat4::look_to_rh(eye, forward, up);
            let mut packet = scene_packet(
                draw,
                inputs.meshes,
                inputs.textures,
                &navigation,
                &self.context,
                eframe::egui::Vec2::splat(FACE_SIZE as f32),
                (view, projection, projection),
                eye.extend(1.0).to_array(),
                job.start,
            );
            packet.display = DisplayProfile::SurfaceHdr {
                exposure_stops: 0.0,
            };
            packet.fog = None;
            // A bake lights every layer, as Baked Lighting does.
            packet.lighting.light_every_layer();
            packet.post_process = None;
            packet.screen_color = None;
            while self.shared.prepare_assets(device, queue, [&packet]) {
                job.check()?;
                device
                    .poll(wgpu::PollType::Poll)
                    .map_err(|error| format!("{} assets could not upload: {error}", job.kind))?;
                std::thread::sleep(POLL_INTERVAL);
            }
            // Static scenery with a loaded bake draws with baked lighting:
            // compile material shaders for that variant.
            let variant = crate::LocalVariant::new(false, false, !packet.baked_lighting.is_empty())
                .with_light_shapes(packet.lighting.shapes.used);
            packet.prepare_surface_shaders(device, &mut self.shared, (1, variant));
            while self.shared.surface_banks.pending() {
                job.check()?;
                std::thread::sleep(POLL_INTERVAL);
            }
            // A finished worker is promoted by the next prepare.
            packet.prepare_surface_shaders(device, &mut self.shared, (1, variant));
            if packet.groups.iter().any(|group| {
                group
                    .binding
                    .surface
                    .as_ref()
                    .is_some_and(|source| self.shared.surface_banks.get(1, source).is_none())
            }) {
                return Err(
                    "A material shader could not be prepared for reflection capture".into(),
                );
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("reflection probe face"),
            });
            packet.encode(
                device,
                queue,
                &screen,
                &mut encoder,
                &mut self.shared,
                &mut self.view,
                false,
                job.start,
                Some([FACE_SIZE; 2]),
            );
            let target = self
                .view
                .target
                .as_ref()
                .filter(|target| {
                    target.format == HDR_COLOR && packet.prepared.load(Ordering::Relaxed)
                })
                .ok_or_else(|| {
                    format!("{} renderer could not draw a scene-linear target", job.kind)
                })?;
            encoder.copy_texture_to_buffer(
                target.color.texture().as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: (face * FACE_BYTES) as u64,
                        bytes_per_row: Some(ROW_PITCH as u32),
                        rows_per_image: Some(FACE_SIZE),
                    },
                },
                wgpu::Extent3d {
                    width: FACE_SIZE,
                    height: FACE_SIZE,
                    depth_or_array_layers: 1,
                },
            );
            // Keep the camera write and this copy together before the next
            // face can write camera state into the same private buffers.
            queue.submit([encoder.finish()]);
            let (send, receive) = mpsc::channel();
            queue.on_submitted_work_done(move || {
                let _ = send.send(());
            });
            job.receive(device, receive)?;
            progress((face + 1) as u8);
        }
        let slice = self.readback.slice(..);
        let (send, receive) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        job.receive(device, receive)?
            .map_err(|error| format!("Could not map {} readback: {error}", job.kind))?;
        let faces = decode_faces(
            &slice
                .get_mapped_range()
                .map_err(|error| format!("Could not read {} pixels: {error}", job.kind))?,
        );
        self.readback.unmap();
        faces
    }
}

/// Decode padded Rgba16Float rows. The standard right-handed view's
/// horizontal axis is the inverse of the axis in ibl_bake.wgsl's cube_dir.
fn decode_faces(bytes: &[u8]) -> Result<Vec<Vec3>, String> {
    if bytes.len() != FACES.len() * FACE_BYTES {
        return Err("Probe readback has an unexpected byte count.".into());
    }
    let mut pixels = Vec::with_capacity(FACES.len() * FACE_SIZE.pow(2) as usize);
    for row in bytes.as_chunks::<ROW_PITCH>().0 {
        for pixel in row[..ROW_BYTES].as_chunks::<PIXEL_BYTES>().0.iter().rev() {
            let channel = |offset| {
                f16::from_bits(u16::from_le_bytes([pixel[offset], pixel[offset + 1]])).to_f32()
            };
            let rgb = Vec3::new(channel(0), channel(2), channel(4));
            if !rgb.is_finite() {
                return Err("Probe captured non-finite radiance. Check unusually bright lights or material shaders.".into());
            }
            pixels.push(rgb.max(Vec3::ZERO));
        }
    }
    Ok(pixels)
}

/// Inverse of ibl_bake.wgsl's cube_dir, in +X, -X, +Y, -Y, +Z, -Z order.
fn cube_coordinates(direction: Vec3) -> (usize, f32, f32) {
    let Vec3 { x, y, z } = direction;
    let a = direction.abs();
    let (face, sx, sy) = if a.x >= a.y && a.x >= a.z {
        if x >= 0.0 {
            (0, -z / a.x, y / a.x)
        } else {
            (1, z / a.x, y / a.x)
        }
    } else if a.y >= a.z {
        if y >= 0.0 {
            (2, x / a.y, -z / a.y)
        } else {
            (3, x / a.y, z / a.y)
        }
    } else if z >= 0.0 {
        (4, x / a.z, y / a.z)
    } else {
        (5, -x / a.z, y / a.z)
    };
    (face, (sx + 1.0) * 0.5, (1.0 - sy) * 0.5)
}

fn sample_cube(faces: &[Vec3], direction: Vec3) -> Vec3 {
    let (face, u, v) = cube_coordinates(direction);
    let size = FACE_SIZE as usize;
    let texel = |uv: f32| (uv * FACE_SIZE as f32 - 0.5_f32).clamp(0.0, FACE_SIZE as f32 - 1.0);
    let x = texel(u);
    let y = texel(v);
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(size - 1);
    let y1 = (y0 + 1).min(size - 1);
    let get = |col, row| faces[(face * size + row) * size + col];
    get(x0, y0)
        .lerp(get(x1, y0), x.fract())
        .lerp(get(x0, y1).lerp(get(x1, y1), x.fract()), y.fract())
}

/// The direction through the centre of a face texel, unnormalized on the
/// unit cube: the inverse of `cube_coordinates`.
fn texel_direction(face: usize, col: usize, row: usize) -> Vec3 {
    let size = FACE_SIZE as f32;
    let sx = 2.0 * (col as f32 + 0.5) / size - 1.0;
    let sy = 1.0 - 2.0 * (row as f32 + 0.5) / size;
    match face {
        0 => Vec3::new(1.0, sy, -sx),
        1 => Vec3::new(-1.0, sy, sx),
        2 => Vec3::new(sx, 1.0, -sy),
        3 => Vec3::new(sx, -1.0, sy),
        4 => Vec3::new(sx, sy, 1.0),
        _ => Vec3::new(-sx, sy, -1.0),
    }
}

/// Diffuse irradiance of captured faces: every texel weighted by its solid
/// angle on the sky's SH basis, then the sky's cosine convolution.
pub(crate) fn irradiance_sh(faces: &[Vec3]) -> rot_scene::LightProbeSh {
    let size = FACE_SIZE as usize;
    let texel_area = 4.0 / (size * size) as f64;
    let mut accum = [glam::DVec3::ZERO; 9];
    for face in 0..FACES.len() {
        for row in 0..size {
            for col in 0..size {
                let direction = texel_direction(face, col, row);
                let length_sq = f64::from(direction.length_squared());
                let solid_angle = texel_area / (length_sq * length_sq.sqrt());
                let radiance = faces[(face * size + row) * size + col].as_dvec3() * solid_angle;
                let basis = crate::ibl_gpu::sh_basis_constants(direction.normalize());
                for (sum, weight) in accum.iter_mut().zip(basis) {
                    *sum += radiance * f64::from(weight);
                }
            }
        }
    }
    crate::ibl_gpu::convolve_sh(accum.map(|sum| sum.as_vec3())).map(|[r, g, b, _]| [r, g, b])
}

/// Captured faces of a uniform radiance, for projection tests.
#[cfg(test)]
pub(crate) fn uniform_faces(radiance: Vec3) -> Vec<Vec3> {
    vec![radiance; FACES.len() * (FACE_SIZE * FACE_SIZE) as usize]
}

fn rgbe(rgb: Vec3) -> [u8; 4] {
    let peak = rgb.max_element();
    if peak < 1.0e-32 {
        return [0; 4];
    }
    // frexp(peak)'s exponent. The decoder reconstructs mantissa * 2^(exponent - 8).
    let exponent = ((peak.to_bits() >> 23) & 0xff) as i32 - 126;
    let mantissa = rgb * 2.0_f32.powi(8 - exponent);
    [
        mantissa.x as u8,
        mantissa.y as u8,
        mantissa.z as u8,
        (exponent + 128) as u8,
    ]
}

fn encode_panorama(faces: &[Vec3], job: &Job<'_>) -> Result<Vec<u8>, String> {
    let header = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {HEIGHT} +X {WIDTH}\n");
    let mut out = Vec::with_capacity(header.len() + HEIGHT * (WIDTH * 4 + 20));
    out.extend_from_slice(header.as_bytes());
    let longitude: [_; WIDTH] =
        std::array::from_fn(|x| (TAU * ((x as f32 + 0.5) / WIDTH as f32 - 0.5)).sin_cos());
    let mut row = [[0u8; 4]; WIDTH];
    for y in 0..HEIGHT {
        job.check()?;
        let (sin_lat, cos_lat) = (PI * (y as f32 + 0.5) / HEIGHT as f32).sin_cos();
        for (value, (sin_lon, cos_lon)) in row.iter_mut().zip(longitude.iter().copied()) {
            let direction = Vec3::new(cos_lon * sin_lat, cos_lat, sin_lon * sin_lat);
            *value = rgbe(sample_cube(faces, direction));
        }
        let [hi, lo] = (WIDTH as u16).to_be_bytes();
        out.extend_from_slice(&[2, 2, hi, lo]);
        // Radiance's modern scanline layout stores four independent channel
        // streams. Literal packets may contain at most 128 consecutive bytes.
        for lane in 0..4 {
            for packet in row.chunks(128) {
                out.push(packet.len() as u8);
                out.extend(packet.iter().map(|value| value[lane]));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use rot_assets::{decode_texture_source, TextureFormat, TextureRole, TextureSourceFormat};
    use rot_scene::{Fog, Object, OpaqueMaterial, Scene, Sky, Transform};

    const TEST_EYE: Vec3 = Vec3::new(4.0, 1.0, -3.0);

    fn decode(bytes: &[u8]) -> Texture {
        let t = decode_texture_source(TextureSourceFormat::Hdr, bytes, TextureRole::BaseColor)
            .expect("capture must import as a Rot HDR texture");
        assert_eq!(t.format, TextureFormat::Rgba16Float);
        assert_eq!([t.width, t.height], [WIDTH as u32, HEIGHT as u32]);
        t
    }

    fn sample(texture: &Texture, direction: Vec3) -> Vec3 {
        let direction = direction.normalize();
        let u = (direction.z.atan2(direction.x) / TAU + 0.5).rem_euclid(1.0);
        let v = direction.y.acos() / PI;
        let x = (u * texture.width as f32) as usize;
        let y = ((v * texture.height as f32) as usize).min(texture.height as usize - 1);
        let offset = (y * texture.width as usize + x) * PIXEL_BYTES;
        let mip = &texture.mips[0].bytes;
        Vec3::from_array([0, 2, 4].map(|channel| {
            f16::from_le_bytes(
                mip[offset + channel..offset + channel + 2]
                    .try_into()
                    .unwrap(),
            )
            .to_f32()
        }))
    }

    #[test]
    fn panorama_preserves_hdr_and_cube_orientation() {
        // Draw a direction-encoded scene analytically in the actual view's
        // pixel basis. The HDR importer is the independent round-trip reader.
        let mut readback = Vec::with_capacity(FACES.len() * FACE_BYTES);
        for (forward, up) in FACES {
            let view = Mat4::look_to_rh(Vec3::ZERO, forward, up).inverse();
            for y in 0..FACE_SIZE {
                let v = 1.0 - 2.0 * (y as f32 + 0.5) / FACE_SIZE as f32;
                for x in 0..FACE_SIZE {
                    let u = 2.0 * (x as f32 + 0.5) / FACE_SIZE as f32 - 1.0;
                    let ray = view.transform_vector3(Vec3::new(u, v, -1.0)).normalize();
                    let rgb = Vec3::splat(3.0) + ray * 2.0;
                    for channel in rgb.extend(1.0).to_array() {
                        readback.extend_from_slice(&f16::from_f32(channel).to_le_bytes());
                    }
                }
                readback.resize(readback.len() + ROW_PITCH - ROW_BYTES, 0xff);
            }
        }
        let cancel = AtomicBool::new(false);
        let job = Job {
            kind: "Reflection probe",
            cancel: &cancel,
            start: Instant::now(),
        };
        let bytes = encode_panorama(&decode_faces(&readback).unwrap(), &job).unwrap();
        let texture = decode(&bytes);
        for (forward, up) in FACES {
            for ray in [forward, forward + up * 0.61 + forward.cross(up) * -0.33] {
                let got = sample(&texture, ray);
                let expected = Vec3::splat(3.0) + ray.normalize() * 2.0;
                assert!(
                    (got - expected).abs().max_element() < 0.06,
                    "{ray} → {got}, expected {expected}"
                );
            }
        }
        cancel.store(true, Ordering::Release);
        assert_eq!(
            encode_panorama(&decode_faces(&readback).unwrap(), &job).unwrap_err(),
            "Reflection probe bake cancelled"
        );
    }

    #[test]
    fn texel_directions_invert_the_cube_lookup() {
        let colour = |d: Vec3| d.normalize() * 0.5 + Vec3::splat(0.5);
        let size = FACE_SIZE as usize;
        let mut faces = Vec::new();
        for face in 0..FACES.len() {
            for row in 0..size {
                for col in 0..size {
                    faces.push(colour(texel_direction(face, col, row)));
                }
            }
        }
        for direction in [
            Vec3::X,
            Vec3::NEG_Y,
            Vec3::new(0.3, 0.8, -0.5),
            Vec3::new(-0.7, -0.2, 0.6),
            Vec3::new(0.1, -0.4, -0.9),
        ] {
            let got = sample_cube(&faces, direction);
            assert!(
                (got - colour(direction)).abs().max_element() < 0.02,
                "{direction}: {got}"
            );
        }
    }

    #[test]
    fn light_probe_projection_lights_a_normal_facing_an_amber_face() {
        let amber = Vec3::new(4.0, 1.6, 0.3);
        let mut faces = uniform_faces(Vec3::splat(0.1));
        let face = (FACE_SIZE * FACE_SIZE) as usize;
        faces[..face].fill(amber);
        let sh = irradiance_sh(&faces).map(|[r, g, b]| [r, g, b, 0.0]);
        let facing = crate::ibl_gpu::eval_sh_irradiance(&sh, Vec3::X);
        let away = crate::ibl_gpu::eval_sh_irradiance(&sh, Vec3::NEG_X);
        let side = crate::ibl_gpu::eval_sh_irradiance(&sh, Vec3::Z);
        assert!(facing.x > away.x * 4.0, "facing {facing}, away {away}");
        assert!(
            facing.x > side.x && side.x > away.x,
            "{facing} {side} {away}"
        );
        assert!(facing.x > facing.y && facing.y > facing.z, "{facing}");
        // One face at the cosine lobe's peak gives part of its radiance.
        assert!(
            facing.x > amber.x * 0.2 && facing.x < amber.x * 0.6,
            "{facing}"
        );
    }

    fn fixture() -> Scene {
        let mut scene = Scene::authored_empty("capture");
        scene.sky = Some(Sky {
            zenith: [0.04, 0.11, 0.42],
            horizon: [0.14, 0.21, 0.32],
            ground: [0.08, 0.06, 0.02],
            ..Sky::daylight()
        });
        for (id, color, intensity) in [
            ("panel", [1.0, 0.05, 0.025], 8.0),
            ("ceiling", [0.025, 1.0, 0.05], 4.0),
            ("opposite", [0.025, 0.05, 1.0], 2.0),
            ("shutter", [0.0, 0.0, 0.0], 0.0),
        ] {
            scene.materials.insert(
                id.to_owned(),
                OpaqueMaterial {
                    tint: [0.02; 3],
                    emission_color: color,
                    emission_intensity: intensity,
                    ..Default::default()
                },
            );
        }
        for (id, center, scale) in [
            ("panel", [3.0, 0.73, 0.61], [0.12, 0.81, 0.66]),
            ("ceiling", [0.57, 3.0, -0.71], [0.63, 0.12, 0.72]),
            ("opposite", [-3.0, 0.0, 0.0], [0.12, 0.90, 0.90]),
            ("shutter", [2.3, 0.55, 2.5], [0.13, 0.87, 0.73]),
        ] {
            scene.objects.push(Object {
                transform: Transform {
                    translation: (Vec3::from_array(center) + TEST_EYE).to_array(),
                    scale,
                    ..Default::default()
                },
                material: Some(id.to_owned()),
                ..Object::cube(id, None)
            });
        }
        scene
    }

    pub(crate) fn vulkan_baker() -> ProbeBaker {
        let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        crate::configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("Vulkan adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .expect("Vulkan device");

        ProbeBaker::new(device, queue)
    }

    #[test]
    #[ignore = "offscreen Vulkan reflection probe capture"]
    fn reflection_capture_gpu_probe() {
        let mut baker = vulkan_baker();
        let meshes = BTreeMap::new();
        let textures = BTreeMap::new();
        let cancel = AtomicBool::new(false);
        let mut capture = |scene, label| {
            let mut progress = Vec::new();
            let start = Instant::now();
            let bytes = baker
                .bake(
                    ProbeCaptureInputs {
                        frame: &SceneDrawFrame::new(scene, None),
                        meshes: &meshes,
                        textures: &textures,
                        position: TEST_EYE.as_dvec3().to_array(),
                    },
                    &cancel,
                    |faces| progress.push(faces),
                )
                .unwrap();
            assert_eq!(progress, [1, 2, 3, 4, 5, 6]);
            eprintln!(
                "{label}: {:.1} ms, {} Radiance bytes",
                start.elapsed().as_secs_f64() * 1000.0,
                bytes.len()
            );
            bytes
        };

        let mut scene = fixture();
        let first = capture(scene.clone(), "cold capture");
        scene.display = DisplayProfile::SurfaceHdr {
            exposure_stops: 5.0,
        };
        scene.fog = Some(Fog {
            density: 4.0,
            ..Fog::mist()
        });
        let with_exposure = capture(scene.clone(), "warm unchanged capture");
        assert_eq!(
            first, with_exposure,
            "display exposure or fog entered the raw capture"
        );
        scene
            .objects
            .iter_mut()
            .find(|object| object.id == "shutter")
            .unwrap()
            .transform
            .translation[2] = TEST_EYE.z + 0.46;
        let closed = decode(&capture(scene, "warm shutter capture"));
        let open = decode(&first);

        let panel = Vec3::new(3.0, 0.73, 0.61);
        let ceiling = Vec3::new(0.57, 3.0, -0.71);
        let opposite = Vec3::NEG_X;
        let sky_ray = Vec3::new(0.0, 0.4, 1.0).normalize();
        let sky = sample(&open, sky_ray);
        let sky_expected =
            Vec3::new(0.14, 0.21, 0.32).lerp(Vec3::new(0.04, 0.11, 0.42), sky_ray.y.powf(0.55));
        assert!(
            (sky - sky_expected).abs().max_element() < 0.02,
            "{sky}, expected {sky_expected}"
        );
        let open_panel = sample(&open, panel);
        let closed_panel = sample(&closed, panel);
        let open_ceiling = sample(&open, ceiling);
        let open_opposite = sample(&open, opposite);
        eprintln!("probe raw RGB open={open_panel}, closed={closed_panel}, ceiling={open_ceiling}, opposite={open_opposite}");
        assert!(open_panel.x > 5.0 && open_panel.y < 1.0, "{open_panel}");
        assert!(sample(&open, panel * Vec3::new(1.0, 1.0, -1.0)).x < 1.0);
        assert!(sample(&open, panel * Vec3::new(1.0, -1.0, 1.0)).x < 1.0);
        assert!(
            open_ceiling.y > 2.0 && open_ceiling.x < 1.0,
            "{open_ceiling}"
        );
        assert!(sample(&open, ceiling * Vec3::new(1.0, -1.0, 1.0)).y < 1.0);
        assert!(closed_panel.x < 1.0, "{closed_panel}");
        assert!(
            open_opposite.z > 1.0 && open_opposite.x < 1.0,
            "{open_opposite}"
        );
        assert_eq!(open_opposite, sample(&closed, opposite));
        if let Some(path) = std::env::var_os("ROT_WORKSHOP_PROBE_OUT") {
            export_workshop(&mut baker, std::path::Path::new(&path));
        }
    }

    /// Optional sample asset regeneration through the same capture path. The
    /// existing sample uses built-in meshes and a procedural sky.
    fn export_workshop(baker: &mut ProbeBaker, output: &std::path::Path) {
        use rot_scene::{component_scene::ComponentScene, ComponentDrawPlan};
        use std::io::Write;

        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/beacon-workshop/workshop.scene.json");
        let scene = ComponentScene::read_json(std::fs::File::open(&sample).unwrap())
            .expect("workshop sample must parse");
        let workshop = scene
            .objects
            .iter()
            .position(|object| object.id == "workshop")
            .unwrap();
        let position = scene.world_matrices().unwrap()[workshop]
            .w_axis
            .truncate()
            .to_array();
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
        let start = Instant::now();
        let bytes = baker
            .bake(
                ProbeCaptureInputs {
                    frame: &frame,
                    meshes: &BTreeMap::new(),
                    textures: &BTreeMap::new(),
                    position,
                },
                &AtomicBool::new(false),
                |_| {},
            )
            .expect("bake stock workshop");
        decode(&bytes);
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(output)
            .expect("create a new workshop evidence file")
            .write_all(&bytes)
            .unwrap();
        eprintln!(
            "Workshop {:?} from {position:?} in {:.1} ms ({} bytes) to {:?}",
            sample,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes.len(),
            output
        );
    }
}
