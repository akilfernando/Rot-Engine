use super::super::component_field;
use super::{
    component_declared_properties::{reference_field, ReferenceKind, References, Reveal},
    component_value_preview::ValuePreview,
    ComponentWorkspace,
};
use crate::{
    behavior_worker::{Frame, RunKey},
    editor_theme,
    strings::Text,
    ui_kit,
};
use eframe::egui;
use rot_scene::{
    camera_output::{
        CameraOutput, RenderTextureFormat, RenderTextureName, MAX_RENDER_TEXTURE_DIMENSION,
    },
    component_scene::{
        CameraSelectionReason, CameraView, Component, ComponentInstance, ComponentScene,
        ObjectHierarchy, ObjectNode, OrthographicClip, TransformCameraPose, TransformLens,
        TransformOrthographic,
    },
    ComponentDrawPlan, PlayerAnchor, PlayerView, RuntimeVisualOverrides, SceneDrawFrame,
    SceneError, Transform,
};
use std::collections::HashMap;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct CameraPreview {
    navigation: rot_render::NavigationOptions,
    canvases: rot_app::GameUiWorld,
    component: Option<String>,
    plan: Option<PreviewPlan>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewSource {
    revision: u64,
    play: Option<(RunKey, Option<u64>)>,
    /// Path Meshes follow the terrains of these assets.
    assets: u64,
}

struct PreviewPlan {
    source: PreviewSource,
    /// The scene of Play the plan was made from. Play makes a new one when
    /// objects come or go; the weak reference keeps its address its own.
    live: Option<Weak<ComponentScene>>,
    hierarchy: ObjectHierarchy,
    plan: ComponentDrawPlan,
    authored: Option<AuthoredPreview>,
    rotations: Vec<glam::DQuat>,
    sample: Option<((u64, u64), Option<TransformCameraPose>)>,
}

struct AuthoredPreview {
    draw: SceneDrawFrame,
    world: Vec<glam::DMat4>,
}

impl PreviewPlan {
    fn build(
        source: PreviewSource,
        scene: &ComponentScene,
        settings: &rot_scene::physics_settings::PhysicsSettings,
        shader_values: Option<std::sync::Arc<rot_scene::shader_values::ShaderValues>>,
        meshes: &rot_scene::path_mesh::MeshMap,
    ) -> Result<Self, SceneError> {
        let hierarchy = ObjectHierarchy::build(&scene.objects)?;
        let indices = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let plan = ComponentDrawPlan::new(
            scene,
            &hierarchy,
            &indices,
            source.revision,
            settings.sorting_layers(),
        )?
        .with_ground(scene, &hierarchy, meshes);
        let mut rotations = Vec::new();
        let authored = if source.play.is_none() {
            let local: Vec<_> = scene
                .objects
                .iter()
                .map(|object| object.transform.clone())
                .collect();
            let mut world = Vec::new();
            scene.resolve_world_matrices_and_rotations_into(
                &hierarchy,
                &local,
                &mut world,
                &mut rotations,
            )?;
            let mut draw = plan.build_frame(scene, &world, &rotations)?;
            draw.set_object_layers(rot_scene::camera_culling::object_layers(
                scene, settings, None,
            ));
            draw.set_shader_values(shader_values);
            Some(AuthoredPreview { draw, world })
        } else {
            None
        };
        Ok(Self {
            source,
            live: None,
            hierarchy,
            plan,
            authored,
            rotations,
            sample: None,
        })
    }

    fn view<'a>(
        &'a mut self,
        camera: &str,
        scene: &ComponentScene,
        frame: Option<&'a Frame>,
    ) -> Option<(TransformCameraPose, &'a SceneDrawFrame)> {
        if let Some(draw) = frame.and_then(|frame| frame.draw_frame.as_ref()) {
            if let Some(pose) = draw.chase_camera_pose(camera) {
                return Some((pose, draw));
            }
        }
        let sample = frame.map_or((0, 0), |frame| (frame.tick, frame.commit_revision));
        if self
            .sample
            .as_ref()
            .is_none_or(|(previous, _)| *previous != sample)
        {
            let world = if let Some(frame) = frame {
                let local = frame.component_transforms.as_deref()?;
                scene.resolve_world_rotations_into(&self.hierarchy, local, &mut self.rotations);
                frame.component_world_matrices.as_deref()?
            } else {
                &self.authored.as_ref()?.world
            };
            let default_overrides = RuntimeVisualOverrides::default();
            let overrides = frame
                .and_then(|frame| frame.component_visual_overrides.as_deref())
                .unwrap_or(&default_overrides);
            let pose = self
                .plan
                .camera_pose(camera, world, &self.rotations, overrides)
                .ok()?;
            self.sample = Some((sample, pose));
        }
        let (_, pose) = self.sample?;
        let draw = frame
            .and_then(|frame| frame.draw_frame.as_ref())
            .or_else(|| self.authored.as_ref().map(|authored| &authored.draw))?;
        Some((pose?, draw))
    }
}

impl CameraPreview {
    /// The field of view of the last pose shown, in degrees.
    #[cfg(test)]
    pub(super) fn shown_fov(&self) -> Option<f32> {
        use rot_scene::component_scene::TransformProjection;
        match self.plan.as_ref()?.sample?.1?.projection {
            TransformProjection::Perspective {
                vertical_fov_degrees,
            } => Some(vertical_fov_degrees),
            TransformProjection::Orthographic { .. } => None,
        }
    }

    pub(super) fn clear(&mut self) {
        self.plan = None;
    }
}

impl ComponentWorkspace {
    pub(super) fn selected_camera_preview(&mut self, ui: &mut egui::Ui) {
        if !self.draw_camera_preview || self.inspected().len() != 1 {
            return;
        }
        let width = ui.available_width();
        let height = (width * 9.0 / 16.0).clamp(64.0, 160.0);
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        if let Some(fonts) = self.world_canvas_fonts() {
            self.camera_preview.canvases.set_fonts(fonts);
        }
        let frame = self.runtime.displayed_frame().filter(|frame| {
            !self.edit_scene_during_play
                && frame.component_scene.is_some()
                && self
                    .runtime
                    .frame_is_current(frame, self.session.revision())
        });
        let scene = frame
            .and_then(|frame| frame.component_scene.as_deref())
            .unwrap_or_else(|| ValuePreview::scene_or(&self.value_preview, &self.session));
        let Some(camera) = self
            .inspected()
            .iter()
            .next()
            .and_then(|id| scene.objects.iter().find(|object| object.id == *id))
            .and_then(|object| {
                object.components.iter().find(|component| {
                    component.enabled && matches!(component.kind, Component::Camera { .. })
                })
            })
        else {
            return;
        };
        // A scrolled-out preview keeps its inspector space but needs no targets.
        ui.weak(Text::CameraPreview.plain());
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::empty());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let source = PreviewSource {
            revision: self.shown_stamp(),
            play: frame.map(|frame| (frame.key, frame.visit_number())),
            assets: self.material_asset_revision(),
        };
        let preview = &mut self.camera_preview;
        if preview.component.as_deref() != Some(camera.id.as_str()) {
            preview.component = Some(camera.id.clone());
            preview.navigation.view_content_epoch += 1;
            if let Some(plan) = &mut preview.plan {
                plan.sample = None;
            }
        }
        let live = frame.and_then(|frame| frame.component_scene.as_ref());
        if preview.plan.as_ref().is_none_or(|plan| {
            plan.source != source || plan.live.as_ref().map(Weak::as_ptr) != live.map(Arc::as_ptr)
        }) {
            preview.plan = PreviewPlan::build(
                source,
                scene,
                &self.physics_settings,
                self.shader_values.shown(),
                &self.meshes,
            )
            .ok();
            if let Some(plan) = &mut preview.plan {
                plan.live = live.map(Arc::downgrade);
            }
        }
        let Some((pose, draw)) = preview
            .plan
            .as_mut()
            .and_then(|plan| plan.view(&camera.id, scene, frame))
        else {
            return;
        };
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("camera_preview")
                .max_rect(rect),
        );
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        child.disable();
        preview.navigation.view_key = rot_render::ViewKey::CameraPreview;
        preview.navigation.enabled = false;
        preview.navigation.show_controls = false;
        preview.navigation.player_view = true;
        preview.navigation.screen_color = self.screen_color.for_view(
            self.screen_color_renderer.as_ref(),
            ui.ctx(),
            draw.scene().screen_color.as_ref(),
            |error| {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::ScreenColorShader.plain(),
                    error,
                )
            },
        );
        preview.navigation.screen_colors = self.screen_color.for_sources(
            self.screen_color_renderer.as_ref(),
            ui.ctx(),
            rot_render::frame_screen_colors(draw),
            |error| {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::ScreenColorShader.plain(),
                    error,
                )
            },
        );
        preview.navigation.world_ui = preview.canvases.painter(
            ui.ctx(),
            draw.ui_world(),
            self.shown_textures.for_frame(&self.textures, draw),
        );
        preview.navigation.atlases = self.sprite_atlases.map();
        let mut surface =
            rot_render::allocate_viewport(&mut child, draw.scene(), &[], &mut preview.navigation);
        surface.input_owned = true;
        surface.set_transform_camera(Some(pose));
        surface.set_view_camera(Some(&camera.id));
        rot_render::render_viewport_draw_frame(
            &mut child,
            draw,
            &[],
            &self.meshes,
            self.shown_textures.for_frame(&self.textures, draw),
            &mut preview.navigation,
            surface,
        );
        self.live_views.push(rot_render::ViewKey::CameraPreview);
    }
}

#[derive(Default)]
pub(super) struct Authoring {
    draft: Option<Draft>,
    submitted: Option<SceneShot>,
    rendered: Option<SceneShot>,
}

struct SceneShot {
    state: rot_render::CameraState,
    matrices: rot_render::CameraMatrices,
    rect: egui::Rect,
    receipt: rot_render::FrameReceipt,
}

enum CameraShot {
    Perspective(PlayerView),
    Orthographic {
        transform: Transform,
        /// Boxed: a lens with its follow, look and path is large.
        lens: Box<TransformOrthographic>,
    },
}

struct Draft {
    shot: CameraShot,
    revision: u64,
    destination: Option<String>,
    choices: Vec<CameraChoice>,
    opened_frame: Option<u64>,
    error: Option<String>,
}

struct CameraChoice {
    id: String,
    label: String,
}

fn camera_choices(objects: &[ObjectNode]) -> Vec<CameraChoice> {
    let mut names = HashMap::new();
    let mut choices = Vec::new();
    for object in objects {
        for component in &object.components {
            if let Component::Camera { view, .. } = &component.kind {
                *names.entry(object.name.as_str()).or_insert(0usize) += 1;
                choices.push((&object.name, component.id.as_str(), camera_mode(view)));
            }
        }
    }
    choices
        .into_iter()
        .map(|(name, id, mode)| CameraChoice {
            id: id.to_owned(),
            label: if names[name.as_str()] > 1 {
                format!("{name} · {mode} · {id}")
            } else {
                format!("{name} · {mode}")
            },
        })
        .collect()
}

fn fixed_shot(
    state: rot_render::CameraState,
    matrices: rot_render::CameraMatrices,
    aspect: f32,
) -> Result<PlayerView, &'static str> {
    if state.orthographic {
        return Err(Text::CameraCapturePerspective.plain());
    }
    let view = PlayerView {
        anchor: PlayerAnchor::Fixed {
            position: state.target,
        },
        yaw: state.yaw,
        pitch: state.pitch,
        distance: state.distance,
        vertical_fov_degrees: 45.,
        confine: None,
    };
    let refused = Text::CameraCaptureBounds.plain();
    view.validate_settings().map_err(|_| refused)?;
    let projected = rot_render::player_view_projection(
        rot_scene::ResolvedPlayerView {
            anchor: state.target,
            yaw: state.yaw,
            pitch: state.pitch,
            distance: state.distance,
            vertical_fov_degrees: view.vertical_fov_degrees,
        },
        aspect,
    )
    .ok_or(refused)?;
    if matrices != (projected.view, projected.projection) {
        return Err(refused);
    }
    Ok(view)
}

pub(super) fn orthographic_shot(
    matrices: rot_render::CameraMatrices,
    aspect: f32,
) -> Result<(Transform, TransformOrthographic), &'static str> {
    use glam::{DMat3, DQuat, EulerRot, Mat4};

    let refused = Text::CameraCaptureOrthoBounds.plain();
    let (view, projection) = matrices;
    let world = Mat4::from_cols_array_2d(&view).as_dmat4().inverse();
    if !world.is_finite() {
        return Err(refused);
    }
    let (z, y, x) = DQuat::from_mat3(&DMat3::from_mat4(world))
        .normalize()
        .to_euler(EulerRot::ZYX);
    let transform = Transform {
        translation: world.w_axis.truncate().as_vec3().to_array(),
        rotation: [x as f32, y as f32, z as f32],
        ..Default::default()
    };
    transform.validate().map_err(|_| refused)?;
    let depth = f64::from(projection[2][2]);
    let near = f64::from(projection[3][2]) / depth;
    let lens = TransformOrthographic::new(
        (2.0 / f64::from(projection[1][1])) as f32,
        Some(aspect),
        OrthographicClip {
            near: near as f32,
            far: (near - depth.recip()) as f32,
        },
    );
    let camera = CameraView::Transform(TransformLens::Orthographic(lens.clone()));
    camera.validate_settings().map_err(|_| refused)?;
    let CameraView::Transform(authored_lens) = camera else {
        unreachable!()
    };
    let [x, y, z] = transform.rotation.map(f64::from);
    let pose = authored_lens
        .resolve_pose(
            transform.affine_matrix(),
            DQuat::from_euler(EulerRot::ZYX, z, y, x),
        )
        .map_err(|_| refused)?;
    let projected = rot_render::transform_camera_projection(pose, aspect).ok_or(refused)?;
    let close = |a: f32, b: f32, scale: f32| {
        a.is_finite() && b.is_finite() && (a - b).abs() <= 24.0 * f32::EPSILON * scale
    };
    let translation_scale = glam::Vec3::from_array(pose.eye).length().max(1.0);
    let view_matches = view
        .iter()
        .zip(projected.view)
        .enumerate()
        .all(|(column, (a, b))| {
            a.iter()
                .zip(b)
                .all(|(&a, b)| close(a, b, if column == 3 { translation_scale } else { 1.0 }))
        });
    let projection_matches = projection
        .iter()
        .flatten()
        .zip(projected.projection.into_iter().flatten())
        .all(|(&a, b)| close(a, b, a.abs().max(b.abs()).max(f32::MIN_POSITIVE)));
    if !view_matches || !projection_matches {
        return Err(refused);
    }
    Ok((transform, lens))
}

impl Authoring {
    pub(super) fn pending(&self) -> bool {
        self.draft.is_some()
    }

    fn observe_paint(&mut self) {
        if self
            .submitted
            .as_ref()
            .is_some_and(|shot| shot.receipt.is_fresh_painted())
        {
            self.rendered = self.submitted.take();
        }
    }

    pub(super) fn begin_frame(&mut self, editing_scene: bool) {
        if editing_scene {
            self.observe_paint();
        } else {
            self.clear_scene_view();
        }
    }

    pub(super) fn clear_scene_view(&mut self) {
        self.submitted = None;
        self.rendered = None;
    }

    pub(super) fn submit_scene_view(
        &mut self,
        state: Option<rot_render::CameraState>,
        viewport: &rot_render::ViewportInteraction,
    ) {
        self.submitted = state.map(|state| SceneShot {
            state,
            matrices: (viewport.view, viewport.projection),
            rect: viewport.rect,
            receipt: viewport.receipt.clone(),
        });
    }

    fn painted_shot(&mut self) -> Result<&SceneShot, &'static str> {
        self.observe_paint();
        self.rendered
            .as_ref()
            .ok_or(Text::CameraCaptureUnavailable.plain())
    }

    fn shot(&mut self) -> Result<CameraShot, &'static str> {
        self.painted_shot()?;
        let shot = self.rendered.as_ref().expect("painted shot");
        let aspect = shot.rect.aspect_ratio();
        if shot.state.orthographic {
            if self.submitted.as_ref().is_some_and(|pending| {
                pending.rect != shot.rect || pending.matrices != shot.matrices
            }) {
                return Err(Text::CameraCaptureUnavailable.plain());
            }
            orthographic_shot(shot.matrices, aspect).map(|(transform, lens)| {
                CameraShot::Orthographic {
                    transform,
                    lens: Box::new(lens),
                }
            })
        } else {
            fixed_shot(shot.state, shot.matrices, aspect).map(CameraShot::Perspective)
        }
    }
}

impl ComponentWorkspace {
    pub(super) fn default_camera_destination(&self) -> Option<String> {
        self.session
            .scene()
            .designated_camera()
            .and_then(|(_, component, view)| view.is_fixed().then(|| component.id.clone()))
    }

    pub(super) fn begin_camera_capture(&mut self) {
        if self.prefab_stage.is_some() {
            return;
        }
        if self.authored_edit_pending()
            || self.runtime.in_play_mode()
            || self.ai_transition_pending()
        {
            self.error = Some(Text::CameraFinishEdit.plain().into());
            return;
        }
        let shot = match self.camera_authoring.shot() {
            Ok(shot) => shot,
            Err(error) => {
                self.error = Some(error.into());
                return;
            }
        };
        let orthographic = matches!(shot, CameraShot::Orthographic { .. });
        if orthographic && self.current_animation_preview().is_some() {
            self.error = Some(Text::CameraCapturePreview.plain().into());
            return;
        }
        self.camera_authoring.draft = Some(Draft {
            shot,
            revision: self.session.revision(),
            destination: if orthographic {
                None
            } else {
                self.default_camera_destination()
            },
            choices: if orthographic {
                Vec::new()
            } else {
                camera_choices(&self.session.scene().objects)
            },
            opened_frame: None,
            error: None,
        });
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
    }

    pub(super) fn update_fixed_camera(
        &mut self,
        revision: u64,
        destination: Option<&str>,
        view: PlayerView,
    ) -> Result<u64, SceneError> {
        view.validate_settings()?;
        if view.followed_target().is_some() {
            return Err(SceneError::Invalid(Text::CameraOnlyFixed.plain().into()));
        }
        let Some(id) = destination else {
            return self.create_game_camera(revision, view.into(), Transform::default());
        };
        let scene = self.session.scene();
        let mut object = scene
            .objects
            .iter()
            .find(|object| {
                object.components.iter().any(|component| {
                    component.id == id && matches!(component.kind, Component::Camera { .. })
                })
            })
            .cloned()
            .ok_or_else(|| SceneError::Invalid(Text::CameraDestinationMissing.plain().into()))?;
        let camera = object
            .components
            .iter_mut()
            .find(|component| component.id == id)
            .expect("camera owner was found");
        let Component::Camera { view: old_view, .. } = &mut camera.kind else {
            unreachable!("View capture found a Camera component");
        };
        *old_view = view.into();
        self.put_game_camera(revision, id.to_owned(), object)
    }

    pub(super) fn create_game_camera(
        &mut self,
        revision: u64,
        view: CameraView,
        transform: Transform,
    ) -> Result<u64, SceneError> {
        let scene = self.session.scene();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let object_id = (revision..)
            .map(|n| format!("game-camera-{stamp:x}-{n:x}"))
            .find(|id| {
                !scene.objects.iter().any(|object| {
                    object.id == *id
                        || object.components.iter().any(|component| {
                            component.id.strip_suffix("-camera") == Some(id.as_str())
                        })
                })
            })
            .expect("finite camera IDs");
        let id = format!("{object_id}-camera");
        let object = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: object_id,
            name: Text::GameCameraName.plain().into(),
            parent: None,
            enabled: true,
            transform,
            components: vec![ComponentInstance {
                id: id.clone(),
                enabled: true,
                kind: Component::Camera {
                    view,
                    priority: 0,
                    output: None,
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        };
        self.put_game_camera(revision, id, object)
    }

    fn put_game_camera(
        &mut self,
        revision: u64,
        id: String,
        object: ObjectNode,
    ) -> Result<u64, SceneError> {
        let next = self.session.put_gameplay_camera(revision, id, object)?;
        if next != revision {
            self.refresh();
        }
        Ok(next)
    }

    #[cfg(any(unix, windows))]
    pub(super) fn create_camera_from_painted_orthographic(
        &mut self,
        revision: u64,
        rect: egui::Rect,
        matrices: rot_render::CameraMatrices,
    ) -> Result<u64, (&'static str, String)> {
        let painted = self
            .camera_authoring
            .painted_shot()
            .map_err(|message| ("viewport_pending", message.into()))?;
        if painted.rect != rect || painted.matrices != matrices {
            return Err(("stale_view", Text::CameraCaptureUnavailable.plain().into()));
        }
        if !painted.state.orthographic {
            return Err((
                "invalid_player_view",
                Text::CameraCaptureOrthographic.plain().into(),
            ));
        }
        let (transform, lens) = orthographic_shot(matrices, rect.aspect_ratio())
            .map_err(|message| ("invalid_player_view", message.into()))?;
        self.create_game_camera(
            revision,
            CameraView::Transform(TransformLens::Orthographic(lens)),
            transform,
        )
        .map_err(|error| ("invalid_player_view", error.to_string()))
    }

    pub(super) fn set_camera_designation(
        &mut self,
        revision: u64,
        destination: Option<String>,
    ) -> Result<u64, SceneError> {
        let next = self.session.set_gameplay_camera(revision, destination)?;
        if next != revision {
            self.refresh();
        }
        Ok(next)
    }

    pub(super) fn defer_camera_close(&mut self, ctx: &egui::Context) -> bool {
        let Some(draft) = self.camera_authoring.draft.as_mut() else {
            return false;
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        draft.error = Some(Text::GameCameraFinishBeforeClose.plain().into());
        true
    }

    pub(super) fn show_camera_draft(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.camera_authoring.draft.take() else {
            return;
        };
        let frame = ctx.cumulative_frame_nr();
        let popup_open = egui::Popup::is_any_open(ctx);
        let enter = draft.opened_frame.is_some_and(|opened| opened != frame)
            && ctx.input(|input| input.key_pressed(egui::Key::Enter));
        let label = draft
            .destination
            .as_deref()
            .and_then(|id| {
                draft
                    .choices
                    .iter()
                    .find(|choice| choice.id == id)
                    .map(|choice| choice.label.as_str())
            })
            .unwrap_or(Text::CameraNew.plain());
        let response = egui::Modal::new(egui::Id::unique("v23_game_camera"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(360.));
                ui.heading(Text::SetGameCameraFromView.plain());
                if matches!(draft.shot, CameraShot::Perspective(_)) {
                    ui_kit::property_row_with_label(
                        ui,
                        Text::ComponentCamera.plain(),
                        |ui, name| {
                            egui::ComboBox::from_id_salt("destination")
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.destination,
                                        None,
                                        Text::CameraNew.plain(),
                                    );
                                    for choice in &draft.choices {
                                        ui.selectable_value(
                                            &mut draft.destination,
                                            Some(choice.id.clone()),
                                            choice.label.as_str(),
                                        )
                                        .on_hover_text(&choice.id);
                                    }
                                })
                                .response
                                .labelled_by(name);
                        },
                    );
                } else {
                    ui_kit::property_row(ui, Text::ComponentCamera.plain(), |ui| {
                        ui.label(Text::CameraNew.plain());
                    });
                }
                if let Some(error) = &draft.error {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                ui.horizontal(|ui| {
                    let cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                    let apply = editor_theme::primary_button(ui, Text::CameraSet.plain());
                    if draft.opened_frame.is_none() {
                        apply.request_focus();
                    }
                    (apply.clicked(), cancel)
                })
                .inner
            });
        draft.opened_frame.get_or_insert(frame);
        let (apply, cancel) = response.inner;
        let escape = response.is_top_modal
            && !response.any_popup_open
            && !popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel || escape {
            return;
        }
        if apply || (enter && !popup_open && !egui::Popup::is_any_open(ctx)) {
            let result = match &draft.shot {
                CameraShot::Perspective(view) => self.update_fixed_camera(
                    draft.revision,
                    draft.destination.as_deref(),
                    view.clone(),
                ),
                CameraShot::Orthographic { transform, lens } => self.create_game_camera(
                    draft.revision,
                    CameraView::Transform(TransformLens::Orthographic((**lens).clone())),
                    transform.clone(),
                ),
            };
            match result {
                Ok(_) => {
                    let scene = self.session.scene();
                    if let Some((index, _, _)) = scene.designated_camera() {
                        self.select(Some(scene.objects[index].id.clone()));
                    }
                    self.error = None;
                    return;
                }
                Err(error) => draft.error = Some(error.to_string()),
            }
        }
        self.camera_authoring.draft = Some(draft);
    }

    pub(super) fn camera_controls(&mut self, ui: &mut egui::Ui) {
        let Some(object) = self.draft.as_ref().filter(|object| {
            object
                .components
                .iter()
                .any(|component| matches!(component.kind, Component::Camera { .. }))
        }) else {
            return;
        };
        let scene = self.session.scene();
        let runtime = self.runtime.displayed_frame();
        let (active, world) = if let Some(frame) = runtime {
            (
                frame
                    .draw_frame
                    .as_ref()
                    .and_then(rot_scene::SceneDrawFrame::active_camera),
                frame.component_scene.as_deref().unwrap_or(scene),
            )
        } else {
            (
                self.preview
                    .as_ref()
                    .ok()
                    .and_then(|preview| preview.active_camera()),
                scene,
            )
        };
        ui_kit::property_row(ui, Text::CameraActive.plain(), |ui| {
            if let Some(active) = active {
                let name = world
                    .objects
                    .iter()
                    .find(|object| object.id == active.object_id)
                    .map_or(active.object_id.as_str(), |object| object.name.as_str());
                let reason = match active.reason {
                    CameraSelectionReason::OnlyEnabled => Text::CameraOnlyEnabled,
                    CameraSelectionReason::HighestPriority => Text::CameraHighestPriority,
                    CameraSelectionReason::PreferredTie => Text::CameraPreferredTie,
                    CameraSelectionReason::HierarchyTie => Text::CameraHierarchyTie,
                    CameraSelectionReason::CameraArea => Text::CameraAreaHolds,
                };
                ui.vertical(|ui| {
                    ui.label(name).on_hover_text(&active.component_id);
                    ui.weak(reason.plain());
                });
            } else {
                ui.weak(Text::CameraNoneEnabled.plain());
            }
        });
        let editable = !self.authored_edit_pending() && !self.runtime.in_play_mode();
        let mut intent = None;
        for component in object
            .components
            .iter()
            .filter(|component| matches!(component.kind, Component::Camera { .. }))
        {
            let preferred = scene.gameplay_camera.as_deref() == Some(component.id.as_str());
            let Component::Camera { output, .. } = &component.kind else {
                continue;
            };
            if !preferred && !CameraOutput::is_primary(output.as_ref()) {
                continue;
            }
            let label = if preferred {
                Text::CameraClearPreference
            } else {
                Text::CameraMakeActive
            };
            if ui
                .push_id(&component.id, |ui| {
                    ui.add_enabled(editable, egui::Button::new(label.plain()))
                })
                .inner
                .on_hover_text(&component.id)
                .clicked()
            {
                intent = Some((!preferred).then(|| component.id.clone()));
            }
        }
        if let Some(intent) = intent {
            self.error = self
                .set_camera_designation(self.session.revision(), intent)
                .err()
                .map(|error| error.to_string());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Automatic,
    Viewport,
    Texture,
}

impl OutputMode {
    fn label(self) -> Text {
        match self {
            Self::Automatic => Text::CameraOutputAutomatic,
            Self::Viewport => Text::CameraOutputViewport,
            Self::Texture => Text::CameraOutputTexture,
        }
    }
}

pub(in crate::scene_editor) fn output_fields(
    ui: &mut egui::Ui,
    component: &str,
    output: &mut Option<CameraOutput>,
    references: &References<'_>,
) -> (bool, Option<Reveal>) {
    let before = output.clone();
    let original = match output {
        None => OutputMode::Automatic,
        Some(CameraOutput::Viewport { .. }) => OutputMode::Viewport,
        Some(CameraOutput::Texture { .. }) => OutputMode::Texture,
    };
    let mut mode = original;
    ui_kit::property_row_with_label(ui, Text::CameraOutput.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("camera-output-mode")
            .width(ui.available_width())
            .selected_text(mode.label().plain())
            .show_ui(ui, |ui| {
                for choice in [
                    OutputMode::Automatic,
                    OutputMode::Viewport,
                    OutputMode::Texture,
                ] {
                    ui.selectable_value(&mut mode, choice, choice.label().plain());
                }
            })
            .response
            .labelled_by(label);
    });
    if mode != original {
        *output = match mode {
            OutputMode::Automatic => None,
            OutputMode::Viewport => Some(CameraOutput::Viewport {
                rect: [0.0, 0.0, 1.0, 1.0],
                primary: true,
                order: 0,
            }),
            OutputMode::Texture => Some(CameraOutput::Texture {
                name: unique_texture_name(component, references.objects),
                size: [512, 512],
                format: RenderTextureFormat::Rgba8Srgb,
                excluded_objects: Vec::new(),
            }),
        };
        component_field::note(ui, Text::CameraOutput);
    }
    let mut reveal = None;
    match output {
        None => {}
        Some(CameraOutput::Viewport {
            rect,
            primary,
            order,
        }) => {
            for (value, text) in rect.iter_mut().zip([
                Text::ComponentAxisX,
                Text::ComponentAxisY,
                Text::UiWidth,
                Text::ComponentHeight,
            ]) {
                ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
                    component_field::number(ui, value, text, 0.01, 0.0..=1.0)
                        .labelled_by(label)
                        .on_hover_text(Text::CameraOutputViewportHint.plain());
                });
            }
            ui_kit::property_row_with_label(ui, Text::CameraOutputPrimary.plain(), |ui, label| {
                if ui
                    .checkbox(primary, "")
                    .labelled_by(label)
                    .on_hover_text(Text::CameraOutputPrimaryHint.plain())
                    .changed()
                {
                    component_field::note(ui, Text::CameraOutputPrimary);
                }
            });
            ui_kit::property_row_with_label(ui, Text::CameraOutputOrder.plain(), |ui, label| {
                component_field::number(
                    ui,
                    order,
                    Text::CameraOutputOrder,
                    1.0,
                    i32::MIN..=i32::MAX,
                )
                .labelled_by(label)
                .on_hover_text(Text::CameraOutputOrderHint.plain());
            });
        }
        Some(CameraOutput::Texture {
            name,
            size,
            excluded_objects,
            ..
        }) => {
            ui_kit::property_row_with_label(ui, Text::ComponentName.plain(), |ui, label| {
                let width = ui.available_width();
                let old = name.0.clone();
                let field =
                    component_field::text(ui, &mut name.0, |edit| edit.desired_width(width))
                        .labelled_by(label);
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ComponentName, field.id);
                let _ = field;
                if name.0 != old {
                    component_field::note(ui, Text::ComponentName);
                }
            });
            for (value, text) in size.iter_mut().zip([Text::UiWidth, Text::ComponentHeight]) {
                ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
                    component_field::number(ui, value, text, 1.0, 1..=MAX_RENDER_TEXTURE_DIMENSION)
                        .labelled_by(label);
                });
            }
            ui_kit::property_row(ui, Text::CameraOutputFormat.plain(), |ui| {
                ui.label(Text::CameraOutputSrgb.plain());
            });
            let mut edit = None;
            for index in 0..=excluded_objects.len() {
                let current = excluded_objects.get(index).map(String::as_str);
                let slot = current.unwrap_or("");
                let text = Text::CameraOutputExcludeObject;
                ui.push_id(("camera-exclude", index, slot), |ui| {
                    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
                        let (chosen, target, _) = reference_field(
                            ui,
                            (text.plain(), label),
                            ReferenceKind::Object,
                            current,
                            references,
                            false,
                        );
                        if let Some(chosen) = chosen {
                            edit = Some((index, chosen));
                        }
                        if target.is_some() {
                            reveal = target;
                        }
                    });
                })
                .response
                .on_hover_text(Text::CameraOutputExcludeHint.plain());
            }
            if let Some((index, chosen)) = edit {
                match chosen {
                    Some(id) if !excluded_objects.contains(&id) => {
                        if let Some(slot) = excluded_objects.get_mut(index) {
                            *slot = id;
                        } else {
                            excluded_objects.push(id);
                        }
                    }
                    None if index < excluded_objects.len() => {
                        excluded_objects.remove(index);
                    }
                    _ => {}
                }
                component_field::note(ui, Text::CameraOutputExcludeObject);
            }
        }
    }
    (before != *output, reveal)
}

#[cfg(test)]
fn culling_tick_id(layer: u8) -> egui::Id {
    egui::Id::unique("camera-culling-tick").with(layer)
}

/// The id of a layer's Culling Layers tick in the last frame, for tests.
#[cfg(test)]
pub(in crate::scene_editor) fn culling_tick(ctx: &egui::Context, layer: u8) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(culling_tick_id(layer)))
}

/// Culling Layers: one tick for each named project layer, ticked while
/// this camera draws its objects. The camera stores what it hides, so a
/// layer added later is ticked.
pub(in crate::scene_editor) fn culling_fields(
    ui: &mut egui::Ui,
    hidden_layers: &mut u32,
    settings: &rot_scene::physics_settings::PhysicsSettings,
) -> bool {
    let before = *hidden_layers;
    let text = Text::CameraCullingLayers;
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        ui.vertical(|ui| {
            for layer in 0..rot_scene::physics_settings::LAYER_COUNT as u8 {
                let Some(name) = settings.name(layer) else {
                    continue;
                };
                let bit = 1u32 << layer;
                let mut drawn = *hidden_layers & bit == 0;
                let tick = ui
                    .push_id(("camera-culling", layer), |ui| {
                        ui.checkbox(&mut drawn, name)
                    })
                    .inner
                    .labelled_by(label)
                    .on_hover_text(Text::CameraCullingLayersHint.plain());
                #[cfg(test)]
                ui.data_mut(|data| data.insert_temp(culling_tick_id(layer), tick.id));
                if tick.changed() {
                    if drawn {
                        *hidden_layers &= !bit;
                    } else {
                        *hidden_layers |= bit;
                    }
                }
            }
        });
    });
    if *hidden_layers != before {
        component_field::note(ui, text);
    }
    *hidden_layers != before
}

/// A Camera's Culling Layers, when an AI app replaces the camera without
/// naming them: kept, as its Post-processing is.
pub(in crate::scene_editor) fn camera_culling_to_keep(
    object: &ObjectNode,
    fields: &serde_json::Value,
) -> Option<(String, u32)> {
    if fields.get("hidden_layers").is_some() || fields["type"] != "camera" {
        return None;
    }
    let id = fields["id"].as_str()?;
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Camera { hidden_layers, .. }
                if component.id == id && *hidden_layers != 0 =>
            {
                Some((id.to_owned(), *hidden_layers))
            }
            _ => None,
        })
}

pub(in crate::scene_editor) fn keep_camera_culling(object: &mut ObjectNode, id: &str, kept: u32) {
    for component in &mut object.components {
        if let Component::Camera { hidden_layers, .. } = &mut component.kind {
            if component.id == id {
                *hidden_layers = kept;
                return;
            }
        }
    }
}

fn unique_texture_name(component: &str, objects: &[ObjectNode]) -> RenderTextureName {
    // Component IDs obey the shared ASCII ID grammar. Reserve room for a
    // readable prefix and numeric suffix within the 128 byte name limit.
    let id = &component[..component.len().min(100)];
    (1..)
        .map(|suffix| {
            if suffix == 1 { format!("render-{id}") } else { format!("render-{id}-{suffix}") }
        })
        .find(|candidate| {
            !objects.iter().flat_map(|object| &object.components).any(|component| {
                matches!(&component.kind, Component::Camera { output: Some(CameraOutput::Texture { name, .. }), .. } if &name.0 == candidate)
            })
        })
        .map(RenderTextureName)
        .expect("finite camera count")
}

fn camera_mode(view: &CameraView) -> &'static str {
    match view {
        CameraView::Transform(rot_scene::component_scene::TransformLens::Perspective(_)) => {
            Text::CameraTransformPerspective.plain()
        }
        CameraView::Transform(rot_scene::component_scene::TransformLens::Orthographic(_)) => {
            Text::CameraTransformOrthographic.plain()
        }
        CameraView::Orbit(view) if view.followed_target().is_some() => Text::CameraFollow.plain(),
        CameraView::Orbit(_) => Text::CameraFixed.plain(),
        CameraView::ThirdPersonFollow(_) => Text::CameraThirdPersonFollow.plain(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orthographic_capture_keeps_top_orientation_and_tilted_lens() {
        for (yaw, pitch, aspect, distance) in [
            (0.0, std::f32::consts::FRAC_PI_2, 16.0 / 9.0, 10.0),
            (0.81, -0.4, 4.0 / 3.0, 7.2),
        ] {
            let state = rot_render::CameraState {
                target: [3.0, 2.0, -8.0],
                yaw,
                pitch,
                distance,
                orthographic: true,
            };
            let matrices = state.matrices(aspect).unwrap();
            let (transform, lens) = orthographic_shot(matrices, aspect).unwrap();
            assert_eq!(lens.aspect_ratio, Some(aspect));
            assert!(
                (lens.vertical_size - 2.0 * distance * (45_f32.to_radians() * 0.5).tan()).abs()
                    < 0.00001
            );
            assert!((lens.clip.near - distance * 0.001).abs() < 0.00001);
            assert!((lens.clip.far - distance * 100.0).abs() < 0.001);
            if yaw == 0.0 {
                assert!(
                    glam::Vec3::from_array(transform.translation)
                        .distance(glam::vec3(3.0, 12.0, -8.0))
                        < 0.0001
                );
                let [x, y, z] = transform.rotation;
                let rotation = glam::Quat::from_euler(glam::EulerRot::ZYX, z, y, x);
                assert!((rotation * -glam::Vec3::Z).distance(-glam::Vec3::Y) < 0.00001);
                assert!((rotation * glam::Vec3::Y).distance(glam::Vec3::Z) < 0.00001);
            }
            assert!(orthographic_shot(matrices, aspect + 0.1).is_err());
            let outside = rot_render::CameraState {
                target: [20_000.0, 0.0, 0.0],
                ..state
            };
            assert!(orthographic_shot(outside.matrices(aspect).unwrap(), aspect).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn exact_painted_orthographic_capture_uses_one_camera_undo() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("camera.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let camera = ComponentInstance {
            id: "prior-camera".into(),
            enabled: true,
            kind: Component::Camera {
                output: None,
                priority: 0,
                view: PlayerView {
                    anchor: PlayerAnchor::Fixed { position: [0.0; 3] },
                    yaw: 0.8,
                    pitch: 0.4,
                    distance: 6.0,
                    vertical_fov_degrees: 45.0,
                    confine: None,
                }
                .into(),
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        };
        scene.gameplay_camera = Some(camera.id.clone());
        scene.objects[0].components.push(camera);
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        let state = rot_render::CameraState {
            target: [1.0, 3.0, 2.0],
            yaw: 0.0,
            pitch: std::f32::consts::FRAC_PI_2,
            distance: 5.0,
            orthographic: true,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 40.0), egui::vec2(640.0, 360.0));
        let matrices = state.matrices(rect.aspect_ratio()).unwrap();
        let shot = SceneShot {
            state,
            matrices,
            rect,
            receipt: Default::default(),
        };
        editor.camera_authoring.submitted = Some(shot);
        assert_eq!(
            editor
                .create_camera_from_painted_orthographic(0, rect, matrices)
                .unwrap_err()
                .0,
            "viewport_pending"
        );
        editor.camera_authoring.rendered = editor.camera_authoring.submitted.take();
        let resized = egui::Rect::from_min_size(rect.min, egui::vec2(641.0, 360.0));
        assert_eq!(
            editor
                .create_camera_from_painted_orthographic(0, resized, matrices)
                .unwrap_err()
                .0,
            "stale_view"
        );
        assert_eq!(
            editor.capture_orthographic_camera(0, 1).unwrap_err().0,
            "stale_view"
        );
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(
            editor
                .create_camera_from_painted_orthographic(0, rect, matrices)
                .unwrap(),
            1
        );
        let authored = editor.session.scene();
        let (owner, _, camera) = authored.designated_camera().unwrap();
        assert_eq!(authored.objects[owner].parent, None);
        let CameraView::Transform(TransformLens::Orthographic(lens)) = camera else {
            panic!("expected a root Orthographic Camera");
        };
        assert_eq!(lens.aspect_ratio, Some(rect.aspect_ratio()));
        assert_eq!(authored.objects.len(), scene.objects.len() + 1);
        editor.command(super::super::Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn capture_uses_the_rendered_perspective_and_checks_both_matrices() {
        let state = rot_render::CameraState {
            target: [3., 2., -8.],
            yaw: 0.81,
            pitch: -0.4,
            distance: 7.2,
            orthographic: false,
        };
        for aspect in [4. / 3., 16. / 9.] {
            let matrices = state.matrices(aspect).unwrap();
            let view = fixed_shot(state, matrices, aspect).unwrap();
            assert_eq!(
                view.anchor,
                PlayerAnchor::Fixed {
                    position: state.target
                }
            );
            assert_eq!(view.vertical_fov_degrees, 45.);
            assert!(fixed_shot(state, matrices, aspect + 0.1).is_err());
            let orthographic = rot_render::CameraState {
                orthographic: true,
                ..state
            };
            assert_eq!(
                fixed_shot(orthographic, orthographic.matrices(aspect).unwrap(), aspect),
                Err(Text::CameraCapturePerspective.plain())
            );
            let overhead = rot_render::CameraState {
                pitch: 88.9_f32.to_radians(),
                ..state
            };
            assert_eq!(
                fixed_shot(overhead, overhead.matrices(aspect).unwrap(), aspect),
                Err(Text::CameraCaptureBounds.plain())
            );
        }
    }
}
