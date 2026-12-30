//! Resolve a visible, paused Game capture without redirecting Play input.
//! The caller has already checked the capture owner, lifetime and view stamp.
use super::{fail, runtime_identity, CaptureResult, ComponentWorkspace, Frame, View};
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

impl ComponentWorkspace {
    pub(super) fn game_pick_frame(&self, view: View) -> Result<&Frame, &'static str> {
        const UNSUPPORTED: &str = "player_view_grounding_unsupported";
        if !view.player_view
            || view.runtime_frame.is_none()
            || self.runtime.simulating()
            || !self.runtime.in_play_mode()
            || self.runtime.is_playing()
            || self.runtime.play_transition_pending()
            || self.prefab_stage.is_some()
        {
            return Err(UNSUPPORTED);
        }
        let frame = self.live_inspector_frame().ok_or("stale_capture")?;
        if view.runtime_stale
            || runtime_identity(Some(frame)) != view.runtime_frame
            || frame.key.authored_revision != self.session.revision()
        {
            return Err("stale_capture");
        }
        let draw = frame.draw_frame.as_ref().ok_or(UNSUPPORTED)?;
        let scene = frame.component_scene.as_ref().ok_or(UNSUPPORTED)?;
        // Never borrow identity across a scene visit or through a composite view.
        // A world ray cannot tell whether a Canvas, HUD or fade obscures it.
        if frame.scene_visit.is_some()
            || scene.id != self.session.scene().id
            || view.transform_camera.is_none()
            || draw.has_screen_camera_outputs()
            || draw.ui().is_some()
            || draw.ui_world().is_some()
            || draw.screen_fade().is_some_and(|rgba| rgba[3] > 0.0)
            || frame.authoring.hud.enabled && frame.authoring.hud.elements().next().is_some()
            || draw
                .hierarchy()
                .is_none_or(|h| !h.camera_culling().is_empty())
        {
            return Err(UNSUPPORTED);
        }
        Ok(frame)
    }

    pub(super) fn pick_game_capture(
        &self,
        view: View,
        position: egui::Pos2,
        mut image: Value,
    ) -> CaptureResult {
        let frame = self.game_pick_frame(view).map_err(fail)?;
        if !view
            .player_content
            .is_some_and(|rect| rect.contains(position))
            || !view.viewport_rect.contains(position)
        {
            return Err(fail("invalid_geometry"));
        }
        let draw = frame.draw_frame.as_ref().expect("checked Game frame");
        let hit = rot_render::component_preview::unique_surface_at_in_frame(
            draw,
            &self.meshes,
            view.matrices,
            view.viewport_rect,
            position,
        )
        .ok_or_else(|| fail("no_unique_game_surface"))?;
        let id = &hit.object_id;
        if self.other_scene_file(id).is_some() {
            return Err(fail("runtime_target_unavailable"));
        }
        let live = frame
            .component_scene
            .as_deref()
            .expect("checked Game frame");
        let component = authored_renderer(self.session.scene(), live, draw, id).map_err(fail)?;
        image
            .as_object_mut()
            .expect("thumbnail object")
            .remove("image_base64");
        image["status"] = json!("hit");
        image["domain"] = json!("game_geometry");
        image["object_id"] = json!(id);
        image["component_id"] = json!(component);
        image["world_point"] = json!(hit.surface.position);
        image["world_normal"] = json!(hit.surface.normal);
        Ok(image)
    }
}

// Draw rows identify an owner, not a slot. Only a single matching renderer
// on the original child is actionable. Runtime spawns reserve authored IDs.
fn authored_renderer<'a>(
    authored: &'a ComponentScene,
    live: &ComponentScene,
    draw: &rot_scene::SceneDrawFrame,
    id: &str,
) -> Result<&'a str, &'static str> {
    const MISSING: &str = "runtime_target_unavailable";
    const AMBIGUOUS: &str = "ambiguous_game_renderer";
    let mut rows = draw.scene().objects.iter().filter(|row| row.id == id);
    let row = rows.next().ok_or(MISSING)?;
    if rows.next().is_some() {
        return Err(AMBIGUOUS);
    }
    if row.material.as_ref().is_some_and(|key| {
        draw.scene()
            .materials
            .get(key)
            .is_none_or(|m| !m.alpha_mode.is_opaque() || m.opacity < 1.0)
    }) || row.color[3] < 1.0
    {
        return Err("unsupported_game_surface");
    }
    fn renderer<'a>(scene: &'a ComponentScene, id: &str) -> Result<&'a str, &'static str> {
        let object = scene.objects.iter().find(|o| o.id == id).ok_or(MISSING)?;
        let mut meshes = object
            .components
            .iter()
            .filter(|c| c.enabled && matches!(c.kind, Component::MeshRenderer { .. }));
        let component = meshes.next().ok_or(MISSING)?;
        if meshes.next().is_some() {
            return Err(AMBIGUOUS);
        }
        Ok(&component.id)
    }
    let component = renderer(authored, id)?;
    if renderer(live, id)? != component {
        return Err(MISSING);
    }
    Ok(component)
}

#[cfg(test)]
#[path = "component_game_pick_tests.rs"]
mod tests;
