//! Path Meshes in the Scene view: laying them on the project's terrains, and
//! the mesh made for one.
use super::ComponentWorkspace;
use rot_assets::Mesh;
use std::sync::Arc;

impl ComponentWorkspace {
    /// Lay Path Meshes with Follow Ground on the terrains as they are now.
    pub(super) fn ground_preview(&mut self) {
        let scene = self.open_scenes.projected(self.session.scene());
        if let Ok(preview) = &mut self.preview {
            // Only a missing parent fails here, and the preview has refused
            // such a scene already.
            let _ = preview.set_ground(scene, &self.meshes);
        }
    }

    /// The mesh made for a Path Mesh, on the Mesh Renderer that draws it.
    pub(super) fn drawn_path_mesh(&self, object: usize, renderer: &str) -> Option<Arc<Mesh>> {
        let components = &self.session.scene().objects.get(object)?.components;
        rot_scene::path_mesh::drawn_by(components).filter(|(id, _)| *id == renderer)?;
        let made = self.preview.as_ref().ok()?.path_mesh(object)?;
        Some(Arc::clone(&made.mesh))
    }
}
