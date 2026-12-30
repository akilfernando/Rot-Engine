//! The material editor's preview: the material being edited on a sphere,
//! cube or plane, drawn by the renderer in its own view slot. The slot is
//! claimed only while the editor draws it, so a closed editor costs
//! nothing.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_render::material_preview::{material_preview, PreviewShape};
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::{OpaqueMaterial, SceneDrawFrame};

#[derive(Default)]
pub(in crate::scene_editor) struct Preview {
    navigation: rot_render::NavigationOptions,
    shape: PreviewShape,
    /// The last material drawn, its shape and its scene.
    built: Option<(
        OpaqueMaterial,
        PreviewShape,
        SceneDrawFrame,
        TransformCameraPose,
    )>,
}

impl Preview {
    /// The scene for `material`, rebuilt only when it or the shape changed.
    fn scene(
        &mut self,
        material: &OpaqueMaterial,
    ) -> Option<(&SceneDrawFrame, TransformCameraPose)> {
        let current = self
            .built
            .as_ref()
            .is_some_and(|(built, shape, ..)| built == material && *shape == self.shape);
        if !current {
            // A draft mid-edit may not be valid yet; keep the last good image.
            if let Ok((frame, pose)) = material_preview(material, self.shape) {
                self.built = Some((material.clone(), self.shape, frame, pose));
                self.navigation.view_content_epoch += 1;
            }
        }
        self.built
            .as_ref()
            .map(|(_, _, frame, pose)| (frame, *pose))
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn shape(&self) -> PreviewShape {
        self.shape
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn drawn(&self) -> Option<&OpaqueMaterial> {
        self.built.as_ref().map(|(material, ..)| material)
    }
}

fn shape_label(shape: PreviewShape) -> &'static str {
    match shape {
        PreviewShape::Sphere => Text::ComponentSphere.plain(),
        PreviewShape::Cube => Text::LabelCreateCube.plain(),
        PreviewShape::Plane => Text::LabelCreatePlane.plain(),
    }
}

impl ComponentWorkspace {
    /// Draw `material` in the preview, with the shape choice under it.
    pub(super) fn material_preview(&mut self, ui: &mut egui::Ui, material: &OpaqueMaterial) {
        // In its own scope, so the widgets it adds only while visible do
        // not shift the automatic IDs of the form below it.
        ui.push_id("material_preview", |ui| {
            self.draw_material_preview(ui, material)
        });
    }

    fn draw_material_preview(&mut self, ui: &mut egui::Ui, material: &OpaqueMaterial) {
        let width = ui.available_width().min(240.0);
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        let preview = &mut self.material_preview;
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(width, width * 0.75), egui::Sense::empty());
        ui.horizontal(|ui| {
            for shape in PreviewShape::ALL {
                if ui
                    .selectable_label(preview.shape == shape, shape_label(shape))
                    .clicked()
                {
                    preview.shape = shape;
                }
            }
        });
        if !ui.is_rect_visible(rect) {
            return;
        }
        // Shader and graph materials move only with Animate Materials on.
        let animated = material.surface_shader.is_some() || material.material_graph.is_some();
        preview.navigation.shader_time = self
            .view
            .animate_materials
            .filter(|_| animated)
            .map(|since| since.elapsed().as_secs_f32());
        if preview.navigation.shader_time.is_some() {
            ui.ctx().request_repaint();
        }
        let Some((mut frame, pose)) = preview
            .scene(material)
            .map(|(frame, pose)| (frame.clone(), pose))
        else {
            return;
        };
        frame.set_shader_values(self.shader_values.shown());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("material_preview")
                .max_rect(rect),
        );
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        let navigation = &mut preview.navigation;
        navigation.view_key = rot_render::ViewKey::MaterialPreview;
        navigation.enabled = false;
        navigation.show_controls = false;
        navigation.player_view = true;
        let mut surface = rot_render::allocate_viewport(&mut child, frame.scene(), &[], navigation);
        surface.input_owned = true;
        surface.set_transform_camera(Some(pose));
        rot_render::render_viewport_draw_frame(
            &mut child,
            &frame,
            &[],
            &self.meshes,
            &self.textures,
            navigation,
            surface,
        );
        self.live_views.push(rot_render::ViewKey::MaterialPreview);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Intent, Request};
    use super::*;
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, ComponentSession, Geometry,
    };

    #[test]
    fn the_preview_follows_the_draft_and_claims_its_view_only_while_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "previewed".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(Some(owner));
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace| {
            editor.live_views.clear();
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 680.),
                    )),
                    ..Default::default()
                },
                |ui| editor.show_material_draft(ui.ctx()),
            )
            .textures_delta
            .clear();
        };
        // Closed: nothing is built and the view slot is not claimed.
        frame(&mut editor);
        assert!(editor.material_preview.drawn().is_none());
        assert!(!editor
            .live_views
            .contains(&rot_render::ViewKey::MaterialPreview));

        editor.begin_material(Request {
            component: "previewed".into(),
            intent: Intent::Create,
        });
        // A modal's first frame only measures it.
        frame(&mut editor);
        frame(&mut editor);
        let draft = editor.material_draft.as_ref().unwrap().value.clone();
        assert_eq!(editor.material_preview.drawn(), Some(&draft));
        assert_eq!(editor.material_preview.shape(), PreviewShape::Sphere);
        assert!(editor
            .live_views
            .contains(&rot_render::ViewKey::MaterialPreview));

        editor.material_draft.as_mut().unwrap().value.tint = [0.9, 0.2, 0.1];
        frame(&mut editor);
        assert_eq!(
            editor
                .material_preview
                .drawn()
                .map(|material| material.tint),
            Some([0.9, 0.2, 0.1])
        );

        editor.material_draft = None;
        frame(&mut editor);
        assert!(!editor
            .live_views
            .contains(&rot_render::ViewKey::MaterialPreview));
    }
}
