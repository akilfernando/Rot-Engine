//! A view whose host asked for it keeps its last image while nothing it
//! draws has changed (P5B-298). An editor asks for the Scene views nobody
//! is using, so a second view beside the one being orbited costs its draw
//! list and no scene pass.
//!
//! The comparison is over the whole prepared frame. What changes without
//! the frame saying so (particles, canvases in the world, camera textures,
//! level of detail fades) is never kept.
use super::*;
use std::{
    any::Any,
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
};

/// What the kept image shows. Shared sources are held so that another one
/// cannot take their address while the image lives.
pub(super) struct StillImage {
    hash: u64,
    _held: Vec<Held>,
}

type Held = Arc<dyn Any + Send + Sync>;

/// Collects a frame's values.
#[derive(Default)]
pub(super) struct Sum {
    hasher: DefaultHasher,
    held: Vec<Held>,
}

impl Write for Sum {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.hasher.write(text.as_bytes());
        Ok(())
    }
}

impl Sum {
    pub(super) fn add(&mut self, value: impl Hash) {
        value.hash(&mut self.hasher);
    }

    /// Plain numbers, by their bits.
    pub(super) fn bytes<T: bytemuck::NoUninit>(&mut self, values: &[T]) {
        values.len().hash(&mut self.hasher);
        self.hasher.write(bytemuck::cast_slice(values));
    }

    /// A small settings value, by its printed fields.
    pub(super) fn printed(&mut self, value: &impl std::fmt::Debug) {
        write!(self, "{value:?};").expect("a hash accepts every text");
    }

    /// A shared source, by its address.
    pub(super) fn shared<T: Send + Sync + 'static>(&mut self, source: &Arc<T>) {
        (Arc::as_ptr(source) as usize).hash(&mut self.hasher);
        self.held.push(source.clone());
    }
}

impl StillImage {
    /// Whether this image shows what `next` would.
    pub(super) fn shows(&self, next: &Self) -> bool {
        self.hash == next.hash
    }

    /// The frame's identity, drawn into a target of this size and form, or
    /// `None` when its host wants it drawn or it may change by itself.
    pub(super) fn of(
        callback: &SceneCallback,
        target: (bool, wgpu::TextureFormat, u32, [u32; 2]),
        pixels_per_point: f32,
    ) -> Option<Self> {
        let evidence = &callback.receipt.0;
        if !evidence.keep_still || evidence.profiler.is_some() || evidence.debugger.is_some() {
            return None;
        }
        // Every field is named, so a new one has to be decided here.
        let SceneCallback {
            receipt: _,
            groups,
            particles,
            skin_matrices,
            camera,
            inv_camera: _,
            cluster_camera,
            camera_view,
            camera_projection,
            show_editor_grid,
            camera_eye_mode,
            display,
            background,
            sky,
            sky_image,
            reflection_probes,
            light_probes,
            baked_lighting,
            fog,
            post_process,
            motion,
            flares,
            underwater,
            velocity,
            post_extras,
            shading_mode,
            // Another effect invalidates the image before this is read.
            screen_color: _,
            lighting,
            size,
            cpu_us: _,
            culled_objects: _,
            shadow,
            context: _,
            prepared: _,
            quality,
            fixed_size,
            debug_lines,
            shadow_distance,
            wind,
        } = callback;
        if particles.is_some()
            || motion.is_some()
            || velocity.is_some()
            || flares.is_some()
            || underwater.is_some()
            || debug_lines.is_some()
        {
            return None;
        }
        let mut sum = Sum::default();
        sum.printed(&target);
        sum.add(pixels_per_point.to_bits());
        for group in groups {
            let DrawGroup {
                double_sided,
                alpha_mode,
                key,
                primitive,
                binding,
                // Each source's address is in `key` or `binding`, and the
                // renderer keeps it while a view draws it.
                texture: _,
                roughness: _,
                metallic: _,
                normal: _,
                emissive: _,
                occlusion: _,
                layers: _,
                layer_normals: _,
                mesh: _,
                lod_bounds: _,
                occluder_hint: _,
                instances,
                range,
                visible_range,
                casts_shadows,
                fade,
                terrain,
            } = group;
            if binding.render_texture.is_some()
                || matches!(
                    fade,
                    lod_fade::GroupFade::Arriving(_) | lod_fade::GroupFade::Leaving(_)
                )
            {
                return None;
            }
            sum.add((double_sided, alpha_mode, key, primitive, binding));
            sum.add((range, visible_range, casts_shadows));
            sum.bytes(instances);
            if let Some(terrain) = terrain {
                sum.add(terrain.look());
            }
        }
        sum.add(skin_matrices.len());
        for matrix in skin_matrices {
            sum.bytes(&matrix.to_cols_array());
        }
        sum.bytes(camera);
        sum.bytes(camera_view);
        sum.bytes(camera_projection);
        sum.bytes(camera_eye_mode);
        sum.bytes(wind);
        sum.printed(cluster_camera);
        sum.add((show_editor_grid, shading_mode.id()));
        sum.printed(&(display, background, sky, fog, post_process));
        sum.printed(&(size, shadow, quality, fixed_size, shadow_distance));
        if let Some((image, turn)) = sky_image {
            sum.shared(image);
            sum.add(turn.to_bits());
        }
        reflection_probes.sum(&mut sum);
        light_probes.sum(&mut sum);
        baked_lighting.sum(&mut sum);
        post_extras.sum(&mut sum);
        lighting.sum(&mut sum)?;
        Some(Self {
            hash: sum.hasher.finish(),
            _held: sum.held,
        })
    }
}

impl PackedLighting {
    /// `None` for 2D lights, whose shadows are drawn from the sprites.
    fn sum(&self, sum: &mut Sum) -> Option<()> {
        let Self {
            uniform,
            shared_values,
            local_lights,
            local_shadow_casters,
            shapes,
            lights_2d,
            shaft_lights,
        } = self;
        if lights_2d.is_some() {
            return None;
        }
        sum.bytes(std::slice::from_ref(uniform));
        sum.bytes(shared_values);
        sum.bytes(local_lights);
        sum.printed(local_shadow_casters);
        sum.add(shaft_lights);
        sum.bytes(&shapes.rows);
        sum.add(shapes.used);
        let (rows, pictures) = shapes.cookies.parts();
        sum.printed(&rows);
        for picture in pictures {
            sum.shared(picture);
        }
        Some(())
    }
}
