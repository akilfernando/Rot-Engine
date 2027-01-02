//! Disposable render input for native viewports while the shared viewport
//! consumes legacy draw objects. This projection is never written to disk.
use super::{
    Camera, CameraMatrices, CameraState, DrawScene, NavigationOptions, ViewPreset,
    ViewportInteraction, ViewportSurface,
};
use eframe::egui;
use glam::{DMat4, DVec3, EulerRot, Mat3, Mat4, Quat, Vec3};
use rot_scene::component_scene::{self, Component, ComponentScene, Geometry};
use rot_scene::{
    Light, LightKind, Lighting, Object, Scene, SceneError, Transform, MAX_CLUSTERED_LOCAL_LIGHTS,
    MAX_DIRECTIONAL_LIGHTS,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// Render-only draw data. The matrices stay aligned with the draw rows even
/// when several mesh components belong to one object.
#[derive(Clone, Debug)]
struct PreviewSkinBinding {
    joint_indices: Vec<usize>,
    inverse_bind_matrices: Vec<DMat4>,
    /// Set on the skin of a sprite with a 2D rig.
    mirror: Option<rot_scene::sprite_rig::SpriteMirror>,
}

#[derive(Clone, Debug)]
struct PreviewSkin {
    object_worlds: Vec<DMat4>,
    draw_skins: Vec<Option<usize>>,
    skin_bindings: Vec<PreviewSkinBinding>,
    skin_matrices: Vec<Mat4>,
    skin_ranges: Vec<(u32, u32)>,
}

/// The Path Meshes of a preview, the generated meshes beside them and where
/// every object is.
#[derive(Clone, Debug)]
struct PreviewPathMeshes {
    rows: rot_scene::path_mesh::PathMeshRows,
    others: rot_scene::tilemap::GeneratedMeshes,
    worlds: Vec<DMat4>,
}

#[derive(Clone, Debug)]
pub struct ComponentPreview {
    scene: Arc<Scene>,
    matrices: Vec<Mat4>,
    /// A draw's own matrix under its object's, such as a sprite's rectangle.
    locals: Vec<Option<DMat4>>,
    /// Rows whose vertices Vertex Snap offers: Mesh Renderers and sprites.
    vertex_rows: Vec<bool>,
    lod_rows: rot_scene::MeshLodRows,
    foliage_rows: rot_scene::foliage::FoliageRows,
    /// Cast Shadows other than On, as in the Play draw plan.
    shadow_rows: rot_scene::ShadowCastRows,
    shape_rows: rot_scene::ShapeRows,
    /// The row of each Mesh Renderer with an imported mesh, by component.
    mesh_rows: Arc<BTreeMap<String, usize>>,
    /// Static Mesh Renderers and their baked lighting, as in the Play draw plan.
    static_rows: rot_scene::StaticRows,
    skin: Option<Box<PreviewSkin>>,
    /// Sorted owner indices parallel to the enabled, bound probe descriptors.
    probe_owners: Vec<usize>,
    /// Sorted owner indices parallel to the baked, enabled Light Probes.
    light_probe_owners: Vec<usize>,
    /// Baked, enabled Light Probe Volumes and their sorted owner indices.
    light_probe_volumes: Vec<rot_scene::ResolvedLightProbeVolume>,
    light_probe_volume_owners: Vec<usize>,
    /// Enabled Post Process Volumes, resolved for the Scene view's camera
    /// when it draws; none in a scene without one.
    post_volumes: Option<Box<PreviewVolumes>>,
    /// Lens Flares that show something; none in a scene without one.
    flares: Option<Box<PreviewFlares>>,
    /// Waters with Underwater on; none in a scene without one.
    waters: Option<Box<PreviewWaters>>,
    wind_zones: PreviewWindZones,
    /// Light 2Ds that give light; none in a scene without one.
    lights_2d: Option<Box<PreviewLights2d>>,
    /// Without a Light 2D, Lit sprites show their own colours.
    own_sprite_colors: bool,
    /// Cameras whose Post-processing is not Scene, for the camera feeds the
    /// Scene view shows; the Scene view's own camera never takes one.
    camera_looks: Option<Arc<[rot_scene::camera_post::CameraLook]>>,
    /// Cameras that hide a layer, for the camera feeds the Scene view shows.
    camera_culling: Option<Arc<[rot_scene::camera_culling::CameraCulling]>>,
    /// Objects' layers with the project's settings, while a camera hides one.
    object_layers: Option<Arc<rot_scene::camera_culling::ObjectLayers>>,
    unpickable: BTreeSet<String>,
    light_budget_exceeded: bool,
    /// Sorting Orders other than 0, as in the Play draw plan.
    sprites: Option<Arc<rot_scene::sprite::SpriteFrame>>,
    /// Tilemap meshes, as in the Play draw plan.
    generated: rot_scene::tilemap::GeneratedMeshes,
    /// What the Path Meshes among them are made from; none without one.
    path_meshes: Option<Box<PreviewPathMeshes>>,
    cameras: Option<Arc<PreviewCameras>>,
    /// Canvases in the world, where their objects are now.
    ui_world: Option<Arc<rot_scene::game_ui::world::UiWorldFrame>>,
    static_hud: Option<Arc<(rot_scene::hud::Hud, rot_scene::hud::ResolvedHud)>>,
}

#[derive(Clone, Debug)]
struct PreviewVolumes {
    /// Where their objects are now.
    frames: Vec<rot_scene::post_volume::VolumeFrame>,
    /// Sorted owner indices parallel to `frames`.
    owners: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
struct PreviewFlares {
    flares: Vec<rot_scene::lens_flare::DrawFlare>,
    /// Where their objects are now.
    worlds: Vec<DMat4>,
    /// Sorted owner indices parallel to both.
    owners: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
struct PreviewWaters {
    /// Each Water with its object's ID and where the object is now.
    placed: Vec<(Arc<str>, rot_scene::water::Water, DMat4)>,
    /// Sorted owner indices parallel to `placed`.
    owners: Vec<usize>,
    /// Those with a space under them.
    drawn: Vec<rot_scene::water_volume::DrawWater>,
}

impl PreviewWaters {
    fn of(
        scene: &ComponentScene,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        hidden: &BTreeSet<String>,
        world: &[DMat4],
    ) -> Option<Box<Self>> {
        let mut preview = Self::default();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] || hidden.contains(&object.id) {
                continue;
            }
            for part in object.components.iter().filter(|part| part.enabled) {
                let Component::Water(water) = &part.kind else {
                    continue;
                };
                if water.underwater {
                    (preview.placed).push((object.id.as_str().into(), water.clone(), world[owner]));
                    preview.owners.push(owner);
                }
            }
        }
        preview.resolve();
        (!preview.placed.is_empty()).then(|| Box::new(preview))
    }

    fn resolve(&mut self) {
        self.drawn = (self.placed.iter())
            .filter_map(|(id, water, world)| {
                rot_scene::water_volume::DrawWater::resolve(id, water, *world)
            })
            .collect();
    }

    fn move_object(&mut self, owner: usize, mut place: impl FnMut(&mut DMat4)) {
        let mut moved = false;
        for (slot, _) in (self.owners.iter().enumerate()).filter(|(_, &index)| index == owner) {
            place(&mut self.placed[slot].2);
            moved = true;
        }
        if moved {
            self.resolve();
        }
    }
}

/// The Wind Zones shown, in scene order.
#[derive(Clone, Debug, Default)]
struct PreviewWindZones {
    placed: Vec<rot_scene::wind_zone::ZoneAt>,
    /// Sorted owner indices parallel to `placed`.
    owners: Vec<usize>,
}

impl PreviewWindZones {
    fn of(
        scene: &ComponentScene,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        hidden: &BTreeSet<String>,
        world: &[DMat4],
    ) -> Self {
        let mut preview = Self::default();
        for (owner, object) in scene.objects.iter().enumerate() {
            for part in object.components.iter().filter(|part| part.enabled) {
                let Component::WindZone(zone) = &part.kind else {
                    continue;
                };
                if hierarchy.effectively_enabled[owner] && !hidden.contains(&object.id) {
                    preview.placed.push(rot_scene::wind_zone::ZoneAt {
                        zone: zone.clone(),
                        world: world[owner],
                    });
                    preview.owners.push(owner);
                }
            }
        }
        preview
    }

    fn move_object(&mut self, owner: usize, mut place: impl FnMut(&mut DMat4)) {
        for (zone, _) in (self.placed.iter_mut().zip(&self.owners)).filter(|(_, &at)| at == owner) {
            place(&mut zone.world);
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PreviewLights2d {
    lights: Vec<rot_scene::light_2d::DrawLight2d>,
    /// Where their objects are now.
    worlds: Vec<DMat4>,
    /// Sorted owner indices parallel to both.
    owners: Vec<usize>,
}

#[derive(Debug)]
struct PreviewCameras {
    transform: Option<rot_scene::component_scene::TransformCameraPose>,
    active: Option<rot_scene::ActiveCamera>,
    outputs: Option<Arc<[rot_scene::camera_output::CameraOutputView]>>,
}

impl PreviewLights2d {
    fn of(
        scene: &ComponentScene,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        hidden: &BTreeSet<String>,
        world: &[DMat4],
        layers: &rot_scene::sorting_layers::SortingLayers,
    ) -> Option<Box<Self>> {
        use rot_scene::light_2d::DrawLight2d;
        let mut preview = Self::default();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] || hidden.contains(&object.id) {
                continue;
            }
            for slot in 0..object.components.len() {
                let light = DrawLight2d::resolve(object, slot, world[owner], layers, None);
                if let Some(light) = light {
                    preview.lights.push(light);
                    preview.worlds.push(world[owner]);
                    preview.owners.push(owner);
                }
            }
        }
        (!preview.lights.is_empty()).then(|| Box::new(preview))
    }
}

impl PreviewFlares {
    fn of(
        scene: &ComponentScene,
        hierarchy: &rot_scene::component_scene::ObjectHierarchy,
        hidden: &BTreeSet<String>,
        world: &[DMat4],
        lighting: &Lighting,
    ) -> Option<Box<Self>> {
        let mut preview = Self::default();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] || hidden.contains(&object.id) {
                continue;
            }
            for slot in 0..object.components.len() {
                let flare = rot_scene::lens_flare::DrawFlare::resolve(
                    object,
                    slot,
                    world[owner],
                    lighting,
                    None,
                );
                if let Some(flare) = flare {
                    preview.flares.push(flare);
                    preview.worlds.push(world[owner]);
                    preview.owners.push(owner);
                }
            }
        }
        (!preview.flares.is_empty()).then(|| Box::new(preview))
    }
}

fn view_projection((view, projection): CameraMatrices) -> Mat4 {
    Mat4::from_cols_array_2d(&projection) * Mat4::from_cols_array_2d(&view)
}

fn sample(
    matrices: CameraMatrices,
    rect: egui::Rect,
    position: egui::Pos2,
) -> Option<(Mat4, [f32; 2])> {
    if !rect.is_finite() || !rect.is_positive() || !rect.contains(position) {
        return None;
    }
    let x = (position.x - rect.left()) / rect.width() * 2.0 - 1.0;
    let y = 1.0 - (position.y - rect.top()) / rect.height() * 2.0;
    Some((view_projection(matrices), [x, y]))
}

impl ComponentPreview {
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Sort keys and cells of 2D draws that differ from their materials.
    pub fn sprite_table(&self) -> Option<&rot_scene::sprite::SpriteFrame> {
        self.sprites.as_deref()
    }

    pub fn has_player_camera(&self) -> bool {
        self.transform_camera().is_some() || self.scene.player_view.is_some()
    }

    pub fn transform_camera(&self) -> Option<rot_scene::component_scene::TransformCameraPose> {
        self.cameras
            .as_deref()
            .and_then(|cameras| cameras.transform)
    }

    pub fn active_camera(&self) -> Option<&rot_scene::ActiveCamera> {
        self.cameras
            .as_deref()
            .and_then(|cameras| cameras.active.as_ref())
    }

    pub fn static_hud(&self) -> Option<(&rot_scene::hud::Hud, &rot_scene::hud::ResolvedHud)> {
        self.static_hud
            .as_deref()
            .map(|(hud, resolved)| (hud, resolved))
    }

    pub fn scene_snapshot(&self) -> Arc<Scene> {
        Arc::clone(&self.scene)
    }

    /// A display-only edit leaves draw rows, poses and asset bindings intact.
    #[allow(clippy::too_many_arguments)]
    pub fn set_display(
        &mut self,
        display: rot_scene::DisplayProfile,
        background: Option<rot_scene::BackgroundColor>,
        sky: Option<rot_scene::Sky>,
        fog: Option<rot_scene::Fog>,
        post_process: Option<rot_scene::PostProcess>,
        screen_color: Option<std::sync::Arc<str>>,
        sky_image: Option<rot_scene::SkyImage>,
    ) {
        let scene = Arc::make_mut(&mut self.scene);
        scene.sky_image = sky_image;
        scene.display = display;
        scene.background = background;
        scene.sky = sky;
        scene.fog = fog;
        scene.post_process = post_process;
        scene.screen_color = screen_color;
    }

    /// A Shadow Distance edit leaves draw rows, poses and asset bindings intact.
    pub fn set_shadow_distance(&mut self, shadow_distance: Option<f32>) {
        Arc::make_mut(&mut self.scene).shadow_distance = shadow_distance;
    }

    pub fn set_wind(&mut self, wind: Option<rot_scene::wind::Wind>) {
        Arc::make_mut(&mut self.scene).wind = wind;
    }

    pub fn draw_matrices(&self) -> &[Mat4] {
        &self.matrices
    }

    /// Refresh transient translations from committed double-precision world positions.
    pub fn set_translated_rows(
        &mut self,
        draw_rows: &[(usize, DVec3)],
        light_positions: &[(String, DVec3)],
        displacement: DVec3,
    ) -> Result<(), SceneError> {
        for &(row, original) in draw_rows {
            let position = (original + displacement).as_vec3();
            if !position.is_finite() {
                return Err(SceneError::Invalid(
                    "world move exceeds renderer precision".into(),
                ));
            }
            self.matrices[row].w_axis = position.extend(1.0);
        }
        if !light_positions.is_empty() {
            let Lighting::Authored { lights, .. } = &mut Arc::make_mut(&mut self.scene).lighting
            else {
                unreachable!("preview light IDs require authored lighting");
            };
            for (id, original) in light_positions {
                let light = lights.get_mut(id).expect("preview light ID");
                light.transform.translation = (original + displacement).as_vec3().to_array();
                light.transform.validate()?;
            }
        }
        Ok(())
    }

    /// Stage matrices and light poses for touched objects using the same projection
    /// as an authored refresh. Light kind and shadow settings stay on the light.
    pub fn set_transformed_rows<'a>(
        &mut self,
        draws: impl Iterator<Item = (usize, DMat4)>,
        lights: impl Iterator<Item = (&'a str, DMat4, Option<glam::DQuat>)>,
    ) -> Result<(), SceneError> {
        for (row, world) in draws {
            let object = &self.scene.objects[row];
            self.matrices[row] = draw_matrix(local_world(&self.locals, row, world), &object.id)?;
        }
        let mut lights = lights.peekable();
        if lights.peek().is_some() {
            let Lighting::Authored {
                lights: authored, ..
            } = &mut Arc::make_mut(&mut self.scene).lighting
            else {
                unreachable!("preview light IDs require authored lighting");
            };
            for (id, world, rotation) in lights {
                let light = authored.get_mut(id).expect("preview light ID");
                let cookie = light.cookie.is_some();
                light.transform = light_transform(world, (&light.kind, cookie), id, rotation)?;
            }
        }
        Ok(())
    }

    /// Check a transformed committed light before editing the authored scene.
    pub fn validate_light_world(&self, id: &str, world: DMat4) -> Result<(), SceneError> {
        if let Some(light) = self.scene.lighting.light(id) {
            // Spot orientation is a finite rigid rotation of authored Euler
            // values. Its affine position is the only scale-dependent input.
            let rotation = light.kind.is_turned().then_some(glam::DQuat::IDENTITY);
            light_transform(world, (&light.kind, light.cookie.is_some()), id, rotation)?;
        }
        Ok(())
    }

    /// Apply a prepared animation preview without publishing a partial pose.
    pub fn set_sampled_rows<'a>(
        &mut self,
        draws: impl Iterator<Item = (usize, DMat4)>,
        lights: impl Iterator<Item = (&'a str, DMat4, Option<glam::DQuat>)>,
    ) -> Result<(), SceneError> {
        let draws = draws
            .map(|(row, world)| {
                draw_matrix(
                    local_world(&self.locals, row, world),
                    &self.scene.objects[row].id,
                )
                .map(|matrix| (row, matrix))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let lights = lights
            .map(|(id, world, rotation)| {
                let light = self.scene.lighting.light(id).expect("preview light ID");
                let kind = (&light.kind, light.cookie.is_some());
                light_transform(world, kind, id, rotation).map(|pose| (id, pose))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (row, matrix) in draws {
            self.matrices[row] = matrix;
        }
        if !lights.is_empty() {
            let Lighting::Authored {
                lights: authored, ..
            } = &mut Arc::make_mut(&mut self.scene).lighting
            else {
                unreachable!("preview light IDs require authored lighting");
            };
            for (id, pose) in lights {
                authored.get_mut(id).expect("preview light ID").transform = pose;
            }
        }
        Ok(())
    }

    /// Show one blend shape of a Mesh Renderer at this weight.
    pub fn set_shape(&mut self, component: &str, name: &str, weight: f32) {
        if let Some(&row) = self.mesh_rows.get(component) {
            self.shape_rows = self.shape_rows.with_weight(row, name, weight);
        }
    }

    /// The weight one blend shape of a Mesh Renderer is shown at.
    pub fn shape(&self, component: &str, name: &str) -> f32 {
        let row = self.mesh_rows.get(component);
        row.and_then(|&row| self.shape_rows.row(row))
            .map_or(0.0, |weights| weights.get(name))
    }

    pub fn light_budget_exceeded(&self) -> bool {
        self.light_budget_exceeded
    }

    pub fn has_skinning(&self) -> bool {
        self.skin.is_some()
    }

    pub fn tracks_world_transforms(&self) -> bool {
        self.skin.is_some()
            || !self.probe_owners.is_empty()
            || !self.light_probe_owners.is_empty()
            || !self.light_probe_volume_owners.is_empty()
            || self.post_volumes.is_some()
            || self.flares.is_some()
            || self.waters.is_some()
            || !self.wind_zones.placed.is_empty()
            || self.lights_2d.is_some()
            || self.path_meshes.is_some()
            || self.ui_world.is_some()
    }

    /// Show Lit sprites in their own colours while the scene has no Light 2D
    /// that gives light, as Prefab Mode does: the scene a prefab is placed
    /// in lights it.
    pub fn with_own_sprite_colors(mut self) -> Self {
        self.own_sprite_colors = true;
        self
    }

    /// Canvases in the world, where their objects are now.
    pub fn ui_world(&self) -> Option<&Arc<rot_scene::game_ui::world::UiWorldFrame>> {
        self.ui_world.as_ref()
    }

    /// Lay Path Meshes with Follow Ground on the terrains among `meshes`,
    /// the project's. Costs nothing in a scene without one.
    pub fn set_ground(
        &mut self,
        component_scene: &ComponentScene,
        meshes: &rot_scene::path_mesh::MeshMap,
    ) -> Result<(), SceneError> {
        let Some(paths) = self
            .path_meshes
            .as_deref_mut()
            .filter(|paths| paths.rows.follow_ground())
        else {
            return Ok(());
        };
        let hierarchy =
            rot_scene::component_scene::ObjectHierarchy::build(&component_scene.objects)?;
        if let Some(rows) = rot_scene::path_mesh::PathMeshRows::plan(
            component_scene,
            &hierarchy.parents,
            &hierarchy.effectively_enabled,
            meshes,
        ) {
            paths.rows = rows;
        }
        self.generated = paths.rows.with(&paths.others, &paths.worlds);
        Ok(())
    }

    /// The mesh made for an object's Path Mesh, drawn or not yet.
    pub fn path_mesh(&self, object: usize) -> Option<Arc<rot_scene::path_mesh::MadeMesh>> {
        let paths = self.path_meshes.as_deref()?;
        let planned = paths
            .rows
            .planned()
            .iter()
            .find(|planned| planned.owner == object)?;
        Some(planned.made(&paths.worlds))
    }

    /// Make Path Meshes again after an object they read was moved.
    fn move_path_meshes(&mut self, mut moved: impl FnMut(&mut [DMat4]) -> Vec<usize>) {
        let Some(paths) = self.path_meshes.as_deref_mut() else {
            return;
        };
        let moved = moved(&mut paths.worlds);
        if moved.into_iter().any(|object| paths.rows.reads(object)) {
            self.generated = paths.rows.with(&paths.others, &paths.worlds);
        }
    }

    fn move_owner_probes(&mut self, owner: usize, position: DVec3) -> Result<(), SceneError> {
        let owned = |owners: &[usize]| {
            let first = owners.partition_point(|&index| index < owner);
            let count = owners[first..]
                .iter()
                .take_while(|&&index| index == owner)
                .count();
            first..first + count
        };
        let reflections = owned(&self.probe_owners);
        let lights = owned(&self.light_probe_owners);
        if reflections.is_empty() && lights.is_empty() {
            return Ok(());
        }
        let center = position.as_vec3();
        if !center.is_finite() {
            return Err(SceneError::Invalid(
                "Probe position exceeds render precision.".into(),
            ));
        }
        let scene = Arc::make_mut(&mut self.scene);
        for probe in &mut scene.reflection_probes[reflections] {
            probe.center = center.to_array();
        }
        for probe in &mut scene.light_probes[lights] {
            probe.center = center.to_array();
        }
        Ok(())
    }

    fn move_owner_volumes(&mut self, owner: usize, mut place: impl FnMut(&mut DMat4)) {
        let first = self
            .light_probe_volume_owners
            .partition_point(|&index| index < owner);
        for (slot, _) in self.light_probe_volume_owners[first..]
            .iter()
            .enumerate()
            .take_while(|(_, &index)| index == owner)
        {
            place(&mut self.light_probe_volumes[first + slot].world);
        }
        if let Some(canvases) = &mut self.ui_world {
            Arc::make_mut(canvases).move_object(owner, &mut place);
        }
        if let Some(waters) = self.waters.as_deref_mut() {
            waters.move_object(owner, &mut place);
        }
        self.wind_zones.move_object(owner, &mut place);
        if let Some(preview) = self.flares.as_deref_mut() {
            for (slot, _) in
                (preview.owners.iter().enumerate()).filter(|(_, &index)| index == owner)
            {
                place(&mut preview.worlds[slot]);
                preview.flares[slot].move_to(preview.worlds[slot]);
            }
        }
        if let Some(preview) = self.lights_2d.as_deref_mut() {
            for (slot, _) in
                (preview.owners.iter().enumerate()).filter(|(_, &index)| index == owner)
            {
                place(&mut preview.worlds[slot]);
                preview.lights[slot].move_to(preview.worlds[slot]);
            }
        }
        let Some(volumes) = self.post_volumes.as_deref_mut() else {
            return;
        };
        let first = volumes.owners.partition_point(|&index| index < owner);
        for (slot, _) in volumes.owners[first..]
            .iter()
            .enumerate()
            .take_while(|(_, &index)| index == owner)
        {
            place(&mut volumes.frames[first + slot].world);
        }
    }

    /// Recompute GPU skin matrices from updated world transforms for all scene objects.
    pub fn set_skin_poses(&mut self, world: &[DMat4]) -> Result<(), SceneError> {
        let Some(skin) = self.skin.as_deref_mut() else {
            return Ok(());
        };
        skin.object_worlds.clear();
        skin.object_worlds.extend_from_slice(world);
        evaluate_preview_skins(
            &skin.draw_skins,
            &skin.skin_bindings,
            &skin.object_worlds,
            &mut skin.skin_matrices,
            &mut skin.skin_ranges,
        )
    }

    /// Refresh skin poses and local reflections affected by an edit or animation sample.
    pub fn update_object_worlds(
        &mut self,
        updates: impl Iterator<Item = (usize, DMat4)>,
    ) -> Result<(), SceneError> {
        let updates: Vec<_> = updates.collect();
        self.move_path_meshes(|worlds| {
            for &(object, world) in &updates {
                worlds[object] = world;
            }
            updates.iter().map(|&(object, _)| object).collect()
        });
        for (object_index, world) in updates {
            self.move_owner_probes(object_index, world.w_axis.truncate())?;
            self.move_owner_volumes(object_index, |placed| *placed = world);
            if let Some(skin) = self.skin.as_deref_mut() {
                if let Some(slot) = skin.object_worlds.get_mut(object_index) {
                    *slot = world;
                }
            }
        }
        let Some(skin) = self.skin.as_deref_mut() else {
            return Ok(());
        };
        evaluate_preview_skins(
            &skin.draw_skins,
            &skin.skin_bindings,
            &skin.object_worlds,
            &mut skin.skin_matrices,
            &mut skin.skin_ranges,
        )
    }

    /// Translate attached skins and probe centers using the drag's original positions.
    pub fn translate_object_worlds(
        &mut self,
        originals: &[(usize, DVec3)],
        displacement: DVec3,
    ) -> Result<(), SceneError> {
        self.move_path_meshes(|worlds| {
            for &(object, original) in originals {
                worlds[object].w_axis = (original + displacement).extend(1.0);
            }
            originals.iter().map(|&(object, _)| object).collect()
        });
        for &(object_index, original) in originals {
            let position = original + displacement;
            self.move_owner_probes(object_index, position)?;
            self.move_owner_volumes(object_index, |placed| placed.w_axis = position.extend(1.0));
            if let Some(skin) = self.skin.as_deref_mut() {
                if let Some(slot) = skin.object_worlds.get_mut(object_index) {
                    slot.w_axis = position.extend(1.0);
                }
            }
        }
        let Some(skin) = self.skin.as_deref_mut() else {
            return Ok(());
        };
        evaluate_preview_skins(
            &skin.draw_skins,
            &skin.skin_bindings,
            &skin.object_worlds,
            &mut skin.skin_matrices,
            &mut skin.skin_ranges,
        )
    }

    /// Resolve objects' layers with the project's settings so lights leave
    /// out the layers they do not affect, and the camera feeds this view
    /// shows leave out the layers their cameras hide. The Scene view's own
    /// camera draws every layer.
    pub fn with_object_layers(
        mut self,
        component_scene: &ComponentScene,
        settings: &rot_scene::physics_settings::PhysicsSettings,
    ) -> Self {
        self.object_layers =
            rot_scene::camera_culling::object_layers(component_scene, settings, None);
        self
    }

    /// The objects' layers this view draws with; none in a scene whose
    /// cameras and lights leave no layer out.
    pub fn object_layers(&self) -> Option<&rot_scene::camera_culling::ObjectLayers> {
        self.object_layers.as_deref()
    }

    pub(crate) fn draw_scene(&self) -> DrawScene<'_> {
        DrawScene {
            scene: &self.scene,
            reflection_probes: &self.scene.reflection_probes,
            light_probes: &self.scene.light_probes,
            light_probe_volumes: &self.light_probe_volumes,
            prepared: None,
            particles: None,
            sprites: self.sprites.as_deref(),
            matrices: Some(&self.matrices),
            lod_rows: (!self.lod_rows.is_empty()).then_some(&self.lod_rows),
            shadow_rows: (!self.shadow_rows.is_empty()).then_some(&self.shadow_rows),
            shape_rows: (!self.shape_rows.is_empty()).then_some(&self.shape_rows),
            static_rows: Some(&self.static_rows).filter(|rows| rows.has_baked()),
            foliage: self.foliage_rows.as_slice(),
            generated: &self.generated,
            skin_matrices: self.skin.as_deref().map_or(&[][..], |s| &s.skin_matrices),
            skin_ranges: self.skin.as_deref().map_or(&[][..], |s| &s.skin_ranges),
            unpickable: (!self.unpickable.is_empty()).then_some(&self.unpickable),
            transform_camera: self.transform_camera(),
            camera_outputs: self
                .cameras
                .as_deref()
                .and_then(|cameras| cameras.outputs.as_deref())
                .unwrap_or_default(),
            excluded_objects: &[],
            shader_time: 0.0,
            shader_values: None,
            lod_bias: 1.0,
            lod_place: Default::default(),
            lod_memory: None,
            wind: self.scene.wind.unwrap_or_default(),
            wind_zones: &self.wind_zones.placed,
            post_process: self.scene.post_process.as_ref(),
            post_volumes: self
                .post_volumes
                .as_deref()
                .map_or(&[], |volumes| volumes.frames.as_slice()),
            flares: (self.flares.as_deref()).map_or(&[], |preview| preview.flares.as_slice()),
            waters: (self.waters.as_deref()).map_or(&[], |preview| preview.drawn.as_slice()),
            lights_2d: match self.lights_2d.as_deref() {
                Some(preview) => Some(&preview.lights),
                None if self.own_sprite_colors => None,
                None => Some(&[]),
            },
            camera_looks: self.camera_looks.as_deref().unwrap_or_default(),
            camera_post: None,
            camera_key: 0,
            debug_shapes: None,
            motion_vectors: false,
            camera_culling: self.camera_culling.as_deref().unwrap_or_default(),
            object_layers: self.object_layers.as_deref(),
            hidden_layers: 0,
            snaps_to_pixels: false,
            ui_world: self.ui_world.as_ref(),
            world_ui: None,
            atlases: None,
        }
    }

    /// The Screen Color Shaders this preview's cameras and Post Process
    /// Volumes name, each once.
    pub fn screen_colors(&self) -> Vec<std::sync::Arc<str>> {
        crate::screen_color::named_screen_colors(
            self.camera_looks.as_deref().unwrap_or_default(),
            self.post_volumes
                .as_deref()
                .map_or(&[], |volumes| volumes.frames.as_slice()),
        )
    }

    /// Fit only the requested visible objects, including each mesh component's
    /// world matrix. The caller supplies the current viewport aspect and view.
    pub fn framed_camera(
        &self,
        ids: &std::collections::HashSet<&str>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        aspect: f32,
        current: Option<CameraState>,
        direction: Option<ViewPreset>,
    ) -> Option<CameraState> {
        self.framed_camera_with_lights(ids, std::iter::empty(), meshes, aspect, current, direction)
    }

    /// Fit visible mesh owners and projected Light component IDs in their separate
    /// namespaces. Lights contribute their current world pivots.
    pub fn framed_camera_with_lights<'a>(
        &self,
        mesh_owner_ids: &std::collections::HashSet<&str>,
        light_component_ids: impl Iterator<Item = &'a str>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        aspect: f32,
        current: Option<CameraState>,
        direction: Option<ViewPreset>,
    ) -> Option<CameraState> {
        framed_camera_in(
            self.draw_scene(),
            mesh_owner_ids,
            light_component_ids,
            meshes,
            aspect,
            current,
            direction,
        )
    }

    /// Query the same draw objects, world matrices and picking locks as the
    /// editor, using the projection from the captured viewport frame.
    pub fn pick_at(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rect: egui::Rect,
        position: egui::Pos2,
    ) -> Option<String> {
        let (view_projection, [x, y]) = sample(matrices, rect, position)?;
        super::pick(self.draw_scene(), meshes, view_projection, x, y)
    }
}

/// Fit the requested objects and lights as a running scene's draw frame
/// shows them this frame, as Frame Selected does while editing.
pub fn framed_camera_in_frame<'a>(
    frame: &rot_scene::SceneDrawFrame,
    mesh_owner_ids: &std::collections::HashSet<&str>,
    light_component_ids: impl Iterator<Item = &'a str>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    aspect: f32,
    current: Option<CameraState>,
) -> Option<CameraState> {
    framed_camera_in(
        DrawScene::from_frame(frame),
        mesh_owner_ids,
        light_component_ids,
        meshes,
        aspect,
        current,
        None,
    )
}

/// Fit `points` as Frame Selected fits objects, for what a frontend draws
/// over the view itself.
pub fn framed_camera_around(
    points: impl Iterator<Item = DVec3>,
    aspect: f32,
    current: Option<CameraState>,
    direction: Option<ViewPreset>,
) -> Option<CameraState> {
    let mut points = points.peekable();
    points.peek()?;
    let fit = Camera::fit_objects_with_points(
        std::iter::empty(),
        points,
        &BTreeMap::new(),
        &rot_scene::tilemap::GeneratedMeshes::NONE,
        aspect,
    )?;
    fitted(fit, aspect, current, direction)
}

/// Turn a camera that fits into the one to show next.
fn fitted(
    fit: Camera,
    aspect: f32,
    current: Option<CameraState>,
    direction: Option<ViewPreset>,
) -> Option<CameraState> {
    let mut camera = current.map_or(fit, Camera::from_state);
    camera.frame(fit);
    if let Some(direction) = direction {
        camera.set_preset(direction);
    }
    camera.checked_matrices(aspect).map(|_| camera.state())
}

/// The corners of the box around what a frame draws at rest.
pub(super) fn drawn_bounds(
    frame: &rot_scene::SceneDrawFrame,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
) -> Option<(Vec3, Vec3)> {
    let mut found: Option<(Vec3, Vec3)> = None;
    for (object, matrix) in DrawScene::from_frame(frame).ordinary_objects() {
        let mut add = |point: Vec3| {
            let point = matrix.transform_point3(point);
            let (low, high) = found.unwrap_or((point, point));
            found = Some((low.min(point), high.max(point)));
        };
        match super::object_mesh(object, meshes) {
            Some(mesh) => mesh.vertices.iter().for_each(|v| add(v.position.into())),
            None => [-0.5, 0.5]
                .into_iter()
                .for_each(|side| add(Vec3::splat(side))),
        }
    }
    found.filter(|(low, high)| low.is_finite() && high.is_finite())
}

/// The nearest visible surface under `position` in a running frame, as
/// the Scene view draws it in Play (the editor's Measure tool).
pub fn surface_at_in_frame(
    frame: &rot_scene::SceneDrawFrame,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    matrices: CameraMatrices,
    rect: egui::Rect,
    position: egui::Pos2,
) -> Option<super::SurfaceHit> {
    let (view_projection, coordinates) = sample(matrices, rect, position)?;
    super::surface_pick::surface_pick(
        DrawScene::from_frame(frame),
        meshes,
        view_projection,
        coordinates,
        |_| false,
    )
}

/// Like [`surface_at_in_frame`], but refuse coincident hits instead of
/// choosing whichever draw came first. For read-only Game inspection.
pub fn unique_surface_at_in_frame(
    frame: &rot_scene::SceneDrawFrame,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    matrices: CameraMatrices,
    rect: egui::Rect,
    position: egui::Pos2,
) -> Option<super::SurfaceHit> {
    let (projection, ndc) = sample(matrices, rect, position)?;
    super::surface_pick::unique_surface(DrawScene::from_frame(frame), meshes, projection, ndc)
}

fn framed_camera_in<'a>(
    draw: DrawScene<'_>,
    mesh_owner_ids: &std::collections::HashSet<&str>,
    light_component_ids: impl Iterator<Item = &'a str>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    aspect: f32,
    current: Option<CameraState>,
    direction: Option<ViewPreset>,
) -> Option<CameraState> {
    let included = |object: &Object| mesh_owner_ids.contains(object.id.as_str());
    let mut objects = draw
        .ordinary_objects()
        .filter(|(object, _)| included(object))
        .peekable();
    let lights = light_component_ids
        .filter_map(|id| draw.scene.lighting.light(id))
        .filter(|light| light.enabled)
        .map(|light| DVec3::from(light.transform.translation.map(f64::from)));
    let mut points = lights
        .chain(draw.lod_fit_points(meshes, included))
        .chain(draw.foliage_fit_points(meshes, included))
        .chain(super::world_ui::fit_points(
            draw.ui_world.map(|frame| &**frame),
            |object| mesh_owner_ids.contains(object),
        ))
        .peekable();
    if objects.peek().is_none() && points.peek().is_none() {
        return None;
    }
    let fit = Camera::fit_objects_with_points(objects, points, meshes, draw.generated, aspect)?;
    fitted(fit, aspect, current, direction)
}

impl ComponentPreview {
    /// Object pick with optional world-space surface detail on the winning row.
    pub fn capture_pick_at(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rect: egui::Rect,
        position: egui::Pos2,
    ) -> Option<(String, Option<super::SurfacePoint>)> {
        let (view_projection, coordinates) = sample(matrices, rect, position)?;
        super::surface_pick::capture_pick(self.draw_scene(), meshes, view_projection, coordinates)
    }

    /// Nearest visible geometric surface, ignoring disabled/hidden/locked
    /// draw rows and the caller's moved subtree.
    pub fn surface_at(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rect: egui::Rect,
        position: egui::Pos2,
        exclude: impl Fn(usize) -> bool,
    ) -> Option<super::SurfaceHit> {
        let (view_projection, coordinates) = sample(matrices, rect, position)?;
        super::surface_pick::surface_pick(
            self.draw_scene(),
            meshes,
            view_projection,
            coordinates,
            exclude,
        )
    }

    /// Moving these draw rows can change their displayed LOD or skin pose,
    /// so a placement needs to check the staged geometry at its destination.
    pub fn has_variable_surface_support(&self, rows: &[usize]) -> bool {
        rows.iter().any(|&row| {
            self.lod_rows.row(row).is_some()
                || self
                    .skin
                    .as_ref()
                    .is_some_and(|skin| skin.skin_ranges.get(row).is_some_and(|range| range.1 > 0))
        })
    }

    /// Exact geometric support of the supplied drawn rows in the camera's
    /// current LOD, expressed as a signed offset from the group pivot.
    pub fn surface_support(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rows: impl Iterator<Item = usize>,
        pivot: DVec3,
        normal: DVec3,
    ) -> f64 {
        super::surface_pick::support(
            self.draw_scene(),
            meshes,
            view_projection(matrices),
            rows,
            pivot,
            normal,
        )
    }

    /// World positions of the displayed vertices of the supplied draw rows
    /// that Vertex Snap offers, at the camera's current level of detail.
    pub fn snap_vertices(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rows: impl Iterator<Item = usize>,
        cache: &mut super::VertexCache,
    ) -> Vec<(usize, DVec3)> {
        super::vertex_pick::vertices(
            self.draw_scene(),
            meshes,
            view_projection(matrices),
            rows,
            |row| self.vertex_rows.get(row).copied().unwrap_or(false),
            cache,
        )
    }

    /// The index in `points` of the visible point nearest `position`, within
    /// `radius` points; at one spot the point nearer the camera wins.
    pub fn nearest_screen_point(
        points: &[(usize, DVec3)],
        matrices: CameraMatrices,
        rect: egui::Rect,
        position: egui::Pos2,
        radius: f32,
    ) -> Option<usize> {
        let screen = super::vertex_pick::Screen::new(rect, position, radius)?;
        super::vertex_pick::nearest_point(points, view_projection(matrices), screen)
    }

    /// The displayed vertex nearest `position` within `radius` points over
    /// visible, pickable Mesh Renderer and sprite rows that `include` accepts.
    #[allow(clippy::too_many_arguments)]
    pub fn vertex_at(
        &self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        matrices: CameraMatrices,
        rect: egui::Rect,
        position: egui::Pos2,
        radius: f32,
        include: impl Fn(usize) -> bool,
        cache: &mut super::VertexCache,
    ) -> Option<super::VertexHit> {
        let screen = super::vertex_pick::Screen::new(rect, position, radius)?;
        let draw = self.draw_scene();
        super::vertex_pick::nearest_vertex(
            draw,
            meshes,
            view_projection(matrices),
            screen,
            |row| {
                include(row)
                    && self.vertex_rows.get(row).copied().unwrap_or(false)
                    && draw
                        .unpickable
                        .is_none_or(|ids| !ids.contains(&self.scene.objects[row].id))
            },
            cache,
        )
    }

    /// The sprite table with one sprite drawn as `draw`, as the Scene
    /// view's preview shows it.
    pub fn sprites_with(
        &self,
        material: String,
        draw: rot_scene::sprite::SpriteDraw,
    ) -> rot_scene::sprite::SpriteFrame {
        let mut table = self.sprites.as_deref().cloned().unwrap_or_default();
        table.0.insert(material, draw);
        table
    }

    pub fn render(
        &self,
        ui: &mut egui::Ui,
        selected: &[&str],
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        navigation: &mut NavigationOptions,
        mut surface: ViewportSurface,
    ) -> ViewportInteraction {
        let particles = surface.preview_particles.take();
        let shader_values = surface.preview_shader_values.take();
        let sprites = surface
            .preview_sprite
            .take()
            .map(|(material, draw)| self.sprites_with(material, draw));
        let shapes = surface
            .preview_shape
            .take()
            .and_then(|(component, name, weight)| {
                let row = *self.mesh_rows.get(&component)?;
                Some(self.shape_rows.with_weight(row, &name, weight))
            });
        let draw = self.draw_scene();
        super::render_draw_scene(
            ui,
            DrawScene {
                particles: particles.as_ref(),
                shader_values: shader_values.as_deref(),
                sprites: sprites.as_ref().or(draw.sprites),
                shape_rows: shapes.as_ref().or(draw.shape_rows),
                ..draw
            },
            selected,
            meshes,
            textures,
            navigation,
            surface,
        )
    }
}

/// Check the same matrix precision required by the editor draw packet.
pub fn validate_draw_world(world: DMat4, id: &str) -> Result<(), SceneError> {
    draw_matrix(world, id).map(drop)
}

/// A draw's world matrix: its object's, times its own when it has one.
fn local_world(locals: &[Option<DMat4>], row: usize, world: DMat4) -> DMat4 {
    locals[row].map_or(world, |local| world * local)
}

fn draw_matrix(world: DMat4, id: &str) -> Result<Mat4, SceneError> {
    let matrix = world.as_mat4();
    let linear = Mat3::from_mat4(matrix);
    let determinant = linear.determinant();
    if !matrix.is_finite()
        || !determinant.is_finite()
        || determinant <= 0.0
        || !linear.inverse().is_finite()
    {
        return Err(SceneError::Invalid(format!(
            "world transform on {id} exceeds renderer precision"
        )));
    }
    Ok(matrix)
}

fn light_transform(
    world: DMat4,
    (kind, has_cookie): (&LightKind, bool),
    id: &str,
    rotation: Option<glam::DQuat>,
) -> Result<Transform, SceneError> {
    let mut transform = Transform {
        translation: world.w_axis.truncate().as_vec3().to_array(),
        ..Transform::default()
    };
    if let Some(rotation) = rotation {
        let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
        transform.rotation = [x as f32, y as f32, z as f32];
    } else if matches!(kind, LightKind::Directional { .. }) {
        // The Sun's own turn shows only in the picture it shines through.
        let rotation = if has_cookie {
            rot_scene::turned_sun_rotation(world)
        } else {
            directional_light_rotation(world)
        };
        transform.rotation = rotation.ok_or_else(|| {
            SceneError::Invalid(format!(
                "world direction on {id} exceeds renderer precision"
            ))
        })?;
    }
    transform.validate()?;
    Ok(transform)
}

fn directional_light_rotation(world: DMat4) -> Option<[f32; 3]> {
    let direction = world.z_axis.truncate();
    let magnitude = direction.abs().max_element();
    if !magnitude.is_finite() || magnitude == 0.0 {
        return None;
    }
    let axis = (direction / magnitude).normalize().as_vec3();
    let (z, y, x) = Quat::from_rotation_arc(Vec3::Z, axis).to_euler(EulerRot::ZYX);
    Some([x, y, z])
}

/// The emitted ray, after the same conversion used for Directional rendering.
pub fn directional_light_forward(world: DMat4) -> Option<Vec3> {
    directional_light_rotation(world)
        .map(|rotation| -crate::lighting_gpu::incoming_direction(rotation))
}

pub enum LoadedPreview {
    Legacy(Box<Scene>),
    Components(Box<ComponentPreview>),
}

impl LoadedPreview {
    pub fn scene(&self) -> &Scene {
        match self {
            Self::Legacy(scene) => scene,
            Self::Components(preview) => preview.scene(),
        }
    }
}

pub fn open(path: &Path) -> Result<LoadedPreview, SceneError> {
    match ComponentScene::open(path) {
        Ok(scene) => project(&scene).map(|preview| LoadedPreview::Components(Box::new(preview))),
        Err(SceneError::UnsupportedVersion(version))
            if version < u64::from(component_scene::FORMAT_VERSION) =>
        {
            Scene::load(path).map(Box::new).map(LoadedPreview::Legacy)
        }
        Err(error) => Err(error),
    }
}

pub fn project(component_scene: &ComponentScene) -> Result<ComponentPreview, SceneError> {
    project_editor(
        component_scene,
        &BTreeSet::new(),
        BTreeSet::new(),
        &Default::default(),
    )
}

/// Build an editor-only preview from effective visibility and picking state.
pub fn project_editor(
    component_scene: &ComponentScene,
    hidden: &BTreeSet<String>,
    unpickable: BTreeSet<String>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) -> Result<ComponentPreview, SceneError> {
    project_editor_with_world(component_scene, hidden, unpickable, layers)
        .map(|(preview, _)| preview)
}

/// Return the world poses already evaluated for this projection.
pub fn project_editor_with_world(
    component_scene: &ComponentScene,
    hidden: &BTreeSet<String>,
    unpickable: BTreeSet<String>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) -> Result<(ComponentPreview, Vec<DMat4>), SceneError> {
    project_editor_keeping_lights(
        component_scene,
        hidden,
        &BTreeSet::new(),
        unpickable,
        layers,
    )
}

/// As [`project_editor_with_world`], with objects in `lights_only` drawing
/// nothing while their Light, Reflection Probe and Light Probe components
/// still light the scene (the editor's isolation view).
pub fn project_editor_keeping_lights(
    component_scene: &ComponentScene,
    hidden: &BTreeSet<String>,
    lights_only: &BTreeSet<String>,
    unpickable: BTreeSet<String>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) -> Result<(ComponentPreview, Vec<DMat4>), SceneError> {
    let hierarchy = component_scene.validate()?;
    use rot_scene::component_scene::CameraView;
    let world = component_scene.world_matrices_in(&hierarchy)?;
    let mut scene = Scene::empty(component_scene.id.clone());
    scene.materials.clone_from(&component_scene.materials);
    scene.display = component_scene.display;
    scene.background = component_scene.background;
    scene.sky = component_scene.sky;
    scene.fog = component_scene.fog;
    scene.shadow_distance = component_scene.shadow_distance;
    scene.post_process.clone_from(&component_scene.post_process);
    scene.screen_color = component_scene.screen_color.clone();
    let selection = component_scene.camera_selection(&hierarchy);
    let transform_camera = match selection.map(|camera| (camera.owner, camera.view)) {
        Some((index, view @ (CameraView::Transform(_) | CameraView::ThirdPersonFollow(_)))) => {
            Some(component_scene.camera_view_pose(index, &hierarchy, &world, view)?)
        }
        Some((_, CameraView::Orbit(view))) if view.followed_target().is_none() => {
            scene.player_view = Some(view.clone());
            None
        }
        _ => None,
    };
    let mut lights = BTreeMap::new();
    let mut matrices = Vec::new();
    let mut locals = Vec::new();
    let mut vertex_rows = Vec::new();
    let mut lod_rows = Vec::new();
    let mut shadow_rows = Vec::new();
    let mut shape_rows = Vec::new();
    let mut mesh_rows = BTreeMap::new();
    let mut static_rows =
        rot_scene::StaticRowsBuilder::new(component_scene.baked_lighting.as_ref());
    let mut draw_skins = Vec::new();
    let mut skin_bindings = Vec::new();
    let mut probe_owners = Vec::new();
    let mut light_probe_owners = Vec::new();
    let mut light_probe_volumes = Vec::new();
    let mut light_probe_volume_owners = Vec::new();
    let mut post_volumes = Vec::new();
    let mut post_volume_owners = Vec::new();
    let object_indices: BTreeMap<&str, usize> = component_scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.as_str(), index))
        .collect();
    let mut point_lights = 0;
    let mut directional_lights = 0;
    let mut light_budget_exceeded = false;
    let mut authored_lighting = component_scene.ambient.is_some();
    let mut ordered_sprites = Vec::new();
    let mut tilemaps = Vec::new();
    let mut decal_orders = Vec::new();
    let mut generated = BTreeMap::new();
    let mut foliage_groups = Vec::new();
    for (index, object) in component_scene.objects.iter().enumerate() {
        authored_lighting |= object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::Light { .. }));
        if !hierarchy.effectively_enabled[index]
            || !hidden.is_empty() && hidden.contains(&object.id)
        {
            continue;
        }
        let object_skin = object
            .components
            .iter()
            .filter(|item| item.enabled)
            .find_map(|item| match &item.kind {
                Component::Skin {
                    joints,
                    inverse_bind_matrices,
                } => Some((joints, inverse_bind_matrices)),
                _ => None,
            })
            .and_then(|(joints, inverse_bind_matrices)| {
                let joint_indices = joints
                    .iter()
                    .map(|id| object_indices.get(id.as_str()).copied())
                    .collect::<Option<Vec<_>>>()?;
                let binding_index = skin_bindings.len();
                skin_bindings.push(PreviewSkinBinding {
                    joint_indices,
                    inverse_bind_matrices: inverse_bind_matrices
                        .iter()
                        .map(|m| DMat4::from_cols_array(&m.map(f64::from)))
                        .collect(),
                    mirror: None,
                });
                Some(binding_index)
            });
        let lights_only = !lights_only.is_empty() && lights_only.contains(&object.id);
        let path_mesh = rot_scene::path_mesh::drawn_by(&object.components);
        for component in object.components.iter().filter(|item| {
            item.enabled
                && (!lights_only
                    || matches!(
                        item.kind,
                        Component::Light { .. }
                            | Component::ReflectionProbe(_)
                            | Component::LightProbe(_)
                            | Component::LightProbeVolume(_)
                    ))
        }) {
            match &component.kind {
                Component::Foliage(foliage) => {
                    if !foliage.placements.is_empty() {
                        foliage_groups.push((index, object, foliage));
                    }
                }
                Component::MeshRenderer {
                    geometry,
                    tint,
                    material,
                    lod_levels,
                    cross_fade,
                    cast_shadows,
                    is_static,
                    shapes,
                } => {
                    let mut draw = Object::cube(object.id.clone(), Some(object.name.clone()));
                    draw.transform = object.transform.clone();
                    rot_scene::ShadowCastRows::set_row(
                        &mut shadow_rows,
                        scene.objects.len(),
                        *cast_shadows,
                    );
                    let made = path_mesh
                        .as_ref()
                        .filter(|(renderer, _)| *renderer == component.id)
                        .map(|(_, mesh)| mesh);
                    // Static scenery draws with the scene's baked lighting.
                    if *is_static && made.is_none() {
                        static_rows.set(scene.objects.len(), &component.id);
                    }
                    matrices.push(draw_matrix(world[index], &object.id)?);
                    locals.push(None);
                    vertex_rows.push(true);
                    draw_skins.push(object_skin);
                    draw.color = *tint;
                    draw.material.clone_from(material);
                    match geometry {
                        Geometry::Cube => {}
                        Geometry::Primitive { shape } => draw.primitive = Some(*shape),
                        Geometry::Imported { asset } => {
                            draw.mesh = Some(asset.clone());
                            mesh_rows.insert(component.id.clone(), scene.objects.len());
                        }
                    }
                    rot_scene::ShapeRows::set_row(&mut shape_rows, scene.objects.len(), shapes);
                    // A Path Mesh is drawn in place of the Geometry.
                    if let Some(made) = made {
                        draw.primitive = None;
                        draw.mesh = Some(made.clone());
                    }
                    if !lod_levels.is_empty() && made.is_none() {
                        rot_scene::MeshLodRows::set_row(
                            &mut lod_rows,
                            scene.objects.len(),
                            rot_scene::MeshLods {
                                cross_fade: *cross_fade,
                                ..rot_scene::MeshLods::new(lod_levels)
                            },
                        );
                    }
                    scene.objects.push(draw);
                }
                // A sprite is the built-in Plane stood up in XY with its own
                // unlit, blended material, as in the Play draw plan.
                Component::SpriteRenderer(sprite) => {
                    let mut draw = Object::procedural(
                        object.id.clone(),
                        Some(object.name.clone()),
                        Some(rot_scene::Primitive::Plane),
                    );
                    draw.transform = object.transform.clone();
                    let local = sprite.plane_matrix();
                    matrices.push(draw_matrix(world[index] * local, &object.id)?);
                    locals.push(Some(local));
                    vertex_rows.push(true);
                    draw_skins.push(sprite_skin(sprite, index, object_skin, &mut skin_bindings));
                    draw.mesh.clone_from(&sprite.rig);
                    draw.color = [1.0; 4];
                    let material = rot_scene::sprite::SpriteRenderer::material_id(&component.id);
                    scene.materials.insert(material.clone(), sprite.material());
                    draw.material = Some(material);
                    scene.objects.push(draw);
                    ordered_sprites.push((component.id.as_str(), sprite));
                }
                Component::ReflectionProbe(probe) => {
                    if let Some(descriptor) = probe.resolve(&component.id, world[index]) {
                        probe_owners.push(index);
                        scene.reflection_probes.push(descriptor);
                    }
                }
                Component::PostProcessVolume(volume) => {
                    post_volume_owners.push(index);
                    post_volumes.push(rot_scene::post_volume::VolumeFrame {
                        volume: volume.clone(),
                        world: world[index],
                    });
                }
                Component::LightProbe(probe) => {
                    if let Some(descriptor) = probe.resolve(&component.id, world[index]) {
                        light_probe_owners.push(index);
                        scene.light_probes.push(descriptor);
                    }
                }
                Component::LightProbeVolume(volume) => {
                    if let Some(descriptor) = volume.resolve(&component.id, world[index]) {
                        light_probe_volume_owners.push(index);
                        light_probe_volumes.push(descriptor);
                    }
                }
                Component::Tilemap(tilemap) => {
                    for tile in tilemap.draws(object, &component.id, layers) {
                        let id = tile
                            .object
                            .mesh
                            .clone()
                            .expect("a tilemap draw names its mesh");
                        matrices.push(draw_matrix(world[index], &object.id)?);
                        locals.push(None);
                        vertex_rows.push(false);
                        draw_skins.push(None);
                        scene.materials.insert(id.clone(), tilemap.material());
                        scene.objects.push(tile.object);
                        generated.insert(id.clone(), tile.mesh);
                        tilemaps.push((id, tile.sort_key));
                    }
                }
                // Water is a grid at its size, or the built-in Plane at Wave
                // Height 0, with its own lit, blended material, as in the
                // Play draw plan.
                Component::Water(water) => {
                    let mesh = water.surface_mesh();
                    let mut draw = Object::procedural(
                        object.id.clone(),
                        Some(object.name.clone()),
                        mesh.is_none().then_some(rot_scene::Primitive::Plane),
                    );
                    if let Some(mesh) = mesh {
                        let id = rot_scene::water::Water::material_id(&component.id);
                        draw.mesh = Some(id.clone());
                        generated.insert(id, mesh);
                    }
                    draw.transform = object.transform.clone();
                    let local = water.plane_matrix();
                    matrices.push(draw_matrix(world[index] * local, &object.id)?);
                    locals.push(Some(local));
                    vertex_rows.push(false);
                    draw_skins.push(None);
                    draw.color = [1.0; 4];
                    let material = rot_scene::water::Water::material_id(&component.id);
                    scene.materials.insert(material.clone(), water.material());
                    draw.material = Some(material);
                    scene.objects.push(draw);
                }
                // A decal is the built-in Cube at its box with its own
                // blended material, as in the Play draw plan.
                Component::Decal(decal) => {
                    let mut draw =
                        Object::procedural(object.id.clone(), Some(object.name.clone()), None);
                    draw.transform = object.transform.clone();
                    let local = decal.box_matrix();
                    matrices.push(draw_matrix(world[index] * local, &object.id)?);
                    locals.push(Some(local));
                    vertex_rows.push(false);
                    draw_skins.push(None);
                    draw.color = [1.0; 4];
                    let material = rot_scene::decal::Decal::material_id(&component.id);
                    scene.materials.insert(material.clone(), decal.material());
                    draw.material = Some(material.clone());
                    scene.objects.push(draw);
                    let key = decal.sort_key(layers);
                    if key != 0 {
                        decal_orders.push((material, key));
                    }
                }
                Component::Light {
                    color,
                    intensity,
                    kind,
                    affects_layers,
                    cookie,
                    light_shafts,
                } => {
                    let (count, limit) = match kind {
                        LightKind::Point { .. }
                        | LightKind::Spot { .. }
                        | LightKind::Area { .. } => (&mut point_lights, MAX_CLUSTERED_LOCAL_LIGHTS),
                        LightKind::Directional { .. } => {
                            (&mut directional_lights, MAX_DIRECTIONAL_LIGHTS)
                        }
                    };
                    if *count == limit {
                        light_budget_exceeded = true;
                        continue;
                    }
                    *count += 1;
                    let rotation = kind
                        .is_turned()
                        .then(|| component_scene.world_rotation(index, &hierarchy.parents));
                    let transform = light_transform(
                        world[index],
                        (kind, cookie.is_some()),
                        &object.id,
                        rotation,
                    )?;
                    lights.insert(
                        component.id.clone(),
                        Light {
                            name: Some(object.name.clone()),
                            transform,
                            enabled: true,
                            color: *color,
                            intensity: *intensity,
                            kind: kind.clone(),
                            affects_layers: *affects_layers,
                            cookie: cookie.clone(),
                            light_shafts: *light_shafts,
                        },
                    );
                }
                Component::Camera { .. }
                | Component::LensFlare(_)
                | Component::Light2d(_)
                | Component::Collider { .. }
                | Component::RigidBody { .. }
                | Component::Joint { .. }
                | Component::CharacterController { .. }
                | Component::Animator { .. }
                | Component::TwoBoneIk(_)
                | Component::LookAt(_)
                | Component::Vehicle(_)
                | Component::Skin { .. }
                | Component::AudioSource(_)
                | Component::AudioListener
                | Component::KeepAcrossScenes
                | Component::AudioReverbZone(_)
                | Component::CameraArea(_)
                | Component::ForceVolume(_)
                | Component::WindZone(_)
                | Component::Breakable(_)
                | Component::Path(_)
                | Component::PathMesh(_)
                | Component::TargetGroup(_)
                | Component::WorldPart(_)
                | Component::ParticleSystem(_)
                | Component::LineRenderer(_)
                | Component::TrailRenderer(_)
                | Component::UiCanvas(_)
                | Component::UiRect(_)
                | Component::UiText(_)
                | Component::UiButton(_)
                | Component::UiSlider(_)
                | Component::UiToggle(_)
                | Component::UiDropdown(_)
                | Component::UiOnScreenControl(_)
                | Component::UiInputField(_)
                | Component::NavLink(_)
                | Component::NavArea(_)
                | Component::NavObstacle(_)
                | Component::NavAgent(_)
                | Component::AiController(_)
                | Component::BehaviorTree(_)
                | Component::NetSync(_)
                | Component::Timeline(_)
                | Component::AnimationPlayer(_)
                | Component::UiLayout(_)
                | Component::UiImage(_)
                | Component::Script { .. } => {}
            }
        }
    }
    let mut foliage_rows = Vec::with_capacity(foliage_groups.len());
    for (index, object, foliage) in foliage_groups {
        scene.objects.push(foliage.draw_object(object));
        matrices.push(draw_matrix(world[index], &object.id)?);
        locals.push(None);
        vertex_rows.push(false);
        draw_skins.push(None);
        foliage_rows.push(foliage.draw_row());
    }
    if authored_lighting {
        scene.lighting = Lighting::Authored {
            ambient: component_scene.ambient.clone().unwrap_or_default(),
            lights,
        };
    }
    scene.lighting.validate_clustered()?;
    let flares = PreviewFlares::of(component_scene, &hierarchy, hidden, &world, &scene.lighting);
    let waters = PreviewWaters::of(component_scene, &hierarchy, hidden, &world);
    let wind_zones = PreviewWindZones::of(component_scene, &hierarchy, hidden, &world);
    let lights_2d = PreviewLights2d::of(component_scene, &hierarchy, hidden, &world, layers);
    let skin = if skin_bindings.is_empty() {
        None
    } else {
        let mut skin_matrices = Vec::new();
        let mut skin_ranges = Vec::new();
        evaluate_preview_skins(
            &draw_skins,
            &skin_bindings,
            &world,
            &mut skin_matrices,
            &mut skin_ranges,
        )?;
        Some(Box::new(PreviewSkin {
            object_worlds: world.clone(),
            draw_skins,
            skin_bindings,
            skin_matrices,
            skin_ranges,
        }))
    };
    let camera_outputs = component_scene.camera_texture_outputs(&hierarchy, &world)?;
    let mut generated = rot_scene::tilemap::GeneratedMeshes::new(generated);
    let path_meshes = rot_scene::path_mesh::PathMeshRows::plan(
        component_scene,
        &hierarchy.parents,
        &hierarchy.effectively_enabled,
        &BTreeMap::new(),
    )
    .map(|rows| {
        let others = generated.clone();
        generated = rows.with(&others, &world);
        Box::new(PreviewPathMeshes {
            rows,
            others,
            worlds: world.clone(),
        })
    });
    Ok((
        ComponentPreview {
            static_hud: (component_scene.hud.enabled
                && component_scene.hud.is_static()
                && component_scene.hud.elements().next().is_some())
            .then(|| {
                let hud = component_scene.hud.clone();
                let resolved =
                    rot_scene::hud::resolve_hud(&hud, &rot_scene::Authoring::default(), |_, _| {
                        None
                    });
                Arc::new((hud, resolved))
            }),
            scene: Arc::new(scene),
            matrices,
            locals,
            vertex_rows,
            lod_rows: rot_scene::MeshLodRows::new(lod_rows),
            foliage_rows: rot_scene::foliage::FoliageRows::new(foliage_rows),
            shadow_rows: rot_scene::ShadowCastRows::new(shadow_rows),
            shape_rows: rot_scene::ShapeRows::new(shape_rows),
            mesh_rows: Arc::new(mesh_rows),
            static_rows: static_rows.finish(),
            skin,
            probe_owners,
            light_probe_owners,
            light_probe_volumes,
            light_probe_volume_owners,
            post_volumes: (!post_volume_owners.is_empty()).then(|| {
                Box::new(PreviewVolumes {
                    frames: post_volumes,
                    owners: post_volume_owners,
                })
            }),
            flares,
            waters,
            wind_zones,
            lights_2d,
            own_sprite_colors: false,
            camera_looks: rot_scene::camera_post::camera_looks(component_scene),
            camera_culling: rot_scene::camera_culling::camera_culling(component_scene),
            object_layers: None,
            unpickable,
            light_budget_exceeded,
            sprites: rot_scene::sprite::SpriteFrame::with_material_orders(
                rot_scene::sprite::SpriteFrame::with_tilemap_orders(
                    rot_scene::sprite::SpriteFrame::sorting_orders(ordered_sprites, layers),
                    &tilemaps,
                ),
                decal_orders,
            ),
            generated,
            path_meshes,
            ui_world: rot_scene::game_ui::world::UiWorldFrame::authored(
                component_scene,
                &hierarchy,
                &world,
            ),
            cameras: (selection.is_some() || camera_outputs.is_some()).then(|| {
                Arc::new(PreviewCameras {
                    transform: transform_camera,
                    outputs: camera_outputs,
                    active: selection.map(|camera| {
                        rot_scene::ActiveCamera::from_selection(component_scene, camera)
                    }),
                })
            }),
        },
        world,
    ))
}

/// The skin a sprite with a 2D rig draws with, as in the Play draw plan.
fn sprite_skin(
    sprite: &rot_scene::sprite::SpriteRenderer,
    owner: usize,
    object_skin: Option<usize>,
    bindings: &mut Vec<PreviewSkinBinding>,
) -> Option<usize> {
    let skin = object_skin.map(|index| {
        let held = &bindings[index];
        (&held.joint_indices[..], &held.inverse_bind_matrices[..])
    });
    let rigged = rot_scene::sprite_rig::binding(sprite, owner, skin)?;
    bindings.push(PreviewSkinBinding {
        joint_indices: rigged.joints,
        inverse_bind_matrices: rigged.inverse_binds,
        mirror: Some(rigged.mirror),
    });
    Some(bindings.len() - 1)
}

fn evaluate_preview_skins(
    draw_skins: &[Option<usize>],
    skin_bindings: &[PreviewSkinBinding],
    world: &[DMat4],
    skin_matrices: &mut Vec<Mat4>,
    skin_ranges: &mut Vec<(u32, u32)>,
) -> Result<(), SceneError> {
    skin_matrices.clear();
    skin_ranges.clear();
    skin_ranges.reserve(draw_skins.len());
    for skin_idx in draw_skins {
        let Some(skin_idx) = *skin_idx else {
            skin_ranges.push((0, 0));
            continue;
        };
        let binding = &skin_bindings[skin_idx];
        let mirror = binding.mirror.and_then(|m| m.matrix(world));
        let base = skin_matrices.len() as u32;
        let count = binding.joint_indices.len() as u32;
        for (&joint_index, &ibm) in binding
            .joint_indices
            .iter()
            .zip(&binding.inverse_bind_matrices)
        {
            let world_matrix = world
                .get(joint_index)
                .ok_or_else(|| SceneError::Invalid("skin joint index out of bounds".into()))?;
            let bent = *world_matrix * ibm;
            let mat = mirror.map_or(bent, |mirror| mirror * bent).as_mat4();
            if !mat.is_finite() {
                return Err(SceneError::Invalid(
                    "skin matrix exceeds renderer precision".into(),
                ));
            }
            skin_matrices.push(mat);
        }
        skin_ranges.push((base, count));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{Group, Session};
    use std::fs;

    #[test]
    fn moving_probe_owner_updates_preview_without_reprojecting_scene() {
        let scene = ComponentScene::read_json(
            include_bytes!("../../../examples/content/beacon-workshop/workshop.scene.json")
                .as_slice(),
        )
        .unwrap();
        let owner = scene
            .objects
            .iter()
            .position(|o| o.id == "workshop")
            .unwrap();
        let mut preview = project(&scene).unwrap();
        assert!(preview.tracks_world_transforms());
        assert_eq!(preview.scene().reflection_probes[0].center, [2.8, 1.4, 0.0]);
        preview
            .translate_object_worlds(&[(owner, DVec3::new(2.8, 1.4, 0.))], DVec3::X)
            .unwrap();
        assert_eq!(preview.scene().reflection_probes[0].center, [3.8, 1.4, 0.0]);
        preview
            .update_object_worlds(std::iter::once((owner, DMat4::from_translation(DVec3::Y))))
            .unwrap();
        assert_eq!(preview.scene().reflection_probes[0].center, [0., 1., 0.]);
    }

    #[test]
    fn dragging_a_road_s_point_remakes_the_road_and_nothing_else_does() {
        let part = |text: &str| serde_json::from_str(text).unwrap();
        let node = |id: &str, parent: Option<&str>, at: [f32; 3], components| {
            rot_scene::component_scene::ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.into(),
                enabled: true,
                parent: parent.map(str::to_owned),
                transform: Transform {
                    translation: at,
                    ..Transform::default()
                },
                components,
            }
        };
        let cube = r#""enabled":true,"type":"mesh_renderer","geometry":{"type":"cube"},"tint":[1.0,1.0,1.0,1.0]"#;
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("road")).unwrap()).unwrap();
        scene.objects = vec![
            node(
                "road",
                None,
                [0.0; 3],
                vec![
                    part(r#"{"id":"p","enabled":true,"type":"path","smooth":false}"#),
                    part(r#"{"id":"m","enabled":true,"type":"path_mesh"}"#),
                    part(&format!(r#"{{"id":"r",{cube}}}"#)),
                ],
            ),
            node("a", Some("road"), [0.0; 3], Vec::new()),
            node("b", Some("road"), [0.0, 0.0, 20.0], Vec::new()),
            node(
                "crate",
                None,
                [9.0; 3],
                vec![part(&format!(r#"{{"id":"c",{cube}}}"#))],
            ),
        ];
        let mut preview = project(&scene).unwrap();
        assert!(preview.tracks_world_transforms());
        let first = preview.path_mesh(0).unwrap();
        assert!((first.length - 20.0).abs() < 1e-9);
        let drawn = |preview: &ComponentPreview| {
            let id = preview.scene().objects[0].mesh.clone().unwrap();
            Arc::clone(preview.generated.get(&id).unwrap())
        };
        assert!(Arc::ptr_eq(&drawn(&preview), &first.mesh));

        // Something else moves: the same mesh, not one like it.
        preview
            .translate_object_worlds(&[(3, DVec3::splat(9.0))], DVec3::X)
            .unwrap();
        assert!(Arc::ptr_eq(&drawn(&preview), &first.mesh));

        preview
            .translate_object_worlds(&[(2, DVec3::Z * 20.0)], DVec3::Z * 10.0)
            .unwrap();
        let longer = preview.path_mesh(0).unwrap();
        assert!((longer.length - 30.0).abs() < 1e-9);
        assert!(Arc::ptr_eq(&drawn(&preview), &longer.mesh));
        preview
            .update_object_worlds(std::iter::once((
                2,
                DMat4::from_translation(DVec3::Z * 20.0),
            )))
            .unwrap();
        assert!(Arc::ptr_eq(&drawn(&preview), &first.mesh), "as it was");
    }

    #[test]
    fn transform_camera_keeps_authored_up_and_exact_affine_eye() {
        use rot_scene::component_scene::{CameraView, ComponentInstance, ObjectNode};
        use std::f32::consts::FRAC_PI_2;
        let mut authored = ComponentScene::from_legacy(
            &rot_scene::Session::new(Scene::empty("overhead")).unwrap(),
        )
        .unwrap();
        authored.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            enabled: true,
            parent: None,
            components: Vec::new(),
            transform: Transform {
                translation: [3., 4., 5.],
                rotation: [0., FRAC_PI_2, 0.],
                scale: [2., 3., 4.],
            },
        });
        authored.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "camera".into(),
            name: "Camera".into(),
            enabled: true,
            parent: Some("rig".into()),
            transform: Transform {
                translation: [1., 2., 3.],
                rotation: [-FRAC_PI_2, 0., 0.],
                ..Default::default()
            },
            components: vec![ComponentInstance {
                id: "lens".into(),
                enabled: true,
                kind: Component::Camera {
                    priority: 0,
                    output: None,
                    view: CameraView::transform_perspective(45.),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        });
        let observed = project(&authored).unwrap().transform_camera().unwrap();
        assert!(Vec3::from(observed.eye).abs_diff_eq(Vec3::new(15., 10., 3.), 1e-5));
        assert!(Vec3::from(observed.forward).abs_diff_eq(-Vec3::Y, 1e-6));
        assert!(Vec3::from(observed.up).abs_diff_eq(-Vec3::X, 1e-6));
        let w = |aspect| super::super::transform_camera_projection(observed, aspect).unwrap();
        let narrow = w(4. / 3.);
        let wide = w(16. / 9.);
        assert_eq!(narrow.view, wide.view);
        assert_eq!(narrow.projection[1][1], wide.projection[1][1]);
        assert!(wide.projection[0][0] < narrow.projection[0][0]);
        // Tilt and roll under the nonuniform parent. Orientation uses the
        // rotation chain even though the world matrix contains shear.
        authored.objects[1].transform.rotation = [0.2, 0.4, 0.6];
        let observed = project(&authored).unwrap().transform_camera().unwrap();
        let reference = glam::DMat3::from_rotation_y(f64::from(FRAC_PI_2))
            * glam::DMat3::from_rotation_z(f64::from(0.6_f32))
            * glam::DMat3::from_rotation_y(f64::from(0.4_f32))
            * glam::DMat3::from_rotation_x(f64::from(0.2_f32));
        assert!(Vec3::from(observed.forward).abs_diff_eq((-reference.z_axis).as_vec3(), 1e-6));
        assert!(Vec3::from(observed.up).abs_diff_eq(reference.y_axis.as_vec3(), 1e-6));
        authored.gameplay_camera = Some("lens".into());
        authored.objects[0].enabled = false;
        assert!(!project(&authored).unwrap().has_player_camera());
        assert_eq!(authored.gameplay_camera.as_deref(), Some("lens"));
    }

    #[test]
    fn parented_directional_light_uses_rotated_local_axis_in_gpu_packet() {
        use crate::lighting_gpu::LightingPacket;
        use rot_scene::component_scene::{ComponentInstance, ObjectNode};
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_6};

        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("sun")).unwrap()).unwrap();
        scene.objects = vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "parent".into(),
                name: "Parent".into(),
                enabled: true,
                parent: None,
                transform: Transform {
                    rotation: [0.0, FRAC_PI_2, 0.0],
                    scale: [2.0, 1.0, 3.0],
                    ..Transform::default()
                },
                components: Vec::new(),
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "lamp".into(),
                name: "Directional Light".into(),
                enabled: true,
                parent: Some("parent".into()),
                transform: Transform {
                    rotation: [-FRAC_PI_6, 0.0, 0.0],
                    ..Transform::default()
                },
                components: vec![ComponentInstance {
                    id: "directional".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.0; 3],
                        intensity: 0.72,
                        kind: Light::directional(None).kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                }],
            },
        ];
        // +Z is the shader's direction to the light; the emitted ray is -Z.
        let expected = Vec3::new(3.0 * FRAC_PI_6.cos(), FRAC_PI_6.sin(), 0.0).normalize();
        let packet = |scene: &ComponentScene| {
            LightingPacket::try_pack(&project(scene).unwrap().scene().lighting).unwrap()
        };
        let incoming = packet(&scene).direction_to_light;
        assert!(Vec3::from_slice(&incoming[..3]).abs_diff_eq(expected, 1e-5));
        scene.objects[0].transform.translation = [20.0, 8.0, -10.0];
        scene.objects[1].transform.translation = [-2.0, 3.0, 4.0];
        assert_eq!(packet(&scene).direction_to_light, incoming);
    }

    #[test]
    fn parented_spot_ignores_scale_and_shares_point_budget_in_scene_order() {
        use crate::lighting_gpu::PackedLighting;
        use rot_scene::component_scene::{ComponentInstance, ObjectNode};
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_6};
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("spots")).unwrap()).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            parent: None,
            enabled: true,
            transform: Transform {
                scale: [2., 1., 3.],
                rotation: [0., FRAC_PI_2, 0.],
                ..Default::default()
            },
            components: vec![],
        });
        // Reverse ID order to ensure admission is based on the scene order.
        for (index, id) in ["z", "y", "x", "w", "a"].into_iter().enumerate() {
            let light = if index == 1 || index == 4 {
                Light::spot(None)
            } else {
                Light::point(None)
            };
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: format!("owner-{id}"),
                name: "Lamp".into(),
                parent: Some("rig".into()),
                enabled: true,
                transform: Transform {
                    rotation: [-FRAC_PI_6, 0., 0.],
                    ..Default::default()
                },
                components: vec![ComponentInstance {
                    id: id.into(),
                    enabled: true,
                    kind: Component::Light {
                        color: light.color,
                        intensity: light.intensity,
                        kind: light.kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                }],
            });
        }
        let preview = project(&scene).unwrap();
        assert!(!preview.light_budget_exceeded());
        let lighting = &preview.scene().lighting;
        assert!(lighting.light("a").is_some());
        assert_eq!(lighting.light("y").unwrap().kind, Light::spot(None).kind);
        let packed = PackedLighting::try_pack(lighting).unwrap();
        assert_eq!(packed.uniform.mode_counts, [1, 5, 0, 1]);
        assert_eq!(packed.local_lights.len(), 5);
        let expected = Vec3::new(FRAC_PI_6.cos(), FRAC_PI_6.sin(), 0.0);
        // BTreeMap key order is ["a" (spot), "w" (point), "x" (point), "y" (spot), "z" (point)].
        for slot in [0_usize, 3] {
            assert!(
                Vec3::from_slice(&packed.uniform.spot_cones[slot][..3]).abs_diff_eq(expected, 1e-5)
            );
            assert!(packed.uniform.spot_cones[slot][3].is_finite());
            assert!(
                (packed.uniform.points[slot].position_inverse_range_squared[3] - 0.04).abs() < 1e-7
            );
        }

        let mut overflow =
            ComponentScene::from_legacy(&Session::new(Scene::empty("spots-overflow")).unwrap())
                .unwrap();
        for index in 0..=MAX_CLUSTERED_LOCAL_LIGHTS {
            overflow.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: format!("lamp-{index:04}"),
                name: format!("Lamp {index}"),
                parent: None,
                enabled: true,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: format!("l-{index:04}"),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.0; 3],
                        intensity: 1.0,
                        kind: Light::point(None).kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                }],
            });
        }
        let overflow_preview = project(&overflow).unwrap();
        assert!(overflow_preview.light_budget_exceeded());
        assert_eq!(
            overflow_preview.scene().lighting.light_count(),
            MAX_CLUSTERED_LOCAL_LIGHTS
        );
        assert!(overflow_preview
            .scene()
            .lighting
            .light(&format!("l-{MAX_CLUSTERED_LOCAL_LIGHTS:04}"))
            .is_none());
    }

    #[test]
    fn frame_uses_only_target_world_geometry_in_all_three_views() {
        let mut setup = Scene::demo();
        setup.objects[0].transform.translation = [120., 2., -25.];
        let scene = ComponentScene::from_legacy(&Session::new(setup).unwrap()).unwrap();
        let preview = project(&scene).unwrap();
        let ids = std::collections::HashSet::from(["left"]);
        for (preset, yaw, pitch) in [
            (ViewPreset::Front, 0., 0.),
            (ViewPreset::Right, std::f32::consts::FRAC_PI_2, 0.),
            (ViewPreset::Top, 0., std::f32::consts::FRAC_PI_2),
        ] {
            let camera = preview
                .framed_camera(&ids, &BTreeMap::new(), 0.6, None, Some(preset))
                .unwrap();
            assert_eq!(camera.target, [120., 2., -25.]);
            assert_eq!(
                (camera.yaw, camera.pitch, camera.orthographic),
                (yaw, pitch, true)
            );
            assert!(camera.distance < 5. && camera.matrices(0.6).is_some());
        }
    }

    #[test]
    fn sheared_mesh_draw_transform_is_shared_by_fit_and_hit_testing() {
        use rot_scene::component_scene::ObjectNode;
        let mut legacy = Scene::demo();
        legacy.objects.truncate(1);
        legacy.objects[0].transform.rotation = [0.0, 0.0, 0.6];
        let mut components = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        components.objects[0].parent = Some("parent".into());
        components.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "parent".into(),
            name: "Parent".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [8.0, 5.0, 2.0],
                rotation: [0.0, 0.4, 0.0],
                scale: [2.0, 0.5, 3.0],
            },
            components: Vec::new(),
        });
        let world = components.world_matrices().unwrap()[0];
        assert!(Transform::try_from_affine(world).is_err());
        let preview = project(&components).unwrap();
        assert_eq!(preview.matrices, [world.as_mat4()]);
        let draw = DrawScene {
            scene: preview.scene(),
            reflection_probes: &[],
            light_probes: &[],
            light_probe_volumes: &[],
            prepared: None,
            particles: None,
            sprites: None,
            matrices: Some(&preview.matrices),
            skin_matrices: &[],
            skin_ranges: &[],
            lod_rows: None,
            shadow_rows: None,
            shape_rows: None,
            static_rows: None,
            foliage: &[],
            generated: &rot_scene::tilemap::GeneratedMeshes::NONE,
            unpickable: None,
            transform_camera: None,
            camera_outputs: &[],
            excluded_objects: &[],
            shader_time: 0.0,
            shader_values: None,
            lod_bias: 1.0,
            lod_place: Default::default(),
            lod_memory: None,
            wind: Default::default(),
            wind_zones: &[],
            post_process: None,
            post_volumes: &[],
            flares: &[],
            waters: &[],
            lights_2d: None,
            camera_looks: &[],
            camera_post: None,
            camera_key: 0,
            debug_shapes: None,
            motion_vectors: false,
            camera_culling: &[],
            object_layers: None,
            hidden_layers: 0,
            snaps_to_pixels: false,
            ui_world: None,
            world_ui: None,
            atlases: None,
        };
        let meshes = BTreeMap::new();
        let camera = super::super::Camera::fit_objects(draw.objects(), &meshes, 1.0).unwrap();
        let target = world.w_axis.truncate().as_vec3();
        assert!(camera.target.abs_diff_eq(target, 1e-5));
        let (view, projection, _) = camera.checked_matrices(1.0).unwrap();
        let vp = projection * view;
        let ndc = vp.project_point3(target);
        assert_eq!(
            super::super::pick(draw, &meshes, vp, ndc.x, ndc.y).as_deref(),
            Some("left")
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
        let sample = egui::pos2((ndc.x + 1.) * 50., (1. - ndc.y) * 50.);
        let matrices = (view.to_cols_array_2d(), projection.to_cols_array_2d());
        assert_eq!(
            preview.pick_at(&meshes, matrices, rect, sample).as_deref(),
            Some("left")
        );
        let select = egui::Rect::from_center_size(rect.center(), egui::vec2(5.0, 5.0));
        assert_eq!(
            super::super::objects_in_rect(draw, &meshes, vp, rect, select),
            ["left"]
        );

        // The locked object remains drawn and framed, but picking must use
        // the same geometry filter for both a click and a rectangle.
        let locked = ["left".into()].into_iter().collect();
        let draw = DrawScene {
            unpickable: Some(&locked),
            transform_camera: None,
            ..draw
        };
        let locked_preview = project_editor(
            &components,
            &BTreeSet::new(),
            locked.clone(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            locked_preview.pick_at(&meshes, matrices, rect, sample),
            None
        );
        assert_eq!(draw.objects().count(), 1);
        assert_eq!(super::super::pick(draw, &meshes, vp, ndc.x, ndc.y), None);
        assert!(super::super::objects_in_rect(draw, &meshes, vp, rect, select).is_empty());
    }

    #[test]
    fn viewer_loads_both_formats_and_preserves_projected_geometry() {
        let directory = tempfile::tempdir().unwrap();
        let legacy_file = directory.path().join("legacy.json");
        let component_file = directory.path().join("component.json");
        let mut legacy = Scene::demo();
        legacy.hierarchy.groups.insert(
            "parent".into(),
            Group {
                name: Some("Parent".into()),
                transform: Transform {
                    translation: [1.0, 1.0, 1.0],
                    scale: [2.0; 3],
                    ..Transform::default()
                },
            },
        );
        legacy
            .hierarchy
            .parents
            .insert("left".into(), "parent".into());
        let poses = legacy.resolve_poses().unwrap();
        let mut session = Session::new(legacy.clone()).unwrap();
        session.save(&legacy_file).unwrap();
        assert_eq!(open(&legacy_file).unwrap().scene(), &legacy);
        let mut converted = ComponentScene::from_legacy(&session).unwrap();
        converted.objects[1].enabled = false;
        converted.save_new(&component_file).unwrap();
        let original = fs::read(&component_file).unwrap();

        let LoadedPreview::Components(preview) = open(&component_file).unwrap() else {
            panic!("component preview")
        };
        assert_eq!(preview.scene().objects.len(), legacy.objects.len() - 1);
        assert_eq!(preview.scene().objects[0].id, "left");
        assert!(preview.matrices[0].abs_diff_eq(
            super::super::model(&Object {
                transform: poses.transforms["left"].clone(),
                ..legacy.objects[0].clone()
            }),
            1e-6
        ));
        assert_eq!(preview.scene().objects[0].color, legacy.objects[0].color);
        assert!(preview.scene().hierarchy.is_empty());
        assert_eq!(fs::read(&component_file).unwrap(), original);
    }

    #[test]
    fn skinned_preview_updates_world_matrices_and_picks_posed_triangle() {
        use rot_scene::component_scene::{ComponentInstance, ObjectNode};

        let mut mesh = rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        mesh.skin_joints = Some(vec![[0, 0, 0, 0]; 3]);
        mesh.skin_weights = Some(vec![[1.0, 0.0, 0.0, 0.0]; 3]);
        let meshes = BTreeMap::from([("tri".into(), Arc::new(mesh))]);

        let mut components =
            ComponentScene::from_legacy(&Session::new(Scene::empty("skinned-preview")).unwrap())
                .unwrap();
        components.objects = vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "bone".into(),
                name: "Bone".into(),
                parent: None,
                transform: Transform {
                    translation: [4.0, 0.0, 0.0],
                    ..Transform::default()
                },
                enabled: true,
                components: vec![],
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "mesh-obj".into(),
                name: "Mesh".into(),
                parent: None,
                transform: Transform::default(),
                enabled: true,
                components: vec![
                    ComponentInstance {
                        id: "mesh".into(),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry: Geometry::Imported {
                                asset: "tri".into(),
                            },
                            tint: [1.0; 4],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    },
                    ComponentInstance {
                        id: "skin".into(),
                        enabled: true,
                        kind: Component::Skin {
                            joints: vec!["bone".into()],
                            inverse_bind_matrices: vec![Mat4::IDENTITY.to_cols_array()],
                        },
                    },
                ],
            },
        ];

        let mut preview = project(&components).unwrap();
        assert!(preview.has_skinning());
        let vp = Mat4::orthographic_rh(-10.0, 10.0, -10.0, 10.0, -10.0, 10.0);
        let ndc_posed = vp.project_point3(Vec3::new(4.2, 0.2, 0.0));
        let ndc_bind = vp.project_point3(Vec3::new(0.2, 0.2, 0.0));
        assert_eq!(
            super::super::pick(preview.draw_scene(), &meshes, vp, ndc_posed.x, ndc_posed.y)
                .as_deref(),
            Some("mesh-obj")
        );
        assert_eq!(
            super::super::pick(preview.draw_scene(), &meshes, vp, ndc_bind.x, ndc_bind.y),
            None
        );

        // Scrubbing bone live moves the skin without rebuilding the preview.
        preview
            .update_object_worlds(std::iter::once((
                0,
                DMat4::from_translation(DVec3::new(-4.0, 0.0, 0.0)),
            )))
            .unwrap();
        let ndc_moved = vp.project_point3(Vec3::new(-3.8, 0.2, 0.0));
        assert_eq!(
            super::super::pick(preview.draw_scene(), &meshes, vp, ndc_moved.x, ndc_moved.y)
                .as_deref(),
            Some("mesh-obj")
        );
        assert_eq!(
            super::super::pick(preview.draw_scene(), &meshes, vp, ndc_posed.x, ndc_posed.y),
            None
        );
    }
}

#[cfg(test)]
#[path = "foliage_draw_tests.rs"]
mod foliage_draw_tests;

#[cfg(test)]
#[path = "shadow_casting_tests.rs"]
mod shadow_casting_tests;

#[cfg(test)]
#[path = "vertex_offset_cull_tests.rs"]
mod vertex_offset_cull_tests;

#[cfg(test)]
#[path = "modular_kit_tests.rs"]
mod modular_kit_tests;

#[cfg(test)]
#[path = "sprite_pick_tests.rs"]
mod sprite_pick_tests;
