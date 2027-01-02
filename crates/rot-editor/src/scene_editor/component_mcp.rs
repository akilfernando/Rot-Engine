//! Guarded v23 commands dispatched only under the existing Host request lease.
use super::{ComponentWorkspace, HierarchyDestination, RUNTIME_GENERATION};
use crate::behavior_ui::{transform_camera_observation, RuntimeSource};
use crate::scene_editor::{asset_inspection, component_animation, runtime_commands};
use crate::strings::Text;
use rot_scene::component_scene::{
    Component, ComponentInstance, Geometry, ObjectNode, PrefabFields, PrefabProperty, PrefabSource,
    ScriptSourceKind,
};
use rot_scene::physics_settings::{PhysicsSettings, LAYER_COUNT};
use rot_scene::{Primitive, SceneError, Transform, TransformRequest};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

#[path = "component_timeline_mcp.rs"]
mod timeline_mcp;

#[path = "component_nav_path_mcp.rs"]
mod nav_path_mcp;

fn history_edit_label(op: &str) -> Text {
    match op {
        "scene_transform" | "scene_transform_many" | "scene_copy_local_transform" => {
            Text::ComponentTransform
        }
        "scene_create" => Text::HistoryCreateObject,
        "scene_group_create" => Text::LabelGroupSelection,
        "scene_delete" | "scene_delete_many" => Text::MaterialDelete,
        "scene_duplicate" => Text::LabelDuplicate,
        "scene_rename" => Text::AssetRename,
        "scene_reparent" => Text::HistoryReparent,
        "scene_folder_edit" => Text::HistoryMoveToFolder,
        "scene_components_edit" => Text::ComponentMenu,
        "scene_mesh" | "scene_primitive" => Text::ComponentGeometry,
        "scene_display_set" => Text::SceneDisplay,
        "project_localization_edit" => Text::LocalizationPage,
        "project_animation_clip_edit" => Text::AnimationClip,
        "project_material_function_edit" => Text::MaterialFunctionEdit,
        "project_physics_material_edit" => Text::PhysicsMaterialEdit,
        "project_sprite_atlas_edit" => Text::SpriteAtlasEdit,
        "sprite_rig_edit" => Text::Rig2dEdited,
        "project_sorting_layers_set" => Text::SortingLayers,
        "project_game_variables_set" => Text::GameVariablesPage,
        "project_shader_values_set" => Text::ShaderValuesPage,
        "scene_material_set" | "scene_material_assign" | "scene_material_copy" => {
            Text::ComponentMaterial
        }
        "scene_prefab" => Text::Prefab,
        "hud_settings_set" | "hud_panel_set" | "hud_label_set" | "hud_label_move"
        | "hud_panel_move" => Text::HistoryGameHud,
        _ => Text::HistoryEdit,
    }
}

impl ComponentWorkspace {
    #[cfg(test)]
    pub(in crate::scene_editor) fn ai_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Value {
        self.ai_command_from_app(token, op, args, None)
    }

    pub(in crate::scene_editor) fn ai_command_from_app(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
        app: Option<String>,
    ) -> Value {
        let previous = self.session.revision();
        let epoch = self.document_epoch;
        let host_revision = self.host_session().revision();
        let result = self.route_ai_command(token, op, args);
        if result.is_ok() {
            if op == "scene_prefab"
                && matches!(args["action"].as_str(), Some("save_stage" | "close"))
            {
                if host_revision != self.host_session().revision() {
                    self.note_host_prefab_save_ai(host_revision, app);
                }
            } else if epoch == self.document_epoch {
                self.note_ai_edit(previous, history_edit_label(op), app);
            }
        }
        self.ai_response(token, result)
    }

    /// Run one operation without marking it as an AI edit. Editor scripts
    /// share this routing.
    pub(super) fn route_ai_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, (String, String)> {
        if self.prefab_stage.is_some()
            && matches!(
                op,
                "scene_player_view_set"
                    | "scene_display_set"
                    | "play_check_start"
                    | "play_check_cancel"
                    | "behavior_runtime_reset"
                    | "behavior_runtime_play"
                    | "behavior_runtime_pause"
                    | "behavior_runtime_step"
                    | "behavior_runtime_stop"
                    | "hud_activate"
                    | "hud_settings_set"
                    | "hud_panel_set"
                    | "hud_label_set"
                    | "hud_label_move"
                    | "hud_panel_move"
                    | "behavior_action_set"
                    | "behavior_action_remove"
                    | "project_audio_edit"
                    | "project_player_edit"
                    | "project_localization_edit"
                    | "project_sorting_layers_set"
                    | "project_game_variables_set"
                    | "project_shader_values_set"
                    | "project_material_function_create"
                    | "project_material_function_edit"
                    | "project_physics_material_create"
                    | "project_physics_material_edit"
                    | "project_sprite_atlas_create"
                    | "project_sprite_atlas_edit"
                    | "sprite_rig_edit"
            )
        {
            if args["expected_session_token"].as_str() != Some(token) {
                return Err((
                    "stale_session".into(),
                    "Inspect the open document again.".into(),
                ));
            }
            if decimal(&args["expected_revision"]) != Some(self.session.revision()) {
                return Err((
                    "stale_revision".into(),
                    "Inspect the current revision again.".into(),
                ));
            }
            return Err((
                "prefab_stage_active".into(),
                Text::PrefabFinishStage.plain().into(),
            ));
        }
        if matches!(
            op,
            "script_debugger_inspect" | "script_debugger_breakpoint" | "script_debugger_resume"
        ) {
            self.ai_debugger(token, op, args)
        } else if super::component_animation_clip_mcp::supported(op) {
            self.animation_clip_command(token, op, args)
        } else if super::component_timeline_file::supported(op) {
            self.timeline_file_command(token, op, args)
        } else if super::component_material::material_function_files::mcp::supported(op) {
            self.material_function_command(token, op, args)
        } else if super::physics_material_files::mcp::supported(op) {
            self.physics_material_command(token, op, args)
        } else if super::sprite_atlas_files::mcp::supported(op) {
            self.sprite_atlas_command(token, op, args)
        } else if super::rig2d_files::mcp::supported(op) {
            self.sprite_rig_command(token, op, args)
        } else if matches!(
            op,
            "behavior_runtime_inspect"
                | "behavior_runtime_audio_inspect"
                | "hud_activate"
                | "behavior_runtime_state"
                | "behavior_runtime_variables"
                | "behavior_runtime_reset"
                | "behavior_runtime_play"
                | "behavior_runtime_pause"
                | "behavior_runtime_step"
                | "behavior_runtime_stop"
        ) {
            self.execute_ai_runtime(token, op, args)
        } else if matches!(
            op,
            "hud_inspect"
                | "hud_panel_inspect"
                | "hud_settings_set"
                | "hud_panel_set"
                | "hud_label_set"
                | "hud_label_move"
                | "hud_panel_move"
        ) {
            self.game_hud_command(token, op, args)
        } else if matches!(
            op,
            "play_check_inspect" | "play_check_start" | "play_check_cancel"
        ) {
            self.component_play_check_command(token, op, args)
        } else if op == "scene_display_set" {
            self.display_command(token, args)
        } else if matches!(
            op,
            "material_inspect"
                | "scene_material_set"
                | "scene_material_assign"
                | "scene_material_copy"
        ) {
            self.material_command(token, op, args)
        } else {
            self.execute_ai_command(token, op, args)
                .map(|mut result| {
                    if op == "scene_inspect" {
                        result["document"] = self.active_document();
                    }
                    result
                })
                .map_err(|(code, message)| (code.to_owned(), message))
        }
    }

    pub(in crate::scene_editor) fn ai_response(
        &self,
        token: &str,
        result: Result<Value, (String, String)>,
    ) -> Value {
        let revision = self.session.revision().to_string();
        match result {
            Ok(mut payload) => {
                payload["session_token"] = json!(token);
                payload["revision"] = json!(revision);
                json!({"ok":true,"result":payload})
            }
            Err((code, message)) => {
                let mut error = json!({"code":code,"message":message,"session_token":token,"revision":revision});
                if matches!(
                    code.as_str(),
                    "shader_preparing" | "invalid_shader" | "shader_unavailable"
                ) {
                    error["changed"] = json!(false);
                }
                if code == "invalid_shader" {
                    if let Some((line, column)) =
                        super::component_display::shader_diagnostic_location(&message)
                    {
                        error["line"] = json!(line);
                        error["column"] = json!(column);
                    }
                }
                json!({"ok":false,"error":error})
            }
        }
    }

    fn execute_ai_runtime(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, (String, String)> {
        runtime_commands::validate_runtime_args(op, args)?;
        let fail = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        if op != "behavior_runtime_inspect" {
            if args["expected_session_token"].as_str() != Some(token) {
                return Err(fail("stale_session", "Inspect the open scene again."));
            }
            if decimal(&args["expected_revision"]) != Some(self.session.revision()) {
                return Err(fail(
                    "stale_revision",
                    "Inspect the current revision again.",
                ));
            }
            if self.assets_loading()
                && matches!(
                    op,
                    "behavior_runtime_reset" | "behavior_runtime_play" | "behavior_runtime_step"
                )
            {
                return Err(fail(
                    "assets_loading",
                    "Wait for the project assets to load.",
                ));
            }
            if !matches!(op, "behavior_runtime_stop" | "behavior_runtime_state")
                && (self.ai_transition_pending() || self.authored_edit_pending())
            {
                return Err(fail(
                    "drafts_pending",
                    "Finish the pending editor change first.",
                ));
            }
        }
        if matches!(
            op,
            "behavior_runtime_reset" | "behavior_runtime_play" | "behavior_runtime_step"
        ) {
            self.sound_audition.stop();
            self.music_composer.stop();
        }
        if op == "behavior_runtime_reset" {
            let parts = self.open_scenes.play_parts();
            self.runtime.set_open_parts(parts);
        }
        self.observe_runtime();
        let value = self
            .runtime
            .runtime_api_for_source(
                op,
                args,
                RuntimeSource::Components(
                    &self.session,
                    self.startup_project
                        .as_ref()
                        .ok()
                        .map(|project| (project, self.path.as_path())),
                    &self.input_action_map,
                ),
                RUNTIME_GENERATION,
                self.assets.as_ref(),
            )
            .map_err(runtime_commands::runtime_failure)?;
        if matches!(
            op,
            "behavior_runtime_reset" | "behavior_runtime_play" | "behavior_runtime_step"
        ) {
            self.clear_animation_preview();
        }
        let mut value = value;
        if op == "behavior_runtime_inspect" {
            self.sync_runtime_rows();
            self.report_runtime_objects(&mut value, args);
        }
        if serde_json::to_vec(&value).map_or(true, |bytes| bytes.len() > 60000) {
            return Err(fail("output_limit", "The runtime response is too large."));
        }
        Ok(value)
    }

    fn execute_ai_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, (&'static str, String)> {
        let invalid = || ("invalid_arguments", "Check the tool arguments.".into());
        let map = args.as_object().ok_or_else(invalid)?;
        let revision = self.session.revision();
        if op == "scene_timeline_shot_inspect" {
            return timeline_mcp::inspect(
                self.session.scene(),
                &self.timeline_sequences,
                token,
                revision,
                args,
            );
        }
        if op == "editor_profiler_inspect" {
            // `memory_rows` asks for the latest memory snapshot's largest rows.
            let rows = match map.get("memory_rows") {
                None => Some(0),
                Some(value) => value.as_u64().filter(|rows| (1..=100).contains(rows)),
            };
            return rows
                .filter(|_| map.keys().all(|key| key == "memory_rows"))
                .map(|rows| self.profiler.inspect(rows as usize))
                .ok_or_else(invalid);
        }
        if op == nav_path_mcp::NAME {
            let meshes = std::sync::Arc::new(self.meshes.clone());
            return nav_path_mcp::path(self.session.scene(), &meshes, token, revision, args);
        }
        if op == "behavior_inspect" {
            if args["kind"].as_str() != Some("actions") {
                return Err((
                    "unsupported_operation",
                    "Use behavior_inspect with kind actions for v23 Input Actions.".into(),
                ));
            }
            if map
                .keys()
                .any(|key| !matches!(key.as_str(), "kind" | "offset"))
            {
                return Err(invalid());
            }
            let offset = args
                .get("offset")
                .map_or(Some(0), decimal)
                .and_then(|offset| usize::try_from(offset).ok())
                .ok_or_else(invalid)?;
            let actions = &self.input_action_map;
            let items: Vec<_> = actions
                .iter()
                .skip(offset)
                .take(16)
                .map(|(id, definition)| {
                    crate::input_ui::with_binding_warnings(
                        json!({"id":id,"definition":definition}),
                        Some(definition),
                    )
                })
                .collect();
            let end = offset.saturating_add(items.len());
            return Ok(json!({
                "page":rot_scene::AuthoringPage {
                    items, total: actions.len(), next_offset: (end < actions.len()).then_some(end),
                },
                "guidance": {
                    "action_limit": rot_scene::input::MAX_ACTIONS,
                    "keys_per_action": rot_scene::input::MAX_KEYS_PER_ACTION,
                    "keys": "Use lowercase letters, 0–9, arrow_up, arrow_down, arrow_left, arrow_right, space, enter, navigation keys, f1–f12, left_shift, right_shift, left_ctrl, right_ctrl, left_alt, or right_alt. Escape and Tab are reserved. F11 toggles fullscreen in the Linux player.",
                    "mouse_buttons": ["left", "right", "middle"],
                    "mouse_axes": ["x", "y", "scroll"],
                    "gamepad_buttons": rot_scene::input::GamepadButton::ALL,
                    "gamepad_axes": rot_scene::input::GamepadAxis::ALL,
                    "gamepad_dead_zone": self.runtime.input_settings().gamepad_dead_zone,
                    "gamepad_labels": self.runtime.input_settings().gamepad_labels,
                    "touch_as_mouse": self.runtime.input_settings().touch_as_mouse,
                    "file_lua_api": 2,
                },
            }));
        }
        if op == "player_view_inspect" {
            if !map.is_empty() {
                return Err(invalid());
            }
            return Ok(self.inspect_gameplay_camera());
        }
        if op == "project_audio_inspect" {
            if map
                .keys()
                .any(|key| key != "bus_offset" && key != "snapshot_offset")
            {
                return Err(invalid());
            }
            let offset = |key| {
                map.get(key)
                    .map(|value| {
                        decimal(value)
                            .and_then(|value| usize::try_from(value).ok())
                            .ok_or_else(invalid)
                    })
                    .transpose()
            };
            return self
                .inspect_project_audio_from([offset("bus_offset")?, offset("snapshot_offset")?])?
                .ok_or_else(invalid);
        }
        if op == "project_localization_inspect" {
            return self.inspect_project_localization(args);
        }
        if op == "scene_inspect" {
            if let Some(shader) = map.get("screen_color") {
                if map.len() != 1 || shader != true {
                    return Err(invalid());
                }
                return Ok(json!({"screen_color":self.session.scene().screen_color}));
            }
            if map.contains_key("search") {
                return self.inspect_hierarchy_search(token, args);
            }
            if map.keys().any(|key| key != "offset") {
                return Err(invalid());
            }
            let offset = args
                .get("offset")
                .map_or(Some(0), decimal)
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(invalid)?;
            let physics = self.observed_physics_settings();
            let scene = self.session.scene();
            let linked: HashMap<_, _> = scene
                .prefabs
                .iter()
                .flat_map(|(root, instance)| {
                    instance.parts.values().map(move |part| {
                        let mut changed = super::prefab_marks::override_count(part);
                        if &part.object == root {
                            changed +=
                                instance.added_objects.len() + instance.removed_objects.len();
                        }
                        (part.object.as_str(), (root, changed))
                    })
                })
                .collect();
            let added: HashMap<&str, &String> = scene
                .prefabs
                .iter()
                .flat_map(|(root, link)| link.added_objects.iter().map(move |id| (&**id, root)))
                .collect();
            let objects = scene.objects.get(offset..).ok_or_else(invalid)?;
            let page: Vec<_> = objects
                .iter()
                .take(16)
                .map(|object| {
                    let mut result = json!({
                        "id":object.id, "name":object.name, "enabled":object.enabled,
                        "parent_id":object.parent, "transform":object.transform,
                        "layer":physics.as_ref().ok().and_then(|settings| effective_layer_name(settings, object)),
                        "component_count":object.components.len(),
                    });
                    if !object.tags.is_empty() {
                        result["tags"] = json!(object.tags);
                    }
                    if let Some(folder) = scene.folders.folder_of(&object.id) {
                        result["folder_id"] = json!(folder);
                    }
                    if let Some(root) = added.get(object.id.as_str()) {
                        result["prefab_added_to"] = json!(root);
                    }
                    if let Some((root, changed)) = linked.get(object.id.as_str()) {
                        result["prefab_root_id"] = json!(root);
                        if *changed > 0 {
                            result["prefab_overrides"] = json!(changed);
                        }
                    }
                    result
                })
                .collect();
            let mut result = json!({
                "scene_id":scene.id, "objects":page, "object_count":scene.objects.len(),
                "next_offset": (objects.len() > page.len()).then(|| (offset + page.len()).to_string()),
                "stored_coordinate_space":"local", "loaded_format_version":23,
                "transform_conventions": (offset == 0).then(|| json!({
                    "handedness":"right-handed",
                    "up":"+Y",
                    "translation_units":"scene units",
                    "rotation":"[x, y, z] Euler radians about fixed X, then Y, then Z axes, in the parent's space",
                    "composition":"world = parent_world * translation * Rz * Ry * Rx * scale",
                    "example":"For a pitched roof on a turned house, rotate the parent about Y and tilt the roof child about its local X. Do not add the parent's heading to the roof rotation."
                })),
                "dirty":self.session.is_dirty(), "drafts_pending":self.authored_edit_pending(),
            });
            if offset == 0 && !scene.folders.list.is_empty() {
                result["folders"] = super::component_folders_mcp::list(&scene.folders);
                result["folder_count"] = json!(scene.folders.list.len());
            }
            if offset == 0 && !self.open_scenes.is_empty() {
                result["open_scenes"] = self.open_scenes.status();
            }
            if offset == 0 {
                result["project_startup"] = self.startup_context();
                result["project_audio"] = self.inspect_project_audio();
                result["project_player"] = self.inspect_project_player();
                result["project_game_variables"] = self.inspect_game_variables();
                result["project_shader_values"] = self.inspect_shader_values();
                result["project_physics"] = match physics {
                    Ok(settings) => {
                        let layer_names: [_; LAYER_COUNT] =
                            std::array::from_fn(|index| settings.name(index as u8));
                        let collision_masks: [_; LAYER_COUNT] =
                            std::array::from_fn(|index| settings.mask(index as u8));
                        json!({"layer_names":layer_names,"collision_masks":collision_masks,
                            "sorting_layers":settings.sorting_layers().layers()})
                    }
                    Err((_, message)) => json!({"error":message}),
                };
                result["display"] = json!(scene.display);
                result["background"] = json!(scene.background);
                result["sky"] = json!(scene.sky);
                if self.light_budget_exceeded() {
                    result["lighting_warning"] = json!(Text::ViewportLightLimitDetail.plain());
                }
                let active = self
                    .selected_index
                    .and_then(|index| scene.objects.get(index))
                    .map(|object| object.id.as_str())
                    .or_else(|| {
                        self.selection_anchor
                            .as_deref()
                            .filter(|id| self.selection.contains(*id))
                    });
                // Include the active object first; order of other selected IDs is unspecified.
                let mut selected_ids: Vec<_> = active.into_iter().collect();
                if self.selection.len() > selected_ids.len() {
                    selected_ids.extend(
                        self.selection
                            .iter()
                            .map(String::as_str)
                            .filter(|id| Some(*id) != active)
                            .take(16 - selected_ids.len()),
                    );
                }
                result["project_name"] = json!(self
                    .path
                    .parent()
                    .and_then(std::path::Path::file_name)
                    .map(|name| name.to_string_lossy()));
                result["scene_name"] = json!(scene.id);
                result["active_object_id"] = json!(active);
                result["selected_count"] = json!(self.selection.len());
                result["selected_object_ids"] = json!(selected_ids);
                result["assembly_guidance"] = json!("For repeated structures, viewport_frame and viewport_screenshot can help check a silhouette or a join from a useful angle. scene_prefab makes linked copies when they should inherit later edits.");
                result["primitive_guidance"] = json!("triangular_prism is 1 unit per axis (local bounds -0.5 to 0.5), with a bounding-box center pivot, +Y up, and its ridge along local Z. cylinder is 2 units tall along +Y with diameter 1 and a centered pivot. plane is 10×10 in local XZ at y=0, with a centered pivot and a +Y front face. With parent_id, the transform is parent-local. A unit-scale upright cylinder at translation [0,1,0] rests on the parent’s local y=0 plane. scene_components_inspect gives the exact authored fields for one object.");
                result["local_transform_guidance"] = json!("Use rot_tools scene_copy_local_transform with an exact source_object_id, destination object_ids and channels. Values are relative to each object’s own parent.");
                result["spot_light_guidance"] = json!("Light kind spot uses local -Z, rotated by its owner's authored rotation chain. Range is in world units; inner_degrees and outer_degrees are half-angles, 0 <= inner < outer <= 90.");
                result["camera_guidance"] = json!("A v23 Transform camera uses its owner's world position and authored rotation; local -Z is forward and +Y is up. Parent scale affects position. Orthographic vertical_size is the full world-space frame height.");
            }
            return Ok(result);
        }
        if op == "scene_components_inspect" {
            return self.inspect_components(args);
        }
        if op == "asset_inspect" {
            if map.contains_key("usage_asset_id") {
                return self.inspect_asset_uses(token, args);
            }
            return self.inspect_assets(args);
        }
        if op == "asset_entry_inspect" {
            let invalid_entry = || {
                (
                    "invalid_arguments",
                    "Supply one exact asset_id with optional kind material, model or model_clip."
                        .into(),
                )
            };
            let kind = match map.get("kind") {
                None => None,
                Some(value) if value == "material" => Some("material"),
                Some(value) if value == "model" => Some("model"),
                Some(value) if value == "model_clip" => Some("model_clip"),
                _ => return Err(invalid_entry()),
            };
            let id = args["asset_id"]
                .as_str()
                .filter(|id| {
                    map.len() == 1 + usize::from(kind.is_some())
                        && rot_scene::validate_id(id).is_ok()
                })
                .ok_or_else(invalid_entry)?;
            return self.inspect_asset_entry(id, kind);
        }
        #[cfg(any(target_os = "linux", windows))]
        if op == "creation_export_inspect" {
            if !map.is_empty() {
                return Err(invalid());
            }
            let result =
                json!({"build":self.build.inspect(), "project_startup": self.startup_context()});
            #[cfg(any(target_os = "linux", windows))]
            let result = {
                let mut result = result;
                result["request_readiness"] = self.build_request_readiness();
                result
            };
            return Ok(result);
        }
        let creation = matches!(op, "scene_create" | "scene_group_create");
        let prefab_fields: &[&str] = match args["action"].as_str() {
            Some("open") => &["asset_id", "object_id"],
            Some("variant") => &["asset_id", "name"],
            Some("close") => &["disposition"],
            Some("save") => &["object_id", "source"],
            Some("place") => &["asset_id", "object_id", "parent_id", "transform"],
            Some("unpack") => &["object_id", "asset_id", "expected_source_hash"],
            Some("change") => &["object_ids", "asset_id", "preview"],
            Some("apply") if map.contains_key("prefab_id") => &[
                "object_id",
                "property",
                "component_id",
                "field",
                "script_property",
                "removed_id",
                "prefab_id",
            ],
            Some("revert") if args["property"] == "removed_object" => {
                &["object_id", "property", "removed_id"]
            }
            Some("apply" | "revert") if args["property"] == "material" => &[
                "object_id",
                "property",
                "component_id",
                "expected_source_hash",
            ],
            Some("apply" | "revert") => &["object_id", "property", "component_id"],
            _ => &[],
        };
        let expected_len = match op {
            "scene_model_place" if map.contains_key("name") => 5,
            "scene_model_place" => 4,
            "scene_prefab" => {
                3 + prefab_fields
                    .iter()
                    .filter(|key| map.contains_key(**key))
                    .count()
            }
            "scene_player_view_set" => {
                2 + usize::from(map.contains_key("player_view"))
                    + usize::from(map.contains_key("component_id"))
                    + usize::from(map.contains_key("from_scene_view_revision"))
            }
            "scene_mesh" => 5,
            "scene_create" | "scene_group_create" => {
                let optional = ["parent_id", "transform", "primitive", "member_ids"];
                4 + optional
                    .iter()
                    .filter(|key| map.contains_key(**key))
                    .count()
            }
            "scene_transform" | "scene_rename" | "scene_reparent" | "scene_primitive" => 4,
            "scene_copy_local_transform" => 5,
            "scene_transform_many" | "scene_delete" | "scene_delete_many" | "scene_duplicate" => 3,
            "scene_components_edit" | "scene_place_on_ground" => {
                3 + usize::from(map.contains_key("expected_asset_revision"))
            }
            "scene_animation_set" => {
                3 + [
                    "expected_asset_revision",
                    "clip_id",
                    "looping",
                    "remove",
                    "component_id",
                    "preview_seconds",
                    "preview_key",
                    "start_playback",
                    "playback_speed",
                ]
                .iter()
                .filter(|key| map.contains_key(**key))
                .count()
            }
            "scene_undo" | "scene_redo" => 2,
            // Each action has fields of its own, checked with them.
            "scene_folder_edit" => map.len(),
            "project_audio_edit" | "project_player_edit" | "project_localization_edit" => 4,
            "project_sorting_layers_set"
            | "project_game_variables_set"
            | "project_shader_values_set" => 3,
            "project_lua_completion_write" => 2,
            "behavior_action" | "behavior_action_remove" => 3,
            "behavior_action_set" => 4,
            _ => {
                return Err((
                    "unsupported_operation",
                    "This tool is unavailable for v23 scenes.".into(),
                ))
            }
        };
        if map.len() != expected_len || args["expected_session_token"].as_str().is_none() {
            return Err(invalid());
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(("stale_session", "Inspect the open scene again.".into()));
        }
        if decimal(&args["expected_revision"]).ok_or_else(invalid)? != revision {
            return Err((
                "stale_revision",
                "Inspect the current revision again.".into(),
            ));
        }
        if op == "behavior_action" {
            let id = args["action_id"]
                .as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .ok_or_else(invalid)?;
            let definition = self
                .input_action_map
                .get(id)
                .ok_or(("action_not_found", "This action no longer exists.".into()))?;
            return Ok(crate::input_ui::with_binding_warnings(
                json!({"action_id":id,"definition":definition}),
                Some(definition),
            ));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err((
                "drafts_pending",
                "Finish the pending editor change first.".into(),
            ));
        }

        if op == "project_audio_edit" {
            let expected = args["expected_audio_fingerprint"]
                .as_str()
                .ok_or_else(invalid)?;
            let edit = serde_json::from_value(args["edit"].clone()).map_err(|_| invalid())?;
            return self.edit_project_audio(expected, edit);
        }
        if op == "project_localization_edit" {
            let expected = args["expected_table_identity"]
                .as_str()
                .ok_or_else(invalid)?;
            let edit = serde_json::from_value(args["edit"].clone()).map_err(|_| invalid())?;
            return self.edit_project_localization(expected, edit);
        }
        if op == "project_sorting_layers_set" {
            return self.edit_sorting_layers(&args["layers"]);
        }
        if op == "project_game_variables_set" {
            return self.edit_game_variables(&args["variables"]);
        }
        if op == "project_shader_values_set" {
            return self.edit_shader_values(&args["values"]);
        }
        if op == super::lua_completion::OPERATION {
            return self.ai_lua_completion();
        }
        if op == "project_player_edit" {
            let expected = args["expected_player_fingerprint"]
                .as_str()
                .ok_or_else(invalid)?;
            let profile = serde_json::from_value(args["profile"].clone()).map_err(|_| invalid())?;
            return self.edit_project_player(expected, profile);
        }

        if matches!(op, "behavior_action_set" | "behavior_action_remove") {
            if !self.input_action_editable() {
                return Err(("play_active", Text::InputActionsStopPlay.plain().into()));
            }
            let id = args["action_id"]
                .as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .ok_or_else(invalid)?;
            let definition = (op == "behavior_action_set")
                .then(|| {
                    serde_json::from_value::<rot_scene::input::ActionDefinition>(
                        args["definition"].clone(),
                    )
                })
                .transpose()
                .map_err(|error| ("invalid_arguments", error.to_string()))?;
            if !self.input_actions_available() {
                return Err((
                    "project_unavailable",
                    Text::InputActionsNeedProject.plain().into(),
                ));
            }
            let next = self
                .set_input_action(revision, id, definition)
                .map_err(|error| ("invalid_arguments", error.to_string()))?;
            if next != revision {
                self.refresh();
            }
            return Ok(crate::input_ui::with_binding_warnings(
                json!({"action_id":id,"changed":next != revision,"revision":next.to_string(),
                    "dirty":self.session.is_dirty()}),
                self.input_action_map.get(id),
            ));
        }

        if op == "scene_components_edit" {
            if let Some(edits) = args["edits"].as_array() {
                if edits
                    .iter()
                    .any(|edit| edit["operation"] == "stamp_foliage")
                {
                    let [edit] = edits.as_slice() else {
                        return Err(invalid());
                    };
                    return self.stamp_foliage_from_mcp(
                        edit,
                        revision,
                        decimal(&args["expected_asset_revision"]),
                    );
                }
                if edits.iter().any(|edit| edit["operation"] == "paint_tiles") {
                    let [edit] = edits.as_slice() else {
                        return Err(invalid());
                    };
                    return self.paint_tiles_from_mcp(edit, revision);
                }
                if edits
                    .iter()
                    .any(|edit| edit["operation"] == "create_and_bind_box_sensor")
                {
                    let [edit] = edits.as_slice() else {
                        return Err((
                            "invalid_arguments",
                            "Create and bind a Box Sensor in its own component edit.".into(),
                        ));
                    };
                    let fields = edit.as_object().ok_or_else(invalid)?;
                    let id = |key| {
                        edit[key]
                            .as_str()
                            .filter(|value| rot_scene::validate_id(value).is_ok())
                            .ok_or_else(invalid)
                    };
                    let requested = fields
                        .get("sensor_object_id")
                        .map(|_| id("sensor_object_id"))
                        .transpose()?;
                    if fields.len() != 4 + usize::from(requested.is_some()) {
                        return Err(invalid());
                    }
                    let (owner, component, name) =
                        (id("object_id")?, id("component_id")?, id("property_name")?);
                    let sensor = self
                        .create_and_bind_box_sensor(revision, owner, component, name, requested)?;
                    return Ok(json!({
                        "object_id":owner,"component_id":component,"property_name":name,
                        "sensor_object_id":sensor.object_id,"sensor_component_id":sensor.component_id,
                        "changed":true,"dirty":self.session.is_dirty(),
                    }));
                }
                use super::component_collider_fit::FitKind;
                if let Some(kind) = edits
                    .iter()
                    .find_map(|edit| FitKind::from_operation(&edit["operation"]))
                {
                    let [edit] = edits.as_slice() else {
                        return Err((
                            "invalid_arguments",
                            match kind {
                                FitKind::Box => "Fit a Box Collider in its own component edit.",
                                FitKind::Sphere => Text::SphereFitSingleEdit.plain(),
                                FitKind::Capsule => Text::CapsuleFitSingleEdit.plain(),
                            }
                            .into(),
                        ));
                    };
                    let map = edit.as_object().ok_or_else(invalid)?;
                    let id = |key| {
                        edit[key]
                            .as_str()
                            .filter(|id| rot_scene::validate_id(id).is_ok())
                            .ok_or_else(invalid)
                    };
                    let renderer = map
                        .get("renderer_component_id")
                        .map(|_| id("renderer_component_id"))
                        .transpose()?;
                    if map.len() != 3 + usize::from(renderer.is_some()) {
                        return Err(invalid());
                    }
                    let object = id("object_id")?;
                    let component = id("component_id")?;
                    let asset_revision = args
                        .get("expected_asset_revision")
                        .map(|value| decimal(value).ok_or_else(invalid))
                        .transpose()?;
                    let fit = self.fit_collider_to_mesh(
                        kind,
                        revision,
                        asset_revision,
                        object,
                        component,
                        renderer,
                    )?;
                    return Ok(fit.response(object, component, self.session.is_dirty()));
                }
                if let Some(kind) = edits.iter().find_map(|edit| {
                    super::component_spot::AimKind::from_operation(&edit["operation"])
                }) {
                    let [edit] = edits.as_slice() else {
                        return Err((
                            "invalid_arguments",
                            format!("Aim a {} in its own component edit.", kind.name()),
                        ));
                    };
                    if edit.as_object().is_none_or(|entry| entry.len() != 4) {
                        return Err(invalid());
                    }
                    let id = |key| {
                        edit[key]
                            .as_str()
                            .filter(|id| rot_scene::validate_id(id).is_ok())
                            .ok_or_else(invalid)
                    };
                    let object = id("object_id")?;
                    let component = id("component_id")?;
                    let target = id("target_object_id")?;
                    let changed = self.aim_light(kind, revision, object, component, target)?;
                    return Ok(
                        json!({"object_id":object,"component_id":component,"target_object_id":target,
                        "changed":changed,"dirty":self.session.is_dirty()}),
                    );
                }
            }
        }

        if op == "scene_animation_set" {
            if map.contains_key("preview_seconds") || map.contains_key("preview_key") {
                return self.animation_preview_command(args);
            }
            if map.contains_key("component_id") {
                return Err(invalid());
            }
            return self.edit_animation(args, revision);
        }

        if op == "scene_player_view_set" {
            if self.runtime.in_play_mode() {
                return Err((
                    "play_active",
                    "Stop Play before editing the Game Camera.".into(),
                ));
            }
            if let Some(view_revision) = args.get("from_scene_view_revision") {
                if map.contains_key("player_view") || map.contains_key("component_id") {
                    return Err(invalid());
                }
                let next = self.capture_orthographic_camera(
                    revision,
                    decimal(view_revision).ok_or_else(invalid)?,
                )?;
                let mut payload = self.inspect_gameplay_camera();
                payload["changed"] = json!(next != revision);
                return Ok(payload);
            }
            let destination = match args.get("component_id") {
                Some(Value::String(id)) if rot_scene::validate_id(id).is_ok() => {
                    Some(Some(id.as_str()))
                }
                Some(Value::Null) => Some(None),
                None => None,
                _ => return Err(invalid()),
            };
            let next = match (args.get("player_view"), destination) {
                (None, Some(Some(id))) => {
                    self.set_camera_designation(revision, Some(id.to_owned()))
                }
                (Some(Value::Null), None) => self.set_camera_designation(revision, None),
                (Some(value), destination) if !value.is_null() => {
                    let view = serde_json::from_value::<rot_scene::PlayerView>(value.clone())
                        .map_err(|_| invalid())?;
                    let default;
                    let id = match destination {
                        Some(id) => id,
                        None => {
                            default = self.default_camera_destination();
                            default.as_deref()
                        }
                    };
                    self.update_fixed_camera(revision, id, view)
                }
                _ => return Err(invalid()),
            }
            .map_err(|error| ("invalid_player_view", error.to_string()))?;
            let mut payload = self.inspect_gameplay_camera();
            payload["changed"] = json!(next != revision);
            return Ok(payload);
        }

        if op == "scene_prefab" {
            if self.runtime.in_play_mode() {
                return Err(("play_active", "Stop Play to edit prefabs.".into()));
            }
            let string = |field: &str| args[field].as_str().ok_or_else(invalid);
            let action = string("action")?;
            let stage_error = |error: SceneError| ("prefab_edit_failed", error.to_string());
            match action {
                "open" => {
                    if self.prefab_stage.is_some() {
                        return Err((
                            "prefab_stage_active",
                            Text::PrefabFinishStage.plain().into(),
                        ));
                    }
                    let asset = match (args.get("asset_id"), args.get("object_id")) {
                        (Some(asset), None) => asset.as_str().ok_or_else(invalid)?,
                        (None, Some(object)) => {
                            let object = object.as_str().ok_or_else(invalid)?;
                            self.session
                                .scene()
                                .prefabs
                                .values()
                                .find(|link| link.parts.values().any(|part| part.object == object))
                                .map(|link| link.asset.as_str())
                                .ok_or((
                                    "prefab_not_found",
                                    "Choose a linked prefab instance.".into(),
                                ))?
                        }
                        _ => return Err(invalid()),
                    }
                    .to_owned();
                    self.open_prefab_stage(&asset).map_err(stage_error)?;
                    return Ok(json!({"document":self.active_document(),"dirty":false}));
                }
                "save_stage" | "close" => {
                    if self.prefab_stage.is_none() {
                        return Err((
                            "prefab_stage_required",
                            Text::PrefabStageRequired.plain().into(),
                        ));
                    }
                    let disposition = if action == "save_stage" {
                        Some("save")
                    } else {
                        match args.get("disposition") {
                            Some(Value::String(value))
                                if matches!(value.as_str(), "save" | "discard") =>
                            {
                                Some(value.as_str())
                            }
                            None => None,
                            _ => return Err(invalid()),
                        }
                    };
                    let host_revision = self.host_session().revision();
                    if disposition == Some("save") {
                        self.save_prefab_stage().map_err(stage_error)?;
                    }
                    if action == "close" {
                        if self.session.is_dirty() && disposition.is_none() {
                            return Err((
                                "prefab_unsaved",
                                "The open prefab has changes. Pass disposition save or discard."
                                    .into(),
                            ));
                        }
                        self.leave_prefab_stage().map_err(stage_error)?;
                    }
                    return Ok(
                        json!({"document":self.active_document(),"dirty":self.session.is_dirty(),
                        "changed":host_revision != self.host_session().revision()}),
                    );
                }
                // Inside Prefab Mode an inner prefab can be placed, reverted
                // and unpacked; Apply is refused with its own message.
                "save" if self.prefab_stage.is_some() => {
                    return Err((
                        "prefab_stage_active",
                        Text::PrefabFinishStage.plain().into(),
                    ));
                }
                // A new file beside the base, as the Assets menu makes it.
                "variant" => {
                    let base = string("asset_id")?;
                    let name = args.get("name").map(|_| string("name")).transpose()?;
                    let (asset, source) = self
                        .create_prefab_variant(base, name)
                        .map_err(stage_error)?;
                    return Ok(json!({"asset_id":asset,"source":source,"base_asset_id":base}));
                }
                // What it drops is in the reply, before the change too when
                // asked with preview.
                "change" => {
                    let asset = string("asset_id")?;
                    let roots = args["object_ids"]
                        .as_array()
                        .filter(|ids| (1..=256).contains(&ids.len()))
                        .and_then(|ids| ids.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                        .ok_or_else(invalid)?;
                    let preview = match args.get("preview") {
                        None => false,
                        Some(value) => value.as_bool().ok_or_else(invalid)?,
                    };
                    let planned = self
                        .plan_prefab_change(&roots, asset)
                        .map_err(stage_error)?;
                    let mut reply = json!({
                        "asset_id": asset,
                        "object_ids": planned.plan().roots,
                        "kept": planned.plan().kept,
                        "dropped": planned.lost,
                        "changed": !preview && !planned.plan().roots.is_empty(),
                    });
                    if !preview {
                        self.commit_prefab_change(planned).map_err(stage_error)?;
                    }
                    reply["dirty"] = json!(self.session.is_dirty());
                    return Ok(reply);
                }
                // An added or removed child, as scene_components_inspect
                // lists it.
                "apply" | "revert"
                    if matches!(string("property")?, "added_object" | "removed_object")
                        && (action == "revert" || map.contains_key("prefab_id")) =>
                {
                    let object = string("object_id")?;
                    let removed = args.get("removed_id").map(|_| string("removed_id"));
                    let removed = removed.transpose()?;
                    if removed.is_some() != (args["property"] == "removed_object") {
                        return Err(invalid());
                    }
                    let (part, property) =
                        self.child_override(object, removed).ok_or_else(invalid)?;
                    if action == "revert" {
                        self.change_prefab_override(&part, &property, false, None)
                    } else {
                        self.apply_override_to(&part, &property, string("prefab_id")?)
                    }
                    .map_err(stage_error)?;
                    let mut reply = json!({"object_id":object,"property":args["property"],
                        "dirty":self.session.is_dirty()});
                    if let Some(level) = args.get("prefab_id") {
                        reply["prefab_id"] = level.clone();
                    }
                    return Ok(reply);
                }
                "apply" if map.contains_key("prefab_id") => {
                    let object = string("object_id")?;
                    let level = string("prefab_id")?;
                    let component = || string("component_id").map(str::to_owned);
                    let property = match string("property")? {
                        "position" => PrefabProperty::Transform(PrefabFields::Position),
                        "rotation" => PrefabProperty::Transform(PrefabFields::Rotation),
                        "scale" => PrefabProperty::Transform(PrefabFields::Scale),
                        "tags" => PrefabProperty::Tags,
                        "layer" => PrefabProperty::Layer,
                        "tint" => PrefabProperty::Tint(component()?),
                        "static" => PrefabProperty::Static(component()?),
                        "material" => PrefabProperty::Material(component()?),
                        "added" => PrefabProperty::Added(component()?),
                        "removed" => PrefabProperty::Removed(component()?),
                        "field" => PrefabProperty::Field(component()?, string("field")?.into()),
                        "script" => {
                            PrefabProperty::Script(component()?, string("script_property")?.into())
                        }
                        _ => return Err(invalid()),
                    };
                    self.apply_override_to(object, &property, level)
                        .map_err(stage_error)?;
                    return Ok(json!({"object_id":object,"property":args["property"],
                        "prefab_id":level,"dirty":self.session.is_dirty()}));
                }
                _ => {}
            }
            let object = string("object_id")?;
            let outcome = match action {
                "save" => {
                    let path = args.get("source").map(|_| string("source")).transpose()?;
                    self.save_prefab(object, path)
                        .map(|id| json!({"asset_id":id,"object_id":object}))
                }
                "place" => {
                    let asset = string("asset_id")?;
                    let parent = match args.get("parent_id") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(id)) => Some(id.clone()),
                        _ => return Err(invalid()),
                    };
                    let transform = args
                        .get("transform")
                        .map(transform_argument)
                        .transpose()?
                        .unwrap_or_default();
                    self.place_prefab(asset, Some(object), transform, parent)
                        .map(|id| json!({"asset_id":asset,"object_id":id}))
                }
                "unpack" => {
                    let asset = string("asset_id")?;
                    let hash = string("expected_source_hash")?;
                    if hash.len() != 64
                        || !hash
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                    {
                        return Err(invalid());
                    }
                    self.unpack_prefab(revision, object, asset, hash).map(
                        |count| json!({"object_id":object,"asset_id":asset,"object_count":count}),
                    )
                }
                action @ ("apply" | "revert") => {
                    let property = match string("property")? {
                        "position" if !map.contains_key("component_id") => {
                            PrefabProperty::Transform(PrefabFields::Position)
                        }
                        "rotation" if !map.contains_key("component_id") => {
                            PrefabProperty::Transform(PrefabFields::Rotation)
                        }
                        "scale" if !map.contains_key("component_id") => {
                            PrefabProperty::Transform(PrefabFields::Scale)
                        }
                        "tint" => PrefabProperty::Tint(string("component_id")?.into()),
                        "static" => PrefabProperty::Static(string("component_id")?.into()),
                        "material" => PrefabProperty::Material(string("component_id")?.into()),
                        _ => return Err(invalid()),
                    };
                    let expected = if matches!(property, PrefabProperty::Material(_)) {
                        let hash = string("expected_source_hash")?;
                        if hash.len() != 64
                            || !hash
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                        {
                            return Err(invalid());
                        }
                        Some(hash)
                    } else {
                        None
                    };
                    self.change_prefab_override(object, &property, action == "apply", expected)
                        .map(|()| json!({"object_id":object,"property":args["property"]}))
                }
                _ => return Err(invalid()),
            };
            return outcome
                .map(|mut response| {
                    response["dirty"] = json!(self.session.is_dirty());
                    response
                })
                .map_err(|error| {
                    if args["action"] == "unpack" && matches!(error, SceneError::Conflict) {
                        (
                            "stale_prefab_instance",
                            "Inspect the current prefab instance before unpacking.".into(),
                        )
                    } else if args["property"] == "material"
                        && matches!(error, SceneError::Conflict)
                    {
                        (
                            "stale_source_hash",
                            "Inspect the prefab renderer and current source again.".into(),
                        )
                    } else {
                        ("prefab_edit_failed", error.to_string())
                    }
                });
        }

        if op == "scene_model_place" {
            let id = args["asset_id"].as_str().ok_or_else(invalid)?;
            let name = args
                .get("name")
                .map(|name| name.as_str().ok_or_else(invalid))
                .transpose()?;
            let asset_revision = decimal(&args["expected_asset_revision"]).ok_or_else(invalid)?;
            let store = self.assets.as_ref().ok_or_else(assets_unavailable)?;
            if store.revision() != asset_revision {
                return Err((
                    "stale_asset_revision",
                    "Inspect the project assets again.".into(),
                ));
            }
            let root = self
                .place_model(id, name, None)
                .map_err(|error| ("model_placement_failed", error.to_string()))?;
            return Ok(json!({
                "root_id":root, "asset_id":id,
                "asset_revision":asset_revision.to_string(), "changed":true, "dirty":self.session.is_dirty()
            }));
        }

        if creation {
            let id = args["object_id"].as_str().ok_or_else(invalid)?;
            let name = args["name"].as_str().ok_or_else(invalid)?;
            if let Some(members) = args.get("member_ids") {
                if op != "scene_group_create" || map.len() != 5 {
                    return Err(invalid());
                }
                let ids = batch(members)
                    .ok_or_else(invalid)?
                    .iter()
                    .map(|member| {
                        member
                            .as_str()
                            .filter(|id| !id.is_empty() && id.len() <= 128)
                            .ok_or_else(invalid)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let id = self.group_selection(revision, Some(id), name, &ids)?;
                return Ok(json!({"object_id":id,"changed":true,"dirty":self.session.is_dirty()}));
            }
            let geometry = match (op, args.get("primitive")) {
                ("scene_group_create", None) => None,
                ("scene_create", None | Some(Value::Null)) => Some(Geometry::Cube),
                ("scene_create", Some(Value::String(shape))) => Some(Geometry::Primitive {
                    shape: Primitive::parse(shape).ok_or_else(invalid)?,
                }),
                _ => return Err(invalid()),
            };
            let parent = match args.get("parent_id") {
                None | Some(Value::Null) => None,
                Some(Value::String(id)) => Some(id.clone()),
                Some(_) => return Err(invalid()),
            };
            let transform = args
                .get("transform")
                .map(transform_argument)
                .transpose()?
                .unwrap_or_default();
            let id = self
                .create_object(Some(id), name, geometry, parent, transform)
                .map_err(|error| ("invalid_arguments", error.to_string()))?;
            return Ok(json!({"object_id":id, "changed":true, "dirty":self.session.is_dirty()}));
        }

        if op == "scene_folder_edit" {
            return self.edit_folders_for_ai(revision, args);
        }

        if op == "scene_copy_local_transform" {
            use super::component_transform_copy::Channels;
            let source_id = hierarchy_id(&args["source_object_id"]).ok_or_else(invalid)?;
            let source = self
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == source_id)
                .ok_or_else(object_not_found)?
                .transform
                .clone();
            let ids = batch(&args["object_ids"])
                .ok_or_else(invalid)?
                .iter()
                .map(|id| hierarchy_id(id).ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?;
            let channels = Channels::parse(&args["channels"]).ok_or_else(invalid)?;
            let count = self.paste_local_transform(revision, &source, &ids, channels, false)?;
            return Ok(json!({"source_object_id":source_id,"changed_count":count,
                "changed":count != 0,"dirty":self.session.is_dirty()}));
        }

        if op == "scene_place_on_ground" {
            let ids = batch(&args["object_ids"])
                .ok_or_else(invalid)?
                .iter()
                .map(|id| hierarchy_id(id).ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?;
            let asset_revision = map
                .get("expected_asset_revision")
                .map(|value| decimal(value).ok_or_else(invalid))
                .transpose()?;
            let placed = self.place_on_ground(revision, asset_revision, &ids, false)?;
            return Ok(json!({
                "object_ids":placed.object_ids, "minimum_world_y":placed.minimum_world_y,
                "world_delta_y":placed.world_delta_y,
                "changed":placed.changed,"dirty":self.session.is_dirty()
            }));
        }

        if op == "scene_duplicate" {
            let ids = batch(&args["object_ids"]).ok_or_else(invalid)?;
            let mut seen = HashSet::with_capacity(ids.len());
            let ids = ids
                .iter()
                .map(|value| {
                    hierarchy_id(value)
                        .filter(|id| seen.insert(*id))
                        .ok_or_else(invalid)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let copies = self.duplicate_selection(revision, &ids)?;
            // Keep large subtree receipts below the adapter's wire limit.
            // The selected roots always have mappings in the receipt.
            const MAX_MAPPINGS: usize = 256;
            let roots: HashSet<_> = copies.root_ids.iter().map(String::as_str).collect();
            let mut object_ids: BTreeMap<_, _> = copies
                .object_ids
                .iter()
                .filter(|(_, id)| roots.contains(id.as_str()))
                .collect();
            object_ids.extend(
                copies
                    .object_ids
                    .iter()
                    .filter(|(_, id)| !roots.contains(id.as_str()))
                    .take(MAX_MAPPINGS - roots.len()),
            );
            let component_ids: BTreeMap<_, _> =
                copies.component_ids.iter().take(MAX_MAPPINGS).collect();
            return Ok(json!({
                "root_ids": copies.root_ids,
                "object_ids": object_ids,
                "component_ids": component_ids,
                "object_count": copies.object_ids.len(),
                "component_count": copies.component_ids.len(),
                "changed": true,
                "dirty": self.session.is_dirty()
            }));
        }
        let mut payload = json!({});
        let result = match op {
            "scene_mesh" => {
                let (object, details) = self.mesh_assignment(args)?;
                payload = details;
                self.validate_edited_material_bindings(&object)?;
                self.session.put_object(revision, object)
            }
            "scene_primitive" => {
                let id = args["object_id"].as_str().ok_or_else(invalid)?;
                let next = match args.get("primitive") {
                    Some(Value::Null) => Geometry::Cube,
                    Some(Value::String(shape)) => Geometry::Primitive {
                        shape: Primitive::parse(shape).ok_or_else(invalid)?,
                    },
                    _ => return Err(invalid()),
                };
                let mut object = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .find(|object| object.id == id)
                    .cloned()
                    .ok_or_else(object_not_found)?;
                let (component_id, geometry) = single_renderer_geometry(&mut object)?;
                *geometry = next;
                payload = json!({"object_id":id, "component_id":component_id,
                    "primitive":args["primitive"]});
                self.validate_edited_material_bindings(&object)?;
                self.session.put_object(revision, object)
            }
            "scene_transform" => {
                let id = args["object_id"].as_str().ok_or_else(invalid)?;
                let transform = transform_argument(&args["transform"])?;
                let mut object = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .find(|object| object.id == id)
                    .cloned()
                    .ok_or_else(object_not_found)?;
                object.transform = transform;
                payload = json!({"object_id":id, "transform":object.transform});
                self.session.put_object(revision, object)
            }
            "scene_transform_many" => {
                let requested = batch(&args["transforms"]).ok_or_else(invalid)?;
                let objects: HashMap<_, _> = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .map(|object| (object.id.as_str(), object))
                    .collect();
                let mut edits = Vec::with_capacity(requested.len());
                let mut diff = Vec::new();
                let mut changed_count = 0;
                for item in requested {
                    let entry = item
                        .as_object()
                        .filter(|entry| entry.len() == 2)
                        .ok_or_else(invalid)?;
                    let id = entry
                        .get("object_id")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let transform =
                        transform_argument(entry.get("transform").ok_or_else(invalid)?)?;
                    let source = objects.get(id).copied().ok_or_else(object_not_found)?;
                    let mut object = source.clone();
                    if object.transform != transform {
                        changed_count += 1;
                        if diff.len() < 16 {
                            diff.push(
                                json!({"object_id":id,"before":object.transform,"after":transform}),
                            );
                        }
                    }
                    object.transform = transform;
                    edits.push(object);
                }
                payload = json!({
                    "diff_count":changed_count,
                    "diff":diff, "diff_truncated": changed_count > diff.len(),
                });
                self.session.put_objects(revision, edits)
            }
            "scene_rename" => {
                let id = args["object_id"].as_str().ok_or_else(invalid)?;
                let name = args["name"].as_str().ok_or_else(invalid)?;
                self.rename_object(revision, id, name.to_owned())
            }
            "scene_reparent" => {
                let ids = match (args.get("object_id"), args.get("object_ids")) {
                    (Some(id), None) => vec![hierarchy_id(id).ok_or_else(invalid)?],
                    (None, Some(ids)) => {
                        let ids = batch(ids).ok_or_else(invalid)?;
                        let mut seen = HashSet::with_capacity(ids.len());
                        ids.iter()
                            .map(|value| {
                                hierarchy_id(value)
                                    .filter(|id| seen.insert(*id))
                                    .ok_or_else(invalid)
                            })
                            .collect::<Result<Vec<_>, _>>()?
                    }
                    _ => return Err(invalid()),
                };
                let destination = if let Some(parent) = args.get("parent_id") {
                    let parent = match parent {
                        Value::Null => None,
                        value => Some(hierarchy_id(value).ok_or_else(invalid)?.to_owned()),
                    };
                    HierarchyDestination::Parent(parent)
                } else {
                    let (id, before) = args
                        .get("before_id")
                        .map(|id| (id, true))
                        .or_else(|| args.get("after_id").map(|id| (id, false)))
                        .ok_or_else(invalid)?;
                    HierarchyDestination::Sibling {
                        id: hierarchy_id(id).ok_or_else(invalid)?.to_owned(),
                        before,
                    }
                };
                destination.place(&mut self.session, revision, &ids)
            }
            "scene_delete" => {
                let id = args["object_id"].as_str().ok_or_else(invalid)?;
                self.delete_subtrees(revision, &[id])
            }
            "scene_delete_many" => {
                let ids = batch(&args["object_ids"])
                    .ok_or_else(invalid)?
                    .iter()
                    .map(|value| value.as_str().ok_or_else(invalid))
                    .collect::<Result<Vec<_>, _>>()?;
                self.delete_subtrees(revision, &ids)
            }
            "scene_components_edit" => {
                let asset_revision = map
                    .get("expected_asset_revision")
                    .map(|value| decimal(value).ok_or_else(invalid))
                    .transpose()?;
                let edits = self.component_edits(&args["edits"], asset_revision)?;
                self.commit_inspector_objects(edits)
            }
            "scene_undo" | "scene_redo" => match self.history_step(revision, op == "scene_undo") {
                Ok(next) => Ok(next),
                Err(super::HistoryStepError::PlayActive) => {
                    return Err(("play_active", Text::InputActionsStopPlay.plain().into()));
                }
                Err(error) if error.is_player_profile_conflict() => {
                    return Err((
                        "stale_player_profile",
                        super::super::project_startup::PLAYER_HISTORY_CHANGED.into(),
                    ));
                }
                Err(super::HistoryStepError::Scene(error)) => Err(error),
            },
            _ => unreachable!("checked command"),
        };
        let next = result.map_err(|error| {
            let code = match error {
                SceneError::NoUndo => "no_undo",
                SceneError::NoRedo => "no_redo",
                SceneError::StaleRevision { .. } => "stale_revision",
                SceneError::ObjectNotFound(_) => "object_not_found",
                SceneError::Invalid(ref reason)
                    if reason == super::super::project_startup::STRINGS_CHANGED =>
                {
                    "stale_string_table"
                }
                _ => "invalid_arguments",
            };
            (code, error.to_string())
        })?;
        if next != revision {
            self.refresh();
        }
        payload["changed"] = json!(next != revision);
        payload["dirty"] = json!(self.session.is_dirty());
        Ok(payload)
    }

    fn animation_preview_command(&mut self, args: &Value) -> Result<Value, CommandError> {
        use super::component_animation_preview::PreviewKey;

        let invalid = || {
            ("invalid_arguments", "Pass owner_id, component_id and either preview_seconds (number or null) or preview_key (previous or next), with asset and scene guards.".into())
        };
        let map = args.as_object().ok_or_else(invalid)?;
        if map.len() != 6
            || map.contains_key("preview_seconds") == map.contains_key("preview_key")
            || !map.contains_key("expected_asset_revision")
        {
            return Err(invalid());
        }
        let owner = hierarchy_id(&args["owner_id"]).ok_or_else(invalid)?;
        let component = hierarchy_id(&args["component_id"]).ok_or_else(invalid)?;
        self.require_component_asset_revision(decimal(&args["expected_asset_revision"]))?;
        let changed = if let Some(value) = map.get("preview_key") {
            let key = match value.as_str() {
                Some("previous") => PreviewKey::Previous,
                Some("next") => PreviewKey::Next,
                _ => return Err(invalid()),
            };
            self.step_animation_preview_key(owner, component, key)?
        } else if args["preview_seconds"].is_null() {
            if self.runtime.in_play_mode() {
                return Err((
                    "play_active",
                    "Stop Play before previewing an Animator.".into(),
                ));
            }
            if self.current_animation_preview().is_some_and(|preview| {
                preview.owner_id != owner || preview.component_id != component
            }) {
                return Err((
                    "stale_preview",
                    "Inspect the active Animator preview before clearing.".into(),
                ));
            }
            self.clear_animation_preview()
        } else {
            self.seek_animation_preview(
                owner,
                component,
                args["preview_seconds"].as_f64().ok_or_else(invalid)?,
            )?
        };
        Ok(json!({"animation_preview":self.current_animation_preview()
            .map(super::component_animation_preview::AnimationPreview::observation),
            "changed":changed, "dirty":self.session.is_dirty()}))
    }

    fn edit_animation(&mut self, args: &Value, revision: u64) -> Result<Value, CommandError> {
        use component_animation::{observe, validate_binding};

        let invalid = || {
            (
                "invalid_arguments",
                "Pass owner_id and clip_id, looping, start_playback, playback_speed, or remove:true.".into(),
            )
        };
        let clip = args
            .get("clip_id")
            .map(|value| value.as_str().ok_or_else(invalid))
            .transpose()?;
        let looping = args
            .get("looping")
            .map(|value| value.as_bool().ok_or_else(invalid))
            .transpose()?;
        let start = args
            .get("start_playback")
            .map(|wire| {
                serde_json::from_value::<rot_scene::component_scene::AnimatorStart>(wire.clone())
                    .map_err(|_| invalid())
            })
            .transpose()?;
        let speed = args
            .get("playback_speed")
            .map(|value| {
                value
                    .as_f64()
                    .map(|speed| speed as f32)
                    .filter(|&speed| {
                        rot_scene::component_scene::valid_animator_playback_speed(speed)
                    })
                    .ok_or_else(invalid)
            })
            .transpose()?;
        let remove = args.get("remove");
        let asset_revision = args
            .get("expected_asset_revision")
            .map(|value| decimal(value).ok_or_else(invalid))
            .transpose()?;
        if (remove.is_some()
            && (remove != Some(&Value::Bool(true))
                || clip.is_some()
                || looping.is_some()
                || start.is_some()
                || speed.is_some()))
            || (remove.is_none()
                && clip.is_none()
                && looping.is_none()
                && start.is_none()
                && speed.is_none())
        {
            return Err(invalid());
        }
        if clip.is_some() || asset_revision.is_some() {
            self.require_component_asset_revision(asset_revision)?;
        }
        let owner = args["owner_id"].as_str().ok_or_else(invalid)?;
        let mut object = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == owner)
            .ok_or_else(object_not_found)?
            .clone();
        let mut animators = object
            .components
            .iter()
            .enumerate()
            .filter(|(_, component)| matches!(component.kind, Component::Animator { .. }));
        let (index, component) = animators.next().ok_or((
            "animation_unbound",
            "Place an imported animated model to create an Animator.".into(),
        ))?;
        if animators.next().is_some() {
            return Err((
                "ambiguous_animator",
                "Use scene_components_edit with the specific Animator component ID.".into(),
            ));
        }
        let mut animation = Value::Null;
        let component_id = component.id.clone();
        if remove.is_some() {
            object.components.remove(index);
        } else {
            let Component::Animator {
                binding,
                start_playback,
                playback_speed,
                state_machine,
                root_motion,
            } = &mut object.components[index].kind
            else {
                unreachable!()
            };
            if let Some(clip) = clip {
                let mut replacement = binding.clone();
                replacement.clip = clip.to_owned();
                validate_binding(
                    self.assets.as_ref(),
                    Some((binding, state_machine.as_ref())),
                    &replacement,
                    state_machine.as_ref(),
                )?;
                *binding = replacement;
            }
            if let Some(looping) = looping {
                binding.looping = looping;
            }
            let actions = &self.input_action_map;
            if let Some(start) = start {
                start
                    .validate_action(actions, owner)
                    .map_err(|error| ("invalid_animation", error.to_string()))?;
                *start_playback = start;
            }
            if let Some(speed) = speed {
                *playback_speed = speed;
            }
            animation = observe(
                self.assets.as_ref(),
                binding,
                start_playback,
                *playback_speed,
                state_machine.as_ref(),
                actions,
                owner,
            );
            animation["root_motion"] = json!(root_motion);
        }
        let next = self
            .session
            .put_object(revision, object)
            .map_err(|error| ("invalid_animation", error.to_string()))?;
        if next != revision {
            self.refresh();
        }
        Ok(json!({
            "owner_id":owner,"component_id":component_id,"animation":animation,
            "changed":next != revision,"dirty":self.session.is_dirty()
        }))
    }

    /// An Audio Reverb Zone given a bus names one of the project's buses.
    /// A zone whose bus was removed later keeps it until it is changed.
    fn check_zone_buses(
        &self,
        before: &rot_scene::component_scene::ObjectNode,
        object: &rot_scene::component_scene::ObjectNode,
    ) -> Result<(), (&'static str, String)> {
        for component in &object.components {
            let Component::AudioReverbZone(zone) = &component.kind else {
                continue;
            };
            let kept = before.components.iter().any(|prior| {
                prior.id == component.id
                    && matches!(&prior.kind, Component::AudioReverbZone(prior) if prior.bus == zone.bus)
            });
            if !kept
                && !self
                    .audio_settings
                    .buses
                    .iter()
                    .any(|bus| bus.id == zone.bus)
            {
                return Err((
                    "audio_bus_unavailable",
                    format!(
                        "Audio Reverb Zone {} uses bus {}, which the project does not have.",
                        component.id, zone.bus
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn require_component_asset_revision(
        &self,
        expected: Option<u64>,
    ) -> Result<(), CommandError> {
        let expected = expected.ok_or((
            "asset_revision_required",
            "Inspect project assets and pass expected_asset_revision when changing a component asset reference.".into(),
        ))?;
        if self.assets_loading() {
            return Err((
                "assets_loading",
                "Wait for the project assets to load.".into(),
            ));
        }
        if expected != self.material_asset_revision() {
            return Err((
                "stale_asset_revision",
                "Inspect the project assets again.".into(),
            ));
        }
        Ok(())
    }

    fn asset_catalog_for_inspection(&self) -> Result<&rot_assets::AssetStore, CommandError> {
        if self.assets_loading() {
            return Err((
                "assets_loading",
                "Wait for the project assets to load.".into(),
            ));
        }
        self.assets.as_ref().ok_or_else(assets_unavailable)
    }

    /// An asset's labels and address, left out when it has none.
    fn add_labels(&self, row: &mut Value) {
        let labels = row["id"]
            .as_str()
            .map_or(&[][..], |id| self.asset_browser.labels_of(id));
        if !labels.is_empty() {
            row["labels"] = json!(labels);
        }
        let address = row["id"]
            .as_str()
            .map_or("", |id| self.asset_browser.address_of(id));
        if !address.is_empty() {
            row["address"] = json!(address);
        }
    }

    fn add_source_vcs(&self, row: &mut Value) {
        self.add_labels(row);
        if let Some(vcs) = self.version_control.status().and_then(|status| {
            row["source"]
                .as_str()
                .and_then(|source| status.asset(source))
        }) {
            row["vcs"] = json!(vcs.name());
        }
    }

    fn add_asset_row_context(&self, row: &mut Value) {
        #[cfg(target_os = "linux")]
        if let Some((status, message)) = row["id"]
            .as_str()
            .and_then(|id| self.asset_browser.source_restore_status(id))
        {
            row["source_restore"] = json!({"status":status, "message":message.plain()});
        }
        self.add_source_vcs(row);
    }

    fn inspect_asset_entry(&self, id: &str, kind: Option<&str>) -> Result<Value, CommandError> {
        let store = self.asset_catalog_for_inspection()?;
        let not_found = || {
            (
                "asset_not_found",
                "Use asset_inspect to find a registered ID in the Assets catalog.".into(),
            )
        };
        let asset = if kind == Some("model") {
            let model = store.model(id).ok_or_else(not_found)?;
            let mut asset = asset_inspection::model_entry(model);
            self.add_source_vcs(&mut asset);
            asset
        } else if kind == Some("model_clip") {
            let (model, name) = store.clip_owner(id).ok_or_else(not_found)?;
            let mut asset = asset_inspection::model_clip_entry(model, name);
            self.add_source_vcs(&mut asset);
            asset
        } else if let Some(info) = store.asset_info(id).filter(|_| kind.is_none()) {
            let mut asset = asset_inspection::asset_row(store, info);
            self.add_asset_row_context(&mut asset);
            asset
        } else if let Some(file) = self.prefab_files.get(id).filter(|_| kind.is_none()) {
            let source = PrefabSource::read_json(&file.bytes)
                .map_err(|error| ("invalid_prefab", error.to_string()))?;
            let mut asset = json!({
                "id":file.id, "kind":"prefab", "source":file.source,
                "source_hash":file.hash, "base_asset_id":source.variant_base()
            });
            self.add_source_vcs(&mut asset);
            asset
        } else if let Some((file, resolved)) = self
            .material_files
            .get(id)
            .zip(self.material_resolved.get(id))
        {
            let mut asset = asset_inspection::material_row(file, Some(resolved));
            asset["kind"] = json!("material");
            asset["source_hash"] = json!(file.hash);
            self.add_source_vcs(&mut asset);
            asset
        } else {
            return Err(not_found());
        };
        Ok(json!({"asset":asset, "asset_revision":store.revision().to_string()}))
    }

    fn inspect_assets(&self, args: &Value) -> Result<Value, CommandError> {
        let invalid = || ("invalid_arguments", "Check the asset page offsets.".into());
        let map = args.as_object().ok_or_else(invalid)?;
        if map.keys().any(|key| {
            !matches!(
                key.as_str(),
                "offset" | "model_offset" | "prefab_offset" | "material_offset" | "issue_offset"
            )
        }) {
            return Err(invalid());
        }
        let offset = |field: &str| {
            args.get(field)
                .map_or(Some(0), decimal)
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(invalid)
        };
        let store = self.asset_catalog_for_inspection()?;
        let mut result =
            asset_inspection::page_with_models(store, offset("offset")?, offset("model_offset")?)
                .map_err(|message| ("invalid_arguments", message.into()))?;
        for item in result["assets"].as_array_mut().into_iter().flatten() {
            self.add_asset_row_context(item);
        }
        for item in result["models"].as_array_mut().into_iter().flatten() {
            self.add_source_vcs(item);
        }
        let prefab_offset = offset("prefab_offset")?;
        if prefab_offset > self.prefab_files.len() {
            return Err(invalid());
        }
        // The hash a linked instance records: a prefab with prefabs inside
        // combines its file's hash with theirs.
        let page: Vec<_> = self
            .prefab_files
            .values()
            .skip(prefab_offset)
            .take(16)
            .collect();
        let resolved = self
            .prefab_library()
            .resolve_many(page.iter().map(|file| file.id.as_str()));
        result["prefabs"] = json!(page
            .iter()
            .map(|file| {
                let hash = resolved[file.id.as_str()]
                    .as_ref()
                    .map_or(&file.hash, |resolved| &resolved.hash);
                let mut row = json!({"id":file.id,"source":file.source,"hash":hash});
                self.add_labels(&mut row);
                row
            })
            .collect::<Vec<_>>());
        result["prefab_count"] = json!(self.prefab_files.len());
        result["prefab_next_offset"] = json!((prefab_offset + 16 < self.prefab_files.len())
            .then(|| (prefab_offset + 16).to_string()));
        let material_offset = offset("material_offset")?;
        if material_offset > self.material_files.len() {
            return Err(invalid());
        }
        result["materials"] = json!(self
            .material_files
            .values()
            .skip(material_offset)
            .take(16)
            .map(|file| {
                let resolved = self.material_resolved.get(&file.id);
                let mut row = asset_inspection::material_row(file, resolved);
                self.add_labels(&mut row);
                row
            })
            .collect::<Vec<_>>());
        result["material_count"] = json!(self.material_files.len());
        result["material_next_offset"] = json!((material_offset + 16 < self.material_files.len())
            .then(|| (material_offset + 16).to_string()));
        asset_inspection::append_import_issues(
            &mut result,
            &self.asset_browser.issues,
            offset("issue_offset")?,
        )
        .map_err(|message| ("invalid_arguments", message.into()))?;
        Ok(result)
    }

    fn validate_edited_material_bindings(&self, object: &ObjectNode) -> Result<(), CommandError> {
        let before = self
            .session
            .scene()
            .objects
            .iter()
            .find(|before| before.id == object.id)
            .ok_or_else(object_not_found)?;
        self.validate_material_bindings(before, object)
            .map_err(|error| ("material_unavailable", error.to_string()))
    }

    fn inspect_gameplay_camera(&self) -> Value {
        use super::super::player_view::{camera_observation, resolved_camera_observation};
        use rot_scene::{component_scene::CameraView, PlayerAnchor, ResolvedPlayerView};

        let scene = self.session.scene();
        let designated = scene.designated_camera();
        let active = self
            .preview
            .as_ref()
            .ok()
            .and_then(|preview| preview.active_camera());
        let selected_view = active.and_then(|active| {
            scene
                .objects
                .iter()
                .find(|object| object.id == active.object_id)?
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    rot_scene::component_scene::Component::Camera { view, .. }
                        if component.id == active.component_id =>
                    {
                        Some(view)
                    }
                    _ => None,
                })
        });
        let mode = designated.map(|(_, _, view)| match view {
            CameraView::Transform(lens) => lens.projection().mode(),
            CameraView::Orbit(view) if view.followed_target().is_some() => "follow",
            CameraView::Orbit(_) => "fixed",
            CameraView::ThirdPersonFollow(_) => "third_person_follow",
        });
        let authored = selected_view.and_then(|view| {
            let CameraView::Orbit(view) = view else {
                let camera = self.preview.as_ref().ok()?.transform_camera()?;
                return Some(transform_camera_observation(camera));
            };
            let anchor = match &view.anchor {
                PlayerAnchor::Fixed { position } => *position,
                PlayerAnchor::Follow { target_id, offset } => {
                    let index = scene
                        .objects
                        .iter()
                        .position(|object| &object.id == target_id)?;
                    let world = scene.world_matrices().ok()?[index].w_axis.to_array();
                    let position =
                        std::array::from_fn(|axis| (world[axis] + f64::from(offset[axis])) as f32);
                    if !position
                        .iter()
                        .all(|value| value.is_finite() && value.abs() <= 10_000.0)
                    {
                        return None;
                    }
                    position
                }
            };
            Some(resolved_camera_observation(ResolvedPlayerView {
                anchor,
                yaw: view.yaw,
                pitch: view.pitch,
                distance: view.distance,
                vertical_fov_degrees: view.vertical_fov_degrees,
            }))
        });
        let runtime = self.runtime.displayed_frame().map(|frame| {
            let draw = frame.draw_frame.as_ref();
            let orbit = draw.and_then(|draw| draw.hierarchy()).and_then(|hierarchy| hierarchy.player_view());
            let presented = draw.and_then(|draw| draw.blended_camera(std::time::Instant::now()));
            json!({
                "tick":frame.tick.to_string(),"authored_revision":frame.key.authored_revision.to_string(),
                "stale":self.runtime.stale,"active_camera":draw.and_then(rot_scene::SceneDrawFrame::active_camera),
                "camera":frame.transform_camera().map(transform_camera_observation)
                    .or_else(|| orbit.map(resolved_camera_observation)).unwrap_or_else(|| camera_observation(&frame.scene)),
                "blend_camera":presented.map(transform_camera_observation),
            })
        });
        json!({
            "mode": if self.game_view_active() {"player"} else {"scene"},
            "object_id": designated.map(|(index, _, _)| &scene.objects[index].id),
            "component_id": designated.map(|(_, component, _)| &component.id),
            "effective_state": if active.is_some() {"active"} else if designated.is_some() {"suspended"} else {"unset"},
            "active_camera":active,
            "player_view": designated.map(|(_, _, view)| view),
            "camera_mode": mode,
            "authored_camera": authored,
            "runtime":runtime, "dirty":self.session.is_dirty(),
        })
    }

    fn mesh_assignment(&self, args: &Value) -> Result<(ObjectNode, Value), CommandError> {
        let invalid = || {
            (
                "invalid_arguments",
                "Check the mesh assignment fields.".into(),
            )
        };
        let id = args["object_id"].as_str().ok_or_else(invalid)?;
        let revision = decimal(&args["expected_asset_revision"]).ok_or_else(invalid)?;
        let store = self.assets.as_ref().ok_or_else(assets_unavailable)?;
        if revision != store.revision() {
            return Err((
                "stale_asset_revision",
                "Inspect the project assets again.".into(),
            ));
        }
        let asset_id = match args.get("asset_id") {
            Some(Value::Null) => None,
            Some(Value::String(asset)) => {
                if !self.meshes.contains_key(asset) {
                    return Err((
                        "asset_unavailable",
                        format!("{asset} has no accepted mesh."),
                    ));
                }
                Some(asset)
            }
            _ => return Err(invalid()),
        };
        let mut object = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == id)
            .cloned()
            .ok_or_else(object_not_found)?;
        let (component_id, geometry) = single_renderer_geometry(&mut object)?;
        let before = match &*geometry {
            Geometry::Imported { asset } => Some(asset.clone()),
            _ => None,
        };
        *geometry = asset_id.map_or(Geometry::Cube, |asset| Geometry::Imported {
            asset: asset.clone(),
        });
        let details = json!({"asset_revision":revision.to_string(),"object_id":id,
            "component_id":component_id,"before":before,"after":asset_id});
        Ok((object, details))
    }

    fn startup_context(&self) -> Value {
        super::super::project_startup::context(
            self.startup_project.as_ref().map_err(String::as_str),
            &self.path,
            &self.session,
            &mut self.startup_context_cache.borrow_mut(),
        )
    }

    pub(super) fn observed_physics_settings(&self) -> Result<PhysicsSettings, CommandError> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|project| project.read_physics_settings())
            .map_err(|message| ("physics_settings_unavailable", message))
    }

    fn inspect_components(&self, args: &Value) -> Result<Value, CommandError> {
        let map = args.as_object().ok_or_else(invalid_component_arguments)?;
        if map.keys().any(|key| {
            !matches!(
                key.as_str(),
                "object_id" | "component_id" | "offset" | "placements_offset"
            )
        }) || map.contains_key("component_id") && map.contains_key("offset")
            || map.contains_key("placements_offset") && !map.contains_key("component_id")
        {
            return Err(invalid_component_arguments());
        }
        let id = args["object_id"]
            .as_str()
            .ok_or_else(invalid_component_arguments)?;
        let (row, object) = self
            .session
            .scene()
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == id)
            .ok_or_else(object_not_found)?;
        let physics = self.observed_physics_settings();
        let layer = physics
            .as_ref()
            .ok()
            .and_then(|settings| effective_layer_name(settings, object));
        let instance = self
            .session
            .scene()
            .prefabs
            .iter()
            .find(|(root, link)| {
                root.as_str() == id || link.parts.values().any(|part| part.object == id)
            })
            .map(|(root, link)| {
                json!({
                    "root_id": root, "asset_id": link.asset, "source_hash": link.source_hash,
                    "object_count": link.parts.len(),
                })
            });
        // The instance's overrides, beside prefab_instance, only when it has any.
        let overrides = instance
            .as_ref()
            .and_then(|instance| instance["root_id"].as_str())
            .and_then(|root| self.override_facts(root));
        if let Some(component_id) = args.get("component_id") {
            let component_id = component_id
                .as_str()
                .ok_or_else(invalid_component_arguments)?;
            let component = object
                .components
                .iter()
                .find(|component| component.id == component_id)
                .ok_or_else(component_not_found)?;
            if let Component::Foliage(foliage) = &component.kind {
                let offset = args
                    .get("placements_offset")
                    .map_or(Some(0), decimal)
                    .and_then(|offset| usize::try_from(offset).ok())
                    .ok_or_else(invalid_component_arguments)?;
                let mut response =
                    super::component_collider::foliage::inspect(object, component, foliage, offset)
                        .ok_or_else(invalid_component_arguments)?;
                response["tags"] = json!(object.tags);
                response["layer"] = json!(layer);
                if let Some(instance) = instance {
                    response["prefab_instance"] = instance;
                }
                if let Some(overrides) = &overrides {
                    response["prefab_overrides"] = overrides.clone();
                }
                return Ok(response);
            }
            if let Component::Tilemap(tilemap) = &component.kind {
                let offset = args
                    .get("placements_offset")
                    .map_or(Some(0), decimal)
                    .and_then(|offset| usize::try_from(offset).ok())
                    .ok_or_else(invalid_component_arguments)?;
                let mut response = super::component_collider::tilemap_paint::inspect(
                    object, component, tilemap, offset,
                )
                .ok_or_else(invalid_component_arguments)?;
                response["tags"] = json!(object.tags);
                response["layer"] = json!(layer);
                return Ok(response);
            }
            if map.contains_key("placements_offset") {
                return Err(invalid_component_arguments());
            }
            let detail =
                serde_json::to_vec(component).map_err(|_| invalid_component_arguments())?;
            if detail.len() > 48 * 1024 {
                return Err((
                    "reply_too_large",
                    "This component exceeds the detail response limit.".into(),
                ));
            }
            let mut response =
                json!({"object_id":id,"tags":object.tags,"layer":layer,"component":component});
            if let Some(instance) = instance {
                response["prefab_instance"] = instance;
            }
            if let Some(overrides) = &overrides {
                response["prefab_overrides"] = overrides.clone();
            }
            if let (Component::AiController(controller), Some(frame)) = (
                &component.kind,
                self.live_inspector_frame()
                    .filter(|_| self.runtime.in_play_mode()),
            ) {
                let current = frame
                    .ai_controller_state(component_id)
                    .and_then(|id| controller.states.iter().find(|state| state.id == id));
                response["play"] = json!({
                    "tick":frame.tick.to_string(),
                    "current_state":current.map(|state| json!({"id":state.id,"name":state.name})),
                });
            }
            if let (Component::BehaviorTree(_), Some(frame)) = (
                &component.kind,
                self.live_inspector_frame()
                    .filter(|_| self.runtime.in_play_mode()),
            ) {
                let state = frame.behavior_tree_state(component_id);
                let blackboard: Vec<_> = state
                    .map(|state| {
                        state
                            .blackboard
                            .iter()
                            .map(|(name, kind, value)| {
                                json!({"name":name,"type":kind,"value":value})
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                response["play"] = json!({
                    "tick":frame.tick.to_string(),
                    "running":state.and_then(|state| state.running.as_deref()),
                    "blackboard":blackboard,
                });
                let spots: Vec<_> = state
                    .map_or(&[][..], |state| state.spots.as_slice())
                    .iter()
                    .map(|(node, report)| {
                        let passed = report.candidates.iter().filter(|c| c.score.is_some());
                        let best = report.best.map(|best| {
                            let best = report.candidates[best];
                            json!({"position":best.position,"score":best.score})
                        });
                        json!({"node":node,"points":report.candidates.len(),
                            "passed":passed.count(),"best":best})
                    })
                    .collect();
                if !spots.is_empty() {
                    response["play"]["spots"] = json!(spots);
                }
            }
            if matches!(
                &component.kind,
                Component::Camera {
                    view: rot_scene::component_scene::CameraView::ThirdPersonFollow(_),
                    ..
                }
            ) {
                if let Some(frame) = self
                    .live_inspector_frame()
                    .filter(|_| self.runtime.in_play_mode())
                {
                    if let Some(pose) = frame
                        .draw_frame
                        .as_ref()
                        .and_then(|draw| draw.chase_camera_pose(component_id))
                    {
                        response["play"] = json!({
                            "tick": frame.tick.to_string(),
                            "camera": transform_camera_observation(pose),
                        });
                    }
                }
            }
            if super::component_sound::sound_script(component).is_some() {
                if let Component::Script {
                    binding, movement, ..
                } = &component.kind
                {
                    response["movement"] = json!(movement);
                    if let Some(metadata) = self.property_metadata(&binding.source_id) {
                        match metadata.as_ref() {
                            Ok(Some(declared)) => {
                                // In the Inspector's order, with the layout's
                                // group, tip and condition when declared.
                                let rows: Vec<_> = declared.rows().into_iter().map(|(field, layout_row)| {
                                    let (name, default) = &declared.fields[field];
                                    let hint = declared.hint(name);
                                    let saved = rot_behavior::fitted_property(binding.properties.get(name), default, hint);
                                    let mut row = json!({
                                        "name":name,"default":default,"value":saved.as_deref().unwrap_or(default),"overridden":saved.is_some()
                                    });
                                    match hint {
                                        Some(rot_behavior::PropertyHint::Range { min, max }) => {
                                            row["range"] = json!({"min":min,"max":max});
                                        }
                                        Some(rot_behavior::PropertyHint::Options(options)) => {
                                            row["options"] = json!(options);
                                        }
                                        Some(rot_behavior::PropertyHint::Group { order, hints }) => {
                                            row["fields"] = group_fields(name, default, saved.as_deref(), order, hints);
                                        }
                                        None => {}
                                    }
                                    let edit = match default {
                                        PropertyValue::TextList(_) => Some(json!({"operation":"set_script_text_list"})),
                                        PropertyValue::NumberList(_) => Some(json!({"operation":"set_script_number"})),
                                        PropertyValue::Curve(_) => Some(json!({"operation":"set_script_curve"})),
                                        PropertyValue::Group(_) => None,
                                        _ => ReferenceKind::of_list(default).map(|kind| {
                                            json!({"operation":"set_script_reference","reference_kind":kind})
                                        }),
                                    };
                                    if let Some(edit) = edit {
                                        row["edit"] = edit;
                                    }
                                    if let Some(layout_row) = layout_row {
                                        super::script_layout_mcp::describe(&mut row, declared, layout_row, &binding.properties);
                                    }
                                    row
                                }).collect();
                                response["script_properties"] = json!(rows);
                                if let Some(warning) = &declared.layout_warning {
                                    response["script_layout_warning"] = json!(warning);
                                }
                            }
                            Err(error) => {
                                response["script_properties_error"] = json!(error.message)
                            }
                            Ok(None) => {}
                        }
                    }
                }
                if matches!(
                    &component.kind,
                    Component::Script {
                        movement: rot_scene::component_scene::ScriptMovement::KinematicSphere,
                        ..
                    }
                ) {
                    response["sensor_guidance"] = json!("Use sensor_ref with the stable owner ID of an enabled stationary Box Collider Sensor. After successful host.move_and_slide, call host.sensor_crossing(name) and read state.");
                }
                response["number_property_guidance"] = json!(
                    r#"Read properties["speed"] in Lua. Use scene_components_edit operation set_script_number with exact object_id, component_id, name and finite numeric value, inside the row's range when it has one. Use value:null to remove."#
                );
                response["boolean_property_guidance"] = json!(
                    r#"Read properties["auto_start"] in Lua. Use scene_components_edit operation set_script_bool with exact object_id, component_id, name and Boolean value. Use value:null to remove. False is an explicit value."#
                );
                response["vector3_property_guidance"] = json!(
                    r#"Read three axes as properties["offset"][1], [2], [3] in Lua. Use scene_components_edit operation set_script_vec3 with exact object_id, component_id, name and value:[x,y,z]. Use value:null to remove. [0,0,0] is an explicit value."#
                );
                response["text_property_guidance"] = json!("Use set_script_text with object_id, component_id, name and a string value (one of the row's options when it has them), or set_script_text_list with an array of strings for a list. Use null to reset to the declaration.");
                response["reference_property_guidance"] = json!("Use set_script_reference with object_id, component_id, name, reference_kind (object, asset, prefab, scene or sound) and a stable ID in value; a scene is a saved scene's file name. Use null to clear. Inspect Assets and pass expected_asset_revision for an asset, prefab or sound.");
                response["list_property_guidance"] = json!("Describe scene_components_edit in rot_tools with arguments.operation set to the row's edit.operation. Replace the whole list with up to 64 entries using set_script_text_list for text, set_script_number for numbers, or set_script_reference with its reference_kind for references. Use null for an empty reference entry or value:null to reset the list.");
                response["group_property_guidance"] = json!("A group row lists its fields. Set one with its row's edit.operation and name \"group.field\", as wave.count. Use null to reset the field.");
                response["curve_property_guidance"] = json!("Read properties.jump:evaluate(t) in Lua. Use set_script_curve with value {keys:[{time,value,ease}]}: 1 to 64 keys, times rising, the whole curve at once. Use null to reset.");
                response["sensor_property_guidance"] = json!("For Kinematic Sphere only, use scene_components_edit operation create_and_bind_box_sensor with exact object_id, component_id and a free property_name. Optionally supply a fresh sensor_object_id. The new unit Box Sensor starts at the scene origin.");
                response["movement_guidance"] = json!("An exact replace can set component.movement to kinematic_sphere or ordinary (omission keeps it). Kinematic Sphere needs a flat scene, one enabled mover, an enabled uniformly scaled Blocker Sphere, and stationary blockers. Call host.move_and_slide({dx,dy,dz}) once per Step in on_update and set transform.translation = result.suggested_translation (or return {transform=object} in legacy update).");
                response["sound_cue_guidance"] = json!(
                    r#"File-backed Object Lua calls host.play_sound("cue-name"). Use binding.properties sound_ref value {asset_id,gain}. For positional add playback:{type:"positional",range:10} and activate a Transform Game Camera. Omit playback for 2D. Find WAVs in asset_inspect and pin expected_asset_revision."#
                );
            }
            if let Component::Light {
                kind:
                    rot_scene::LightKind::Spot {
                        range,
                        inner_degrees,
                        outer_degrees,
                        ..
                    },
                ..
            } = component.kind
            {
                response["spot_world"] = self.spot_origin(row).map_or(
                    json!({"status":"unavailable"}),
                    |origin| {
                        let orientation = self.session.scene().world_rotation(row, &self.parents).normalize();
                        json!({"status":"resolved","origin":origin.to_array(),
                            "forward":(orientation * -glam::DVec3::Z).to_array(),
                            "range":range,"inner_degrees":inner_degrees,"outer_degrees":outer_degrees,
                            "pose_source":"authored_world_pivot_and_rotation_chain"})
                    }
                );
            }
            if let Component::Light {
                kind: rot_scene::LightKind::Area { range, .. },
                ..
            } = component.kind
            {
                response["area_world"] =
                    self.spot_origin(row)
                        .map_or(json!({"status":"unavailable"}), |origin| {
                            let turn = self
                                .session
                                .scene()
                                .world_rotation(row, &self.parents)
                                .normalize();
                            json!({"status":"resolved","origin":origin.to_array(),
                            "forward":(turn * -glam::DVec3::Z).to_array(),
                            "right":(turn * glam::DVec3::X).to_array(),
                            "up":(turn * glam::DVec3::Y).to_array(),
                            "range":range,
                            "pose_source":"authored_world_pivot_and_rotation_chain"})
                        });
            }
            if matches!(
                component.kind,
                Component::Light {
                    kind: rot_scene::LightKind::Directional { .. },
                    ..
                }
            ) {
                response["directional_world"] = self
                    .preview_world
                    .get(row)
                    .and_then(|&world| {
                        let forward =
                            rot_render::component_preview::directional_light_forward(world)?;
                        Some(json!({
                            "status":"resolved","origin":world.w_axis.truncate().to_array(),
                            "forward":forward.to_array(),"pose_source":"authored_world_affine",
                        }))
                    })
                    .unwrap_or_else(|| json!({"status":"unavailable"}));
            }
            if let Some(collider) = super::component_collider::collider_component(component) {
                use super::component_collider::WorldCollider;
                let enabled = self.collider_effective(row, collider.enabled);
                response["collider_world"] = match self.collider_for_viewport(row, collider) {
                    Ok(WorldCollider::Box(world)) => json!({
                        "status": "resolved",
                        "effective_enabled": enabled,
                        "center": world.center.to_array(),
                        "rotation_xyzw": world.rotation.to_array(),
                        "half_extents": world.half_extents.to_array(),
                        "corners": world.corners(),
                    }),
                    Ok(WorldCollider::Sphere(world)) => {
                        let rot_scene::ResolvedShape::Sphere { radius } = world.shape else {
                            unreachable!("sphere")
                        };
                        json!({"status":"resolved", "effective_enabled":enabled,
                            "center":world.center, "radius":radius})
                    }
                    Ok(WorldCollider::Capsule(world)) => {
                        let rot_scene::ResolvedShape::Capsule {
                            radius,
                            half_height,
                        } = world.shape
                        else {
                            unreachable!("capsule")
                        };
                        json!({"status":"resolved", "effective_enabled":enabled, "shape":"capsule",
                            "center":world.center, "rotation_xyzw":world.rotation,
                            "radius":radius, "height":2.0 * (radius + half_height)})
                    }
                    Ok(WorldCollider::Polygon(world, outline, depth)) => {
                        let corners: Vec<_> = outline
                            .points()
                            .iter()
                            .map(|&[x, y]| {
                                world
                                    .transform_point3(glam::DVec3::new(
                                        f64::from(x),
                                        f64::from(y),
                                        0.0,
                                    ))
                                    .to_array()
                            })
                            .collect();
                        json!({"status":"resolved", "effective_enabled":enabled, "shape":"polygon",
                            "world_matrix":world.to_cols_array(), "points":corners,
                            "local_depth":depth, "convex":outline.is_convex()})
                    }
                    Ok(WorldCollider::Mesh(world)) => {
                        let geometry = self.session.scene().objects[row].collider_geometry();
                        json!({"status":if geometry.is_some() {"resolved"} else {"missing_mesh_renderer"},
                            "effective_enabled":enabled && geometry.is_some(), "shape":"mesh",
                            "world_matrix":world.to_cols_array(), "geometry":geometry})
                    }
                    Err(reason) => json!({
                        "status": match reason {
                            Text::ColliderShear | Text::ColliderSphereShear => "unsupported_shear",
                            Text::ColliderSphereScale => "unsupported_scale",
                            _ => "unavailable",
                        },
                        "effective_enabled": enabled,
                        "reason": reason.plain(),
                    }),
                };
                let fit_operation = match collider.shape {
                    rot_scene::ColliderShape::Box { .. } => Some("fit_box_to_mesh"),
                    rot_scene::ColliderShape::Sphere { .. } => Some("fit_sphere_to_mesh"),
                    rot_scene::ColliderShape::Capsule { .. } => Some("fit_capsule_to_mesh"),
                    rot_scene::ColliderShape::Mesh { .. }
                    | rot_scene::ColliderShape::Polygon { .. } => None,
                };
                if let Some(operation) = fit_operation {
                    response["fit_to_mesh"] = json!(format!("Use one scene_components_edit {operation} with object_id and component_id. Include renderer_component_id for multiple same-owner Mesh Renderers and expected_asset_revision for an imported mesh. Fits indexed object-local geometry."));
                }
                if let rot_scene::ColliderShape::Sphere { radius } = collider.shape {
                    response["collider_world"]["shape"] = json!("sphere");
                    response["collider_world"]["local_radius"] = json!(radius);
                    response["collider_world"]["local_offset"] = json!(collider.offset);
                }
            }
            if let Component::Animator {
                binding,
                start_playback,
                playback_speed,
                state_machine,
                root_motion,
            } = &component.kind
            {
                response["animation"] = component_animation::observe(
                    self.assets.as_ref(),
                    binding,
                    start_playback,
                    *playback_speed,
                    state_machine.as_ref(),
                    &self.input_action_map,
                    id,
                );
                response["animation"]["root_motion"] = json!(root_motion);
                response["animation_preview"] =
                    json!(self
                        .current_animation_preview()
                        .filter(|preview| preview.owner_id == id
                            && preview.component_id == component_id)
                        .map(super::component_animation_preview::AnimationPreview::observation));
            }
            if let Component::MeshRenderer { material, .. } = &component.kind {
                if let Some((root, link, source_object, part, source)) = self
                    .session
                    .scene()
                    .prefabs
                    .iter()
                    .find_map(|(root, link)| {
                        let (source_object, part) =
                            link.parts.iter().find(|(_, part)| part.object == id)?;
                        let source = part.components.iter().find_map(|(source, actual)| {
                            (actual == component_id).then_some(source)
                        })?;
                        Some((root, link, source_object, part, source))
                    })
                {
                    // The same prefab material has a different scene ID in each
                    // copy. Only an inherited binding identifies a source material.
                    let local = part.material_overrides.contains_key(source);
                    let source_material = material.as_ref().filter(|_| !local).and_then(|bound| {
                        link.materials
                            .iter()
                            .find_map(|(key, value)| (value == bound).then_some(key))
                    });
                    response["prefab_material"] = json!({
                        "state": if local { "local" } else { "inherited" },
                        "source_object_id":source_object, "source_material_id":source_material,
                        "source_component_id":source, "source_hash":link.source_hash, "asset_id":link.asset,
                        "instance_root_id":root, "material_id":material,
                    });
                }
            }
            return Ok(response);
        }
        let offset = args
            .get("offset")
            .map_or(Some(0), decimal)
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or_else(invalid_component_arguments)?;
        let rest = object
            .components
            .get(offset..)
            .ok_or_else(invalid_component_arguments)?;
        let components: Vec<_> = rest.iter().take(16).map(|component| {
            let mut summary = json!({
                "id":component.id, "type":component_type(&component.kind), "enabled":component.enabled
            });
            if let Component::Script { binding, source_kind: Some(_), movement } = &component.kind {
                summary["source_kind"] = json!("asset");
                summary["source_id"] = json!(&binding.source_id);
                summary["movement"] = json!(movement);
            }
            if let Component::Foliage(foliage) = &component.kind {
                summary["placement_count"] = json!(foliage.placements.len());
            }
            if let Component::Skin { joints, .. } = &component.kind {
                summary["joints_count"] = json!(joints.len());
            }
            summary
        }).collect();
        let mut response = json!({
            "object_id":id, "tags":object.tags, "layer":layer, "components":components, "component_count":object.components.len(),
            "next_offset":(rest.len() > components.len()).then(|| (offset + components.len()).to_string())
        });
        if let Some(instance) = instance {
            response["prefab_instance"] = instance;
        }
        if let Some(overrides) = &overrides {
            response["prefab_overrides"] = overrides.clone();
        }
        Ok(response)
    }

    /// Queue a Console note for group fields an edit dropped.
    pub(in crate::scene_editor) fn note_dropped_group_fields(
        &self,
        object: &str,
        dropped: Vec<String>,
    ) {
        if !dropped.is_empty() {
            self.group_notes.borrow_mut().push(
                Text::ScriptGroupDropped
                    .plain()
                    .replace("{fields}", &dropped.join(", "))
                    .replace("{object}", object),
            );
        }
    }

    fn apply_script_property(
        &self,
        object: &mut ObjectNode,
        edit: ScriptPropertyEdit<'_>,
        asset_revision: Option<u64>,
    ) -> Result<(), CommandError> {
        rot_scene::validate_id(edit.name)
            .map_err(|error| ("invalid_arguments", error.to_string()))?;
        let object_name = object.name.clone();
        let Some(Component::Script {
            binding,
            source_kind: Some(ScriptSourceKind::Asset),
            ..
        }) = object
            .components
            .iter_mut()
            .find(|component| component.id == edit.component)
            .map(|component| &mut component.kind)
        else {
            return Err(component_not_found());
        };
        let metadata = self.property_metadata(&binding.source_id);
        // `group.field` names one field of a declared group.
        let lookup = |name: &str| match metadata.as_deref() {
            Some(Ok(Some(properties))) => (
                properties
                    .fields
                    .iter()
                    .find(|(field, _)| field == name)
                    .map(|(_, value)| value),
                properties.hint(name),
            ),
            _ => (None, None),
        };
        let mut group = None;
        let (declared, hint) = match lookup(edit.name) {
            (None, hint) => {
                let found = edit.name.match_indices('.').find_map(|(at, _)| {
                    let (group_name, field) = (&edit.name[..at], &edit.name[at + 1..]);
                    match lookup(group_name) {
                        (Some(PropertyValue::Group(fields)), group_hint) => {
                            Some((group_name, field, fields, group_hint))
                        }
                        _ => None,
                    }
                });
                match found {
                    Some((group_name, field, fields, group_hint)) => {
                        let Some(default) = fields.get(field) else {
                            return Err((
                                "invalid_arguments",
                                format!("The group {group_name} has no field {field:?}."),
                            ));
                        };
                        group = Some((group_name, field, group_hint));
                        (Some(default), group_hint.and_then(|hint| hint.field(field)))
                    }
                    None => (None, hint),
                }
            }
            found => found,
        };
        let prior = match group {
            None => binding.properties.get(edit.name),
            Some((group_name, field, _)) => match binding.properties.get(group_name) {
                Some(PropertyValue::Group(saved)) => saved.get(field),
                _ => None,
            },
        };
        // value:null resets a list too: set_script_number for a list of
        // numbers, set_script_reference for a list of that kind.
        let list_reset = |prior: &PropertyValue| {
            edit.value.is_none()
                && match edit.reference {
                    Some(reference) => ReferenceKind::of_list(prior) == Some(reference),
                    None => {
                        matches!(edit.kind, PropertyValue::Number(_))
                            && matches!(prior, PropertyValue::NumberList(_))
                    }
                }
        };
        if declared
            .or(prior)
            .is_some_and(|prior| !edit.kind.same_kind(prior) && !list_reset(prior))
        {
            return Err((
                "invalid_arguments",
                "The property has a different type.".into(),
            ));
        }
        if let (Some((group_name, field, group_hint)), None) = (group, edit.value.as_ref()) {
            let (Some(group_default), _) = lookup(group_name) else {
                unreachable!("checked group")
            };
            let default = declared.expect("checked field").clone();
            let dropped = write_group_field(
                &mut binding.properties,
                (group_name, field),
                group_default,
                group_hint,
                default,
            )?;
            self.note_dropped_group_fields(&object_name, dropped);
            return Ok(());
        }
        let Some(mut value) = edit.value else {
            binding.properties.remove(edit.name);
            return Ok(());
        };
        if let Some(reference) = edit.reference {
            // One reference, or each assigned entry of a list, is checked.
            let ids: Vec<String> = match value.reference_entries() {
                Some(entries) => entries.iter().flatten().cloned().collect(),
                None => vec![value.reference_id().expect("reference ID").to_owned()],
            };
            if !matches!(reference, ReferenceKind::Object | ReferenceKind::Scene) {
                self.require_component_asset_revision(asset_revision)?;
            }
            let mut scenes = super::component_declared_properties::SceneFiles::default();
            if matches!(reference, ReferenceKind::Scene) {
                scenes.refresh(self.assets.as_ref().map(rot_assets::AssetStore::root), true);
            }
            let references = References {
                revision: self.session.revision(),
                audio: &self.audio_settings,
                objects: &self.session.scene().objects,
                assets: self.assets.as_ref(),
                prefabs: &self.prefab_files,
                materials: &self.material_files,
                scenes: scenes.files(),
            };
            for id in &ids {
                if references.label(reference, id).is_none() {
                    return Err((
                        "reference_unavailable",
                        format!("Reference target {id:?} is unavailable."),
                    ));
                }
            }
            if value.reference_entries().is_none() {
                let id = ids.into_iter().next().expect("one reference");
                value = reference.value(Some(id), prior);
            }
        }
        value
            .validate()
            .map_err(|error| ("invalid_arguments", error.to_string()))?;
        if let Some(hint) = hint.filter(|hint| !hint.allows(&value)) {
            return Err((
                "invalid_arguments",
                format!("{} needs {}.", edit.name, hint.describe()),
            ));
        }
        if let Some((group_name, field, group_hint)) = group {
            let (Some(group_default), _) = lookup(group_name) else {
                unreachable!("checked group")
            };
            let dropped = write_group_field(
                &mut binding.properties,
                (group_name, field),
                group_default,
                group_hint,
                value,
            )?;
            self.note_dropped_group_fields(&object_name, dropped);
            return Ok(());
        }
        if declared == Some(&value) {
            binding.properties.remove(edit.name);
        } else {
            if prior.is_none() && binding.properties.len() == rot_scene::MAX_PROPERTIES {
                return Err((
                    "invalid_arguments",
                    "The script has reached its property limit.".into(),
                ));
            }
            binding.properties.insert(edit.name.to_owned(), value);
        }
        Ok(())
    }

    fn component_edits(
        &self,
        value: &Value,
        asset_revision: Option<u64>,
    ) -> Result<Vec<ObjectNode>, CommandError> {
        let edits = value
            .as_array()
            .filter(|edits| (1..=64).contains(&edits.len()))
            .ok_or_else(invalid_component_arguments)?;
        let originals: HashMap<_, _> = self
            .session
            .scene()
            .objects
            .iter()
            .map(|object| (object.id.as_str(), object))
            .collect();
        let mut changed = Vec::new();
        let mut indices = HashMap::new();
        let physics = std::cell::LazyCell::new(|| self.observed_physics_settings());
        for edit in edits {
            let id = edit["object_id"]
                .as_str()
                .ok_or_else(invalid_component_arguments)?;
            if let Some(tint) = edit["component"].get("tint") {
                if !tint.as_array().is_some_and(|values| {
                    values.len() == 4
                        && values.iter().all(|value| {
                            value
                                .as_f64()
                                .is_some_and(|value| (0.0..=1.0).contains(&value))
                        })
                }) {
                    return Err(invalid_component_arguments());
                }
            }
            let action: ComponentEdit =
                serde_json::from_value(edit.clone()).map_err(|_| invalid_component_arguments())?;
            let index = match indices.entry(id) {
                std::collections::hash_map::Entry::Occupied(index) => *index.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let original = originals.get(id).copied().ok_or_else(object_not_found)?;
                    let index = changed.len();
                    changed.push(original.clone());
                    *entry.insert(index)
                }
            };
            let fields = &edit["component"];
            if let ComponentEdit::SetLayer { layer, .. } = action {
                let settings = physics.as_ref().map_err(Clone::clone)?;
                let assignment = settings
                    .layer_by_name(&layer)
                    .and_then(|slot| settings.assignment(slot))
                    .ok_or_else(|| {
                        (
                            "layer_not_found",
                            format!("Collision layer {layer:?} is unavailable. Read project_physics from scene_inspect."),
                        )
                    })?;
                changed[index].set_layer_assignment(assignment);
            } else if let Some(property) = action.script_property()? {
                self.apply_script_property(&mut changed[index], property, asset_revision)?;
            } else {
                let kept_renderer = crate::scene_editor::component_shadows::renderer_to_keep(
                    &changed[index],
                    fields,
                );
                let kept_light = crate::scene_editor::component_shadows::light_layers_to_keep(
                    &changed[index],
                    fields,
                );
                let kept_cookie = super::component_light_cookie::to_keep(&changed[index], fields);
                let kept_shafts = super::component_light_shafts::to_keep(&changed[index], fields);
                let kept_look =
                    super::component_post_volume::camera_post_to_keep(&changed[index], fields);
                let kept_culling =
                    super::component_camera::camera_culling_to_keep(&changed[index], fields);
                action.apply(
                    &mut changed[index],
                    fields.get("movement").is_some(),
                    fields.get("playback_speed").is_some(),
                    fields.get("lod_levels").is_some() || fields.get("placements").is_some(),
                )?;
                if let Some(kept) = kept_renderer {
                    crate::scene_editor::component_shadows::keep_renderer(
                        &mut changed[index],
                        kept,
                    );
                }
                if let Some(kept) = kept_light {
                    crate::scene_editor::component_shadows::keep_light_layers(
                        &mut changed[index],
                        kept,
                    );
                }
                if let Some(kept) = kept_cookie {
                    super::component_light_cookie::keep(&mut changed[index], kept);
                }
                if let Some(id) = kept_shafts {
                    super::component_light_shafts::keep(&mut changed[index], &id);
                }
                if let Some((id, post)) = kept_look {
                    super::component_post_volume::keep_camera_post(&mut changed[index], &id, post);
                }
                if let Some((id, hidden)) = kept_culling {
                    super::component_camera::keep_camera_culling(&mut changed[index], &id, hidden);
                }
            }
        }
        let parents = std::cell::LazyCell::new(|| {
            super::component_sensor::parent_ids(&self.session.scene().objects)
        });
        // The scene as these edits leave it, for property tracks to name.
        let edited = std::cell::LazyCell::new(|| {
            let mut objects = self.session.scene().objects.clone();
            for object in &changed {
                if let Some(slot) = objects.iter_mut().find(|slot| slot.id == object.id) {
                    slot.clone_from(object);
                }
            }
            objects
        });
        for object in &changed {
            let before = originals[object.id.as_str()];
            for asset in crate::scene_editor::component_lod::new_imported(before, object) {
                self.require_component_asset_revision(asset_revision)?;
                if !self.assets.as_ref().is_some_and(|store| {
                    store.mesh(asset).is_some()
                        && store
                            .asset_info(asset)
                            .is_none_or(|info| info.status == rot_assets::AssetStatus::Ready)
                }) {
                    return Err((
                        "mesh_unavailable",
                        format!("Select a ready LOD mesh. Mesh {asset} is unavailable."),
                    ));
                }
            }
            for component in &object.components {
                self.validate_drawn_mesh(before, component, asset_revision)?;
                // Play refuses a follow camera whose look action is missing
                // or a Button; refuse the edit that would cause it.
                if let Component::Camera {
                    view: rot_scene::component_scene::CameraView::ThirdPersonFollow(view),
                    ..
                } = &component.kind
                {
                    let unchanged = before.components.iter().any(|prior| {
                        prior.id == component.id
                            && matches!(&prior.kind, Component::Camera {
                                view: rot_scene::component_scene::CameraView::ThirdPersonFollow(prior),
                                ..
                            } if prior.look_yaw_action == view.look_yaw_action
                                && prior.look_pitch_action == view.look_pitch_action)
                    });
                    if !unchanged {
                        view.validate_look_actions(&self.input_action_map, &component.id)
                            .map_err(|error| ("invalid_arguments", error.to_string()))?;
                    }
                }
                // A new or changed property track must name a field Play
                // can change; one left as it was may stay broken.
                if let Component::Timeline(timeline) = &component.kind {
                    let prior = before
                        .components
                        .iter()
                        .find_map(|prior| match &prior.kind {
                            Component::Timeline(timeline) if prior.id == component.id => {
                                Some(timeline.property_tracks.as_slice())
                            }
                            _ => None,
                        })
                        .unwrap_or_default();
                    for track in &timeline.property_tracks {
                        if prior.contains(track) {
                            continue;
                        }
                        track.resolve_in(&edited).map_err(|problem| {
                            (
                                "invalid_arguments",
                                format!(
                                    "Property track {}.{} cannot play: {problem}. Key a number, \
                                     toggle or colour that Play changes; see topic:components.",
                                    track.component, track.field
                                ),
                            )
                        })?;
                    }
                }
                if let Component::Animator { start_playback, .. } = &component.kind {
                    let unchanged = before.components.iter().any(|prior| {
                        prior.id == component.id && matches!(&prior.kind,
                            Component::Animator { start_playback: prior, .. } if prior == start_playback)
                    });
                    if !unchanged {
                        start_playback
                            .validate_action(&self.input_action_map, &object.id)
                            .map_err(|error| ("invalid_animation", error.to_string()))?;
                    }
                }
            }
            let new_scripts: Vec<_> = object
                .components
                .iter()
                .filter_map(|component| {
                    let Component::Script {
                        binding,
                        source_kind: Some(ScriptSourceKind::Asset),
                        ..
                    } = &component.kind
                    else {
                        return None;
                    };
                    (!before.components.iter().any(|old| {
                        old.id == component.id
                            && matches!(&old.kind,
                        Component::Script { binding: old, source_kind: Some(_), .. }
                            if old.source_id == binding.source_id)
                    }))
                    .then_some(binding.source_id.as_str())
                })
                .collect();
            for component in &object.components {
                let Component::Script { binding, .. } = &component.kind else {
                    continue;
                };
                let prior = before
                    .components
                    .iter()
                    .find_map(|prior| match &prior.kind {
                        Component::Script { binding, .. } if prior.id == component.id => {
                            Some(binding)
                        }
                        _ => None,
                    });
                for (name, value) in &binding.properties {
                    let rot_scene::PropertyValue::SensorRef(id) = value else {
                        continue;
                    };
                    if prior.and_then(|prior| prior.properties.get(name)) == Some(value) {
                        continue;
                    }
                    let target = indices
                        .get(id.as_str())
                        .map(|&i| &changed[i])
                        .or_else(|| originals.get(id.as_str()).copied());
                    super::component_sensor::validate(&object.id, name, id, target, &parents)
                        .map_err(|message| ("sensor_unavailable", message))?;
                }
            }
            for component in &object.components {
                let Component::AudioSource(source) = &component.kind else {
                    continue;
                };
                for clip in source.clip_ids() {
                    let retained = before.components.iter().any(|prior| {
                    prior.id == component.id
                        && matches!(&prior.kind,
                        Component::AudioSource(source) if source.clip_ids().any(|prior| prior == clip))
                });
                    if !retained {
                        self.require_component_asset_revision(asset_revision)?;
                        if self
                            .assets
                            .as_ref()
                            .and_then(|assets| super::component_sound::ready_sound(assets, clip))
                            .is_none()
                        {
                            return Err((
                                "sound_unavailable",
                                format!("Select a ready WAV. Audio clip {clip} is unavailable."),
                            ));
                        }
                    }
                }
            }
            self.check_zone_buses(before, object)?;
            let new_textures = object.components.iter().flat_map(|component| {
                let had = before.components.iter().find(|prior| {
                    prior.id == component.id
                        && std::mem::discriminant(&prior.kind)
                            == std::mem::discriminant(&component.kind)
                });
                let had = had.map_or_else(Vec::new, component_textures);
                let mut textures = component_textures(component);
                textures.retain(|texture| !had.contains(texture));
                textures
            });
            for texture in new_textures {
                self.require_component_asset_revision(asset_revision)?;
                if !self.assets.as_ref().is_some_and(|store| {
                    store
                        .asset_info(texture)
                        .is_some_and(|info| info.status == rot_assets::AssetStatus::Ready)
                        && store
                            .texture(texture)
                            .is_some_and(|data| data.role == rot_assets::TextureRole::BaseColor)
                }) {
                    return Err((
                        "texture_unavailable",
                        format!(
                            "Select a ready Base Color texture. Texture {texture} is unavailable."
                        ),
                    ));
                }
            }
            if let Some(rig) = super::rig2d_files::new_rig(before, object) {
                self.require_component_asset_revision(asset_revision)?;
                if !self.meshes.contains_key(rig) {
                    return Err((
                        "rig_unavailable",
                        format!("Select a ready .rig2d file. Rig {rig} is unavailable."),
                    ));
                }
            }
            if let Some(problem) =
                super::component_game_ui::image_border_problem(self.assets.as_ref(), before, object)
            {
                return Err(("image_border_too_large", problem));
            }
            for panorama in
                super::super::component_reflection_probe::changed_panoramas(before, object)
            {
                self.require_component_asset_revision(asset_revision)?;
                if self
                    .assets
                    .as_ref()
                    .and_then(|assets| {
                        super::super::component_reflection_probe::ready_panorama(assets, panorama)
                    })
                    .is_none()
                {
                    return Err((
                        "panorama_unavailable",
                        format!(
                            "HDR panorama {panorama} is unavailable. Import an HDR or bake again."
                        ),
                    ));
                }
            }
            // A camera's or a volume's own Screen Color Shader is checked as
            // Scene Display checks the scene's.
            for (component, source) in super::component_post_volume::changed_shaders(before, object)
            {
                rot_render::validate_screen_color(source).map_err(|error| {
                    (
                        "invalid_shader",
                        format!("{component} screen_color: {error}"),
                    )
                })?;
            }
            let mut cues = super::component_sound::changed_cues(before, object).peekable();
            let mut animations = component_animation::changed_bindings(before, object).peekable();
            if self.changes_textured_binding(before, object)
                || !new_scripts.is_empty()
                || animations.peek().is_some()
                || cues.peek().is_some()
            {
                self.require_component_asset_revision(asset_revision)?;
            }
            for (name, cue) in cues {
                super::component_sound::validate_cue(name, cue, self.assets.as_ref())
                    .map_err(|error| ("sound_cue_unavailable", error))?;
            }
            for changed in animations {
                component_animation::validate_binding(
                    self.assets.as_ref(),
                    changed.prior,
                    changed.binding,
                    changed.state_machine,
                )?;
            }
            if !new_scripts.is_empty() {
                let store = self.assets.as_ref().ok_or_else(assets_unavailable)?;
                for id in new_scripts {
                    if store.ready_script(id).is_none() {
                        return Err(("script_unavailable", format!("Lua asset {id} is unavailable. Inspect Assets and select a ready Lua file.")));
                    }
                }
            }
            self.validate_material_bindings(before, object)
                .map_err(|error| ("material_unavailable", error.to_string()))?;
        }
        Ok(changed)
    }
}

fn single_renderer_geometry(
    object: &mut ObjectNode,
) -> Result<(&str, &mut Geometry), CommandError> {
    let mut meshes = object.components.iter_mut().filter_map(|component| {
        if let Component::MeshRenderer { geometry, .. } = &mut component.kind {
            Some((&component.id, geometry))
        } else {
            None
        }
    });
    let (component_id, geometry) = meshes.next().ok_or_else(component_not_found)?;
    if meshes.next().is_some() {
        return Err((
            "ambiguous_component",
            "Inspect the object and edit its chosen Mesh Renderer by component ID.".into(),
        ));
    }
    Ok((component_id, geometry))
}

use super::component_declared_properties::{ReferenceKind, References};
use rot_scene::PropertyValue;

pub(super) fn effective_layer_name<'a>(
    settings: &'a PhysicsSettings,
    object: &ObjectNode,
) -> Option<&'a str> {
    settings.name(settings.effective_layer(object.layer_assignment()))
}

type CommandError = (&'static str, String);

fn assets_unavailable() -> CommandError {
    (
        "assets_unavailable",
        "Open a project with a valid asset catalog.".into(),
    )
}

fn invalid_component_arguments() -> CommandError {
    (
        "invalid_arguments",
        "Check the component operation and fields.".into(),
    )
}

fn component_not_found() -> CommandError {
    (
        "component_not_found",
        "Inspect this object for its component IDs.".into(),
    )
}

/// The Base Color textures a component names itself.
fn component_textures(component: &ComponentInstance) -> Vec<&str> {
    let texture = match &component.kind {
        Component::LensFlare(flare) => return flare.textures().map(String::as_str).collect(),
        Component::UiImage(image) => image.texture.as_deref(),
        Component::ParticleSystem(system) => system.texture.as_deref(),
        Component::SpriteRenderer(sprite) => sprite.texture.as_deref(),
        Component::Tilemap(tilemap) => tilemap.texture.as_deref(),
        Component::Decal(decal) => decal.texture.as_deref(),
        Component::Light {
            cookie: Some(cookie),
            ..
        } => Some(cookie.texture.as_str()),
        _ => None,
    };
    texture.into_iter().collect()
}

fn component_type(component: &Component) -> &'static str {
    match component {
        Component::MeshRenderer { .. } => "mesh_renderer",
        Component::Foliage(_) => "foliage",
        Component::Collider { .. } => "collider",
        Component::RigidBody { .. } => "rigid_body",
        Component::Joint { .. } => "joint",
        Component::CharacterController { .. } => "character_controller",
        Component::Camera { .. } => "camera",
        Component::Light { .. } => "light",
        Component::ReflectionProbe(_) => "reflection_probe",
        Component::LightProbe(_) => "light_probe",
        Component::LightProbeVolume(_) => "light_probe_volume",
        Component::Animator { .. } => "animator",
        Component::Skin { .. } => "skin",
        Component::AudioSource(_) => "audio_source",
        Component::AudioListener => "audio_listener",
        Component::KeepAcrossScenes => "keep_across_scenes",
        Component::AudioReverbZone(_) => "audio_reverb_zone",
        Component::PostProcessVolume(_) => "post_process_volume",
        Component::CameraArea(_) => "camera_area",
        Component::ForceVolume(_) => "force_volume",
        Component::WindZone(_) => "wind_zone",
        Component::Breakable(_) => "breakable",
        Component::AnimationPlayer(_) => "animation_player",
        Component::Path(_) => "path",
        Component::PathMesh(_) => "path_mesh",
        Component::TargetGroup(_) => "target_group",
        Component::WorldPart(_) => "world_part",
        Component::ParticleSystem(_) => "particle_system",
        Component::SpriteRenderer(_) => "sprite_renderer",
        Component::Tilemap(_) => "tilemap",
        Component::Water(_) => "water",
        Component::Decal(_) => "decal",
        Component::LensFlare(_) => "lens_flare",
        Component::Light2d(_) => "light_2d",
        Component::LineRenderer(_) => "line_renderer",
        Component::TrailRenderer(_) => "trail_renderer",
        Component::TwoBoneIk(_) => "two_bone_ik",
        Component::LookAt(_) => "look_at",
        Component::Vehicle(_) => "vehicle",
        Component::UiCanvas(_) => "ui_canvas",
        Component::UiRect(_) => "ui_rect",
        Component::UiText(_) => "ui_text",
        Component::UiImage(_) => "ui_image",
        Component::UiButton(_) => "ui_button",
        Component::UiSlider(_) => "ui_slider",
        Component::UiToggle(_) => "ui_toggle",
        Component::UiInputField(_) => "ui_input_field",
        Component::UiLayout(_) => "ui_layout",
        Component::UiDropdown(_) => "ui_dropdown",
        Component::UiOnScreenControl(_) => "ui_on_screen_control",
        Component::NavAgent(_) => "nav_agent",
        Component::NavLink(_) => "nav_link",
        Component::NavArea(_) => "nav_area",
        Component::NavObstacle(_) => "nav_obstacle",
        Component::AiController(_) => "ai_controller",
        Component::BehaviorTree(_) => "behavior_tree",
        Component::NetSync(_) => "net_sync",
        Component::Timeline(_) => "timeline",
        Component::Script { .. } => "script",
    }
}

#[derive(serde::Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum ComponentEdit {
    Add {
        object_id: String,
        component: ComponentInstance,
    },
    Replace {
        object_id: String,
        component: ComponentInstance,
    },
    SetScriptNumber {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptBool {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptVec3 {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptText {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptTextList {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptCurve {
        object_id: String,
        component_id: String,
        name: String,
        value: Value,
    },
    SetScriptReference {
        object_id: String,
        component_id: String,
        name: String,
        reference_kind: ReferenceKind,
        value: Value,
    },
    SetTags {
        object_id: String,
        tags: Vec<String>,
    },
    SetLayer {
        #[serde(rename = "object_id")]
        _object_id: String,
        layer: String,
    },
    SetEnabled {
        object_id: String,
        component_id: String,
        enabled: bool,
    },
    Remove {
        object_id: String,
        component_id: String,
    },
}

/// Set one field of a group: the group is written with every field it
/// declares, each its saved value or default, and none it no longer
/// declares. The default group is not saved.
fn write_group_field(
    properties: &mut BTreeMap<String, PropertyValue>,
    (group_name, field): (&str, &str),
    default: &PropertyValue,
    hint: Option<&rot_behavior::PropertyHint>,
    value: PropertyValue,
) -> Result<Vec<String>, CommandError> {
    let saved = properties.get(group_name);
    let dropped = super::component_declared_properties::dropped_fields(group_name, saved, default);
    let mut merged = rot_behavior::fitted_property(saved, default, hint)
        .map_or_else(|| default.clone(), std::borrow::Cow::into_owned);
    if let PropertyValue::Group(fields) = &mut merged {
        fields.insert(field.to_owned(), value);
    }
    if &merged == default {
        properties.remove(group_name);
    } else {
        if saved.is_none() && properties.len() == rot_scene::MAX_PROPERTIES {
            return Err((
                "invalid_arguments",
                "The script has reached its property limit.".into(),
            ));
        }
        properties.insert(group_name.to_owned(), merged);
    }
    Ok(dropped)
}

/// A group row's fields for MCP, each with the name and operation that
/// set it.
fn group_fields(
    name: &str,
    default: &PropertyValue,
    saved: Option<&PropertyValue>,
    order: &[String],
    hints: &BTreeMap<String, rot_behavior::PropertyHint>,
) -> Value {
    let (PropertyValue::Group(defaults), value) = (default, saved.unwrap_or(default)) else {
        return json!([]);
    };
    let PropertyValue::Group(values) = value else {
        return json!([]);
    };
    let rows: Vec<_> = order
        .iter()
        .filter_map(|field| {
            let default = defaults.get(field)?;
            let mut row = json!({
                "name": format!("{name}.{field}"),
                "default": default,
                "value": values.get(field).unwrap_or(default),
            });
            let operation = match default {
                PropertyValue::Number(_) | PropertyValue::NumberList(_) => "set_script_number",
                PropertyValue::Bool(_) => "set_script_bool",
                PropertyValue::Vec3(_) => "set_script_vec3",
                PropertyValue::Text(_) => "set_script_text",
                PropertyValue::TextList(_) => "set_script_text_list",
                PropertyValue::Curve(_) => "set_script_curve",
                _ => "set_script_reference",
            };
            row["edit"] = json!({"operation": operation});
            if let Some(kind) = ReferenceKind::of_list(default)
                .or_else(|| ReferenceKind::from_value(default).map(|(kind, _)| kind))
            {
                row["edit"]["reference_kind"] = json!(kind);
            }
            match hints.get(field) {
                Some(rot_behavior::PropertyHint::Range { min, max }) => {
                    row["range"] = json!({"min": min, "max": max});
                }
                Some(rot_behavior::PropertyHint::Options(options)) => {
                    row["options"] = json!(options);
                }
                _ => {}
            }
            Some(row)
        })
        .collect();
    json!(rows)
}

struct ScriptPropertyEdit<'a> {
    component: &'a str,
    name: &'a str,
    kind: PropertyValue,
    value: Option<PropertyValue>,
    reference: Option<ReferenceKind>,
}

impl ComponentEdit {
    fn script_property(&self) -> Result<Option<ScriptPropertyEdit<'_>>, CommandError> {
        let (component, name, raw, kind, reference) = match self {
            Self::SetScriptNumber {
                component_id,
                name,
                value,
                ..
            } if value.is_array() => (
                component_id,
                name,
                value,
                PropertyValue::NumberList(Vec::new()),
                None,
            ),
            Self::SetScriptNumber {
                component_id,
                name,
                value,
                ..
            } => (component_id, name, value, PropertyValue::Number(0.0), None),
            Self::SetScriptBool {
                component_id,
                name,
                value,
                ..
            } => (component_id, name, value, PropertyValue::Bool(false), None),
            Self::SetScriptVec3 {
                component_id,
                name,
                value,
                ..
            } => (
                component_id,
                name,
                value,
                PropertyValue::Vec3([0.0; 3]),
                None,
            ),
            Self::SetScriptText {
                component_id,
                name,
                value,
                ..
            } => (
                component_id,
                name,
                value,
                PropertyValue::Text(String::new()),
                None,
            ),
            Self::SetScriptTextList {
                component_id,
                name,
                value,
                ..
            } => (
                component_id,
                name,
                value,
                PropertyValue::TextList(Vec::new()),
                None,
            ),
            Self::SetScriptCurve {
                component_id,
                name,
                value,
                ..
            } => (
                component_id,
                name,
                value,
                PropertyValue::Curve(rot_scene::Curve { keys: Vec::new() }),
                None,
            ),
            Self::SetScriptReference {
                component_id,
                name,
                value,
                reference_kind,
                ..
            } => (
                component_id,
                name,
                value,
                if value.is_array() {
                    reference_kind
                        .list(Vec::new())
                        .ok_or_else(invalid_component_arguments)?
                } else {
                    reference_kind.value(None, None)
                },
                Some(*reference_kind),
            ),
            _ => return Ok(None),
        };
        let value = if raw.is_null() {
            None
        } else {
            let value = if let Some(reference) = reference {
                if raw.is_array() {
                    serde_json::from_value::<Vec<Option<String>>>(raw.clone())
                        .ok()
                        .and_then(|entries| reference.list(entries))
                } else {
                    raw.as_str()
                        .map(|id| reference.value(Some(id.into()), None))
                }
            } else {
                match kind {
                    PropertyValue::Number(_) => raw.as_f64().map(PropertyValue::Number),
                    PropertyValue::Bool(_) => raw.as_bool().map(PropertyValue::Bool),
                    PropertyValue::Text(_) => raw.as_str().map(|s| PropertyValue::Text(s.into())),
                    PropertyValue::TextList(_) => serde_json::from_value(raw.clone())
                        .ok()
                        .map(PropertyValue::TextList),
                    PropertyValue::NumberList(_) => serde_json::from_value(raw.clone())
                        .ok()
                        .map(PropertyValue::NumberList),
                    PropertyValue::Vec3(_) => serde_json::from_value(raw.clone())
                        .ok()
                        .map(PropertyValue::Vec3),
                    PropertyValue::Curve(_) => serde_json::from_value(raw.clone())
                        .ok()
                        .map(PropertyValue::Curve),
                    _ => unreachable!("known property edit"),
                }
            };
            Some(value.ok_or_else(invalid_component_arguments)?)
        };
        Ok(Some(ScriptPropertyEdit {
            component,
            name,
            kind,
            value,
            reference,
        }))
    }

    fn apply(
        self,
        object: &mut ObjectNode,
        movement_explicit: bool,
        speed_explicit: bool,
        placements_or_lods_explicit: bool,
    ) -> Result<(), CommandError> {
        let object_id = match &self {
            Self::SetLayer { .. } => unreachable!("layer handled with project settings"),
            Self::Add { object_id, .. }
            | Self::Replace { object_id, .. }
            | Self::SetScriptNumber { object_id, .. }
            | Self::SetScriptBool { object_id, .. }
            | Self::SetScriptVec3 { object_id, .. }
            | Self::SetScriptText { object_id, .. }
            | Self::SetScriptTextList { object_id, .. }
            | Self::SetScriptCurve { object_id, .. }
            | Self::SetScriptReference { object_id, .. }
            | Self::SetTags { object_id, .. }
            | Self::SetEnabled { object_id, .. }
            | Self::Remove { object_id, .. } => object_id,
        };
        debug_assert_eq!(*object_id, object.id);
        let find = |object: &ObjectNode, id: &str| {
            object
                .components
                .iter()
                .position(|component| component.id == id)
                .ok_or_else(component_not_found)
        };
        match self {
            Self::Add { component, .. } => {
                if object
                    .components
                    .iter()
                    .any(|existing| existing.id == component.id)
                {
                    return Err((
                        "duplicate_component_id",
                        "Choose a new component ID.".into(),
                    ));
                }
                object.components.push(component);
            }
            Self::Replace { mut component, .. } => {
                let index = find(object, &component.id)?;
                if std::mem::discriminant(&object.components[index].kind)
                    != std::mem::discriminant(&component.kind)
                {
                    return Err(invalid_component_arguments());
                }
                if !movement_explicit {
                    if let (
                        Component::Script {
                            movement: old,
                            source_kind: Some(_),
                            ..
                        },
                        Component::Script {
                            movement,
                            source_kind: Some(_),
                            ..
                        },
                    ) = (&object.components[index].kind, &mut component.kind)
                    {
                        *movement = *old;
                    }
                }
                if !speed_explicit {
                    if let (
                        Component::Animator {
                            playback_speed: prior,
                            ..
                        },
                        Component::Animator { playback_speed, .. },
                    ) = (&object.components[index].kind, &mut component.kind)
                    {
                        *playback_speed = *prior;
                    }
                }
                if !placements_or_lods_explicit {
                    if let (
                        Component::MeshRenderer {
                            lod_levels: prior, ..
                        },
                        Component::MeshRenderer { lod_levels, .. },
                    ) = (&object.components[index].kind, &mut component.kind)
                    {
                        lod_levels.clone_from(prior);
                    }
                    if let (Component::Foliage(prior), Component::Foliage(next)) =
                        (&object.components[index].kind, &mut component.kind)
                    {
                        next.placements.clone_from(&prior.placements);
                    }
                }
                object.components[index] = component;
            }
            Self::SetScriptNumber { .. }
            | Self::SetScriptBool { .. }
            | Self::SetScriptVec3 { .. }
            | Self::SetScriptText { .. }
            | Self::SetScriptTextList { .. }
            | Self::SetScriptCurve { .. }
            | Self::SetScriptReference { .. } => {
                unreachable!("script property handled with project metadata")
            }
            Self::SetTags { tags, .. } => object.tags = tags,
            Self::SetLayer { .. } => unreachable!("layer handled with project settings"),
            Self::SetEnabled {
                component_id,
                enabled,
                ..
            } => {
                let index = find(object, &component_id)?;
                let component = &mut object.components[index];
                component.enabled = enabled;
                if let Component::Script { binding, .. } = &mut component.kind {
                    binding.enabled = enabled;
                }
            }
            Self::Remove { component_id, .. } => {
                let index = find(object, &component_id)?;
                object.components.remove(index);
            }
        }
        Ok(())
    }
}

fn object_not_found() -> (&'static str, String) {
    (
        "object_not_found",
        "Inspect the scene for its current object IDs.".into(),
    )
}

fn hierarchy_id(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|id| rot_scene::validate_id(id).is_ok())
}

fn batch(value: &Value) -> Option<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .filter(|batch| (1..=256).contains(&batch.len()))
}

fn transform_argument(value: &Value) -> Result<Transform, (&'static str, String)> {
    let invalid = || {
        (
            "invalid_arguments",
            "Check the transform and its numeric bounds.".into(),
        )
    };
    let input: TransformRequest = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
    let within =
        |values: &[f64; 3], min, max| values.iter().all(|&value| (min..=max).contains(&value));
    if !within(&input.translation, -10_000., 10_000.)
        || !within(&input.rotation, -10_000., 10_000.)
        || !within(&input.scale, 0.001, 1_000.)
    {
        return Err(invalid());
    }
    Ok(Transform {
        translation: input.translation.map(|value| value as f32),
        rotation: input.rotation.map(|value| value as f32),
        scale: input.scale.map(|value| value as f32),
    })
}

pub(super) fn decimal(value: &Value) -> Option<u64> {
    let value = value.as_str()?;
    if value.is_empty()
        || value.len() > 20
        || value.len() > 1 && value.starts_with('0')
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

#[cfg(test)]
#[path = "component_mcp_list_tests.rs"]
mod list_tests;

#[cfg(test)]
#[path = "prefab_material_mcp_tests.rs"]
pub(super) mod prefab_material_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use eframe::egui;
    use rot_scene::{
        component_scene::{ComponentScene, ComponentSession},
        Scene, Session,
    };

    #[cfg(unix)]
    #[test]
    fn editor_profiler_is_readable_while_ai_edits_are_paused() {
        use crate::scene_editor::play_checks::suite::tests::Project;
        use crate::scene_editor::{Host, SceneEditor};
        use std::time::{Duration, Instant};

        let project = Project::new();
        project.scene("profile", None);
        let path = project.root.join("profile.scene.json");
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let malformed = editor.ai_command("profile", "editor_profiler_inspect", &json!({"id":"9"}));
        assert_eq!(malformed["error"]["code"], "invalid_arguments");
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(
                path.clone(),
                ComponentSession::open(&path).unwrap(),
            ),
            input: Default::default(),
            bridge: None,
        };
        host.editor.component = Some(Box::new(editor));
        host.editor.ai_status.paused = true;
        let files = project.files();
        let (bridge, mut response) = crate::bridge::queued_test_bridge(
            json!({"operation":"editor_profiler_inspect","arguments":{}}),
            Instant::now() + Duration::from_secs(5),
        );
        host.bridge = Some(bridge);
        host.service_bridge(&egui::Context::default());
        let answer = response().unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(answer["result"]["revision"], "0");
        assert_eq!(answer["result"]["recording"], false);
        assert_eq!(answer["result"]["frame_count"], 0);
        assert_eq!(answer["result"]["frame"], Value::Null);
        assert_eq!(project.files(), files);
    }

    #[test]
    fn asset_entry_inspect_matches_catalog_rows_and_stays_read_only() {
        use crate::scene_editor::play_checks::suite::tests::Project;

        let project = Project::new();
        project.scene("lookup", None);
        let path = project.root.join("lookup.scene.json");
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path.clone(), session);
        let inspect = |editor: &mut ComponentWorkspace, args| {
            editor.ai_command("session", "asset_entry_inspect", &args)
        };
        #[cfg(any(target_os = "linux", windows))]
        assert_eq!(
            inspect(&mut editor, json!({"asset_id":"ready"}))["error"]["code"],
            "assets_loading"
        );

        let mut store = rot_assets::AssetStore::open(&project.root).unwrap();
        let mesh = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        for (id, source, text) in [
            ("ready", "Assets/ready.obj", mesh),
            ("missing", "Assets/missing.lua", "return {}\n"),
            ("invalid", "Assets/invalid.obj", mesh),
        ] {
            std::fs::write(project.root.join(source), text).unwrap();
            store.import(id, source).unwrap();
        }
        std::fs::remove_file(project.root.join("Assets/missing.lua")).unwrap();
        assert!(store.refresh("missing").is_err());
        std::fs::write(project.root.join("Assets/invalid.obj"), "é".repeat(400)).unwrap();
        assert!(store.refresh("invalid").is_err());
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &[], &[], &[]);
        editor.assets = Some(store);

        // The last accepted catalog still says Ready until an import notices
        // this edit. Inspection itself must neither read nor refresh the file.
        std::fs::remove_file(project.root.join("Assets/ready.obj")).unwrap();
        let files = project.files();
        let page = editor.ai_command("session", "asset_inspect", &json!({}));
        assert_eq!(page["ok"], true, "{page}");
        let page = &page["result"];
        let rows = page["assets"].as_array().unwrap();
        for id in ["ready", "missing", "invalid"] {
            let row = rows.iter().find(|row| row["id"] == id).unwrap();
            let exact = inspect(&mut editor, json!({"asset_id":id}));
            assert_eq!(exact["ok"], true, "{exact}");
            assert_eq!(exact["result"]["asset"], *row);
            assert_eq!(exact["result"]["asset_revision"], page["asset_revision"]);
            assert_eq!(row["status"], id);
            if id == "invalid" {
                assert_eq!(row["diagnostic_truncated"], true);
            }
            #[cfg(target_os = "linux")]
            if id == "missing" {
                assert!(row["source_restore"]["message"].is_string());
            }
        }
        let unknown = inspect(&mut editor, json!({"asset_id":"unregistered"}));
        assert_eq!(unknown["error"]["code"], "asset_not_found");
        assert!(unknown["error"]["message"]
            .as_str()
            .unwrap()
            .contains("asset_inspect"));
        for args in [
            json!({}),
            json!([]),
            json!({"asset_id":30}),
            json!({"asset_id":""}),
            json!({"asset_id":"Assets/ready.obj"}),
            json!({"asset_id":"a".repeat(129)}),
            json!({"asset_id":"ready","offset":"0"}),
        ] {
            assert_eq!(
                inspect(&mut editor, args.clone())["error"]["code"],
                "invalid_arguments",
                "{args}"
            );
        }
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(project.files(), files);

        #[cfg(unix)]
        {
            use crate::scene_editor::{Host, SceneEditor};
            use std::time::{Duration, Instant};

            let mut host = Host {
                editor: SceneEditor::with_component_for_test(
                    path.clone(),
                    ComponentSession::open(&path).unwrap(),
                ),
                input: Default::default(),
                bridge: None,
            };
            host.editor.component = Some(Box::new(editor));
            host.editor.ai_status.paused = true;
            let (bridge, mut response) = crate::bridge::queued_test_bridge(
                json!({"operation":"asset_entry_inspect","arguments":{"asset_id":"ready"}}),
                Instant::now() + Duration::from_secs(5),
            );
            host.bridge = Some(bridge);
            host.service_bridge(&egui::Context::default());
            let answer = response().unwrap();
            assert_eq!(answer["ok"], true, "{answer}");
            let ready = rows.iter().find(|row| row["id"] == "ready").unwrap();
            assert_eq!(answer["result"]["asset"], *ready);
            assert_eq!(project.files(), files);
        }
    }

    #[test]
    fn asset_entry_inspect_reads_an_accepted_model_in_its_own_namespace() {
        use crate::scene_editor::play_checks::suite::tests::Project;

        let project = Project::new();
        project.scene("model-lookup", None);
        let path = project.root.join("model-lookup.scene.json");
        let session = ComponentSession::open(&path).unwrap();
        let prefab = PrefabSource::from_selection(session.scene(), &session.scene().objects[0].id)
            .unwrap()
            .bytes()
            .unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        let id = "lod-rock";
        let source = "Assets/Rock.glb";
        std::fs::write(
            project.root.join(source),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/content/auto-lod/Assets/Rock.glb"
            )),
        )
        .unwrap();
        std::fs::write(
            project.root.join(format!("{source}.rotmeta")),
            r#"{"id":"lod-rock","import_scale":2.0,"lods":[0.5,0.25]}"#,
        )
        .unwrap();
        let prefab_source = "Assets/Rock.prefab";
        editor.prefab_files.insert(
            id.into(),
            rot_assets::PrefabFile::from_bytes(id.into(), prefab_source.into(), prefab.into()),
        );
        let inspect = |editor: &mut ComponentWorkspace, args| {
            editor.ai_command("session", "asset_entry_inspect", &args)
        };
        editor.assets = Some(rot_assets::AssetStore::open(&project.root).unwrap());
        let pending = inspect(&mut editor, json!({"asset_id":id, "kind":"model"}));
        assert_eq!(pending["error"]["code"], "asset_not_found");
        let store = editor.assets.as_mut().unwrap();
        let model = store.import_glb_at(store.revision(), id, source).unwrap();
        let asset_revision = store.revision().to_string();
        let original_revision = editor.session.revision().to_string();

        // An unaccepted change to the source must not replace the model readback.
        std::fs::write(project.root.join(source), b"pending asset source").unwrap();
        let files = project.files();
        let exact = inspect(&mut editor, json!({"asset_id":id, "kind":"model"}));
        assert_eq!(exact["ok"], true, "{exact}");
        assert_eq!(
            exact["result"]["asset"],
            json!({
                "id":id, "kind":"model", "source":source, "hash":model.hash,
                "status":"accepted", "node_count":1, "material_count":1,
                "skin_count":0, "clip_count":0, "import_scale":2.0,
                "lods":[0.5,0.25],
            })
        );
        assert_eq!(exact["result"]["asset_revision"], asset_revision);
        assert_eq!(exact["result"]["session_token"], "session");
        assert_eq!(exact["result"]["revision"], original_revision);
        let untyped = inspect(&mut editor, json!({"asset_id":id}));
        assert_eq!(untyped["result"]["asset"]["kind"], "prefab");
        assert_eq!(untyped["result"]["asset"]["source"], prefab_source);
        let material = inspect(&mut editor, json!({"asset_id":id, "kind":"material"}));
        assert_eq!(material["error"]["code"], "asset_not_found");
        for kind in [Value::Null, json!("Model"), json!("prefab")] {
            let invalid = inspect(&mut editor, json!({"asset_id":id, "kind":kind}));
            assert_eq!(invalid["error"]["code"], "invalid_arguments");
        }
        editor.prefab_files.remove(id);
        let untyped = inspect(&mut editor, json!({"asset_id":id}));
        assert_eq!(untyped["error"]["code"], "asset_not_found");
        assert_eq!(project.files(), files);
        assert_eq!(editor.session.revision().to_string(), original_revision);
    }

    #[test]
    fn asset_entry_inspect_reads_an_exact_model_clip_without_file_fallback() {
        use crate::scene_editor::play_checks::suite::tests::Project;
        use std::fs;

        const WALK_BACK: &str =
            "glb-clip-ef3943390d3647aefd0e7a0574f0f56dc5e5274b3937f889bcb7532e2994ef46";
        let project = Project::new();
        project.scene("clip-lookup", None);
        let path = project.root.join("clip-lookup.scene.json");
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        let mut store = rot_assets::AssetStore::open(&project.root).unwrap();
        let walker = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/content/root-motion/Assets/Walker.glb"
        ));
        fs::create_dir(project.root.join("Assets/Decoy")).unwrap();
        for (id, source) in [
            ("walker", "Assets/Walker.glb"),
            ("walker-decoy", "Assets/Decoy/Walker.glb"),
        ] {
            fs::write(project.root.join(source), walker).unwrap();
            fs::write(
                project.root.join(format!("{source}.rotmeta")),
                json!({"id":id}).to_string(),
            )
            .unwrap();
            store.import_glb_at(store.revision(), id, source).unwrap();
        }
        let decoy_clip = store.model("walker-decoy").unwrap().clips["WalkBack"]
            .id
            .clone();
        assert_ne!(decoy_clip, WALK_BACK);
        fs::write(
            project.root.join("Assets/WalkBack.anim.json"),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/content/animation-clips/Assets/Bob.anim.json"
            )),
        )
        .unwrap();
        fs::write(
            project.root.join("Assets/WalkBack.anim.json.rotmeta"),
            r#"{"id":"walkback-file"}"#,
        )
        .unwrap();
        let (clips, issues) = store.read_project_animation_clips();
        assert!(issues.is_empty(), "{issues:?}");
        editor.animation_clip_files = clips
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        let asset_revision = store.revision().to_string();
        editor.assets = Some(store);
        let files = project.files();

        let inspect = |editor: &mut ComponentWorkspace, args| {
            editor.ai_command("session", "asset_entry_inspect", &args)
        };
        let exact = inspect(
            &mut editor,
            json!({"asset_id":WALK_BACK, "kind":"model_clip"}),
        );
        assert_eq!(exact["ok"], true, "{exact}");
        assert_eq!(
            exact["result"],
            json!({"asset":{
                "id":WALK_BACK, "kind":"model_clip", "model_id":"walker",
                "source":"Assets/Walker.glb", "name":"WalkBack", "duration":1.25,
                "target_count":8, "status":"accepted",
            }, "asset_revision":asset_revision, "session_token":"session", "revision":"0"})
        );
        let decoy = inspect(
            &mut editor,
            json!({"asset_id":decoy_clip, "kind":"model_clip"}),
        );
        assert_eq!(
            decoy["result"]["asset"]["source"],
            "Assets/Decoy/Walker.glb"
        );
        for args in [
            json!({"asset_id":"walkback-file", "kind":"model_clip"}),
            json!({"asset_id":"walker", "kind":"model_clip"}),
            json!({"asset_id":"WalkBack", "kind":"model_clip"}),
            json!({"asset_id":WALK_BACK, "kind":"model"}),
        ] {
            assert_eq!(
                inspect(&mut editor, args)["error"]["code"],
                "asset_not_found"
            );
        }
        let invalid = inspect(
            &mut editor,
            json!({"asset_id":"Assets/Walker.glb", "kind":"model_clip"}),
        );
        assert_eq!(invalid["error"]["code"], "invalid_arguments");

        let editable = |editor: &mut ComponentWorkspace, id| {
            editor.ai_command(
                "session",
                "project_animation_clip_inspect",
                &json!({"clip_id":id}),
            )
        };
        assert_eq!(
            editable(&mut editor, "walkback-file")["result"]["clip_id"],
            "walkback-file"
        );
        assert_eq!(
            editable(&mut editor, WALK_BACK)["error"]["code"],
            "clip_not_found"
        );
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(project.files(), files);
    }

    #[test]
    fn particle_edit_is_validated_and_uses_shared_editor_history() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let mut legacy = Scene::empty("particle-editor");
        legacy
            .objects
            .push(rot_scene::Object::cube("emitter", None));
        let scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut request = json!({
            "expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string(),
            "edits":[{
                "operation":"add", "object_id":"emitter",
                "component":{"id":"sparks","enabled":true,"type":"particle_system",
                    "duration":0.0, "shape":{"type":"box","size":[1.0,2.0,3.0]}}
            }],
        });
        let revision = editor.session.revision();
        let refused = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(editor.session.revision(), revision);
        request["edits"][0]["component"]["duration"] = json!(3.0);
        let accepted = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(accepted["ok"], true, "{accepted}");
        let components = &editor.session.scene().objects[0].components;
        let particle = components.last().unwrap();
        assert_eq!(
            serde_json::to_value(particle).unwrap(),
            request["edits"][0]["component"]
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(Action::Redo);
        assert_eq!(
            editor.session.scene().objects[0]
                .components
                .last()
                .unwrap()
                .id,
            "sparks"
        );
    }

    #[test]
    fn mcp_collision_layers_use_project_names_and_share_history_and_save() {
        use rot_scene::component_scene::PrefabSource;
        use rot_scene::physics_settings::LayerAssignment;

        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let mut legacy = Scene::empty("collision-layers");
        legacy.objects.push(rot_scene::Object::cube("body", None));
        let scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let request = |revision: u64, edits: Value| {
            json!({"expected_session_token":"session","expected_revision":revision.to_string(),
                   "edits":edits})
        };

        let legacy = editor.ai_command("session", "scene_inspect", &json!({}));
        assert_eq!(legacy["result"]["objects"][0]["layer"], "Default");
        assert_eq!(
            legacy["result"]["project_physics"]["layer_names"][0],
            "Default"
        );
        assert_eq!(
            legacy["result"]["project_physics"]["collision_masks"][0],
            u32::MAX
        );

        let directory = editor.startup_project.as_ref().unwrap().clone();
        let observed = directory.observe().unwrap();
        let defaults = observed.physics_settings().unwrap();
        let mut settings = defaults.clone();
        settings
            .set_layer_name(7, Some("Obstacles".into()))
            .unwrap();
        settings.set_layer_name(7, None).unwrap();
        settings
            .set_layer_name(7, Some("Ground Cover".into()))
            .unwrap();
        settings.set_collision(0, 7, false).unwrap();
        observed
            .replace_physics_settings(&defaults, settings.clone())
            .unwrap();

        let before = editor.ai_command("session", "scene_inspect", &json!({}));
        let physics = &before["result"]["project_physics"];
        assert_eq!(physics["layer_names"][7], "Ground Cover");
        assert_eq!(physics["collision_masks"][0], !(1_u32 << 7));
        assert_eq!(physics["collision_masks"][7], !1_u32);
        let continuation = editor.ai_command("session", "scene_inspect", &json!({"offset":"1"}));
        assert!(continuation["result"].get("project_physics").is_none());

        let bad = request(
            0,
            json!([
                {"operation":"set_tags","object_id":"body","tags":["test"]},
                {"operation":"set_layer","object_id":"body","layer":"Obstacles"}
            ]),
        );
        let reply = editor.ai_command("session", "scene_components_edit", &bad);
        assert_eq!(reply["error"]["code"], "layer_not_found", "{reply}");
        assert_eq!(editor.session.scene(), &scene);

        let assign = request(
            0,
            json!([
                {"operation":"set_layer","object_id":"body","layer":"Ground Cover"}
            ]),
        );
        let reply = editor.ai_command("session", "scene_components_edit", &assign);
        assert_eq!(reply["ok"], true, "{reply}");
        let stamped = settings.assignment(7).unwrap();
        assert_ne!(stamped.layer_generation, 0);
        assert_eq!(
            editor.session.scene().objects[0].layer_assignment(),
            stamped
        );
        let stale = editor.ai_command("session", "scene_components_edit", &assign);
        assert_eq!(stale["error"]["code"], "stale_revision", "{stale}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"body"}),
        );
        assert_eq!(inspected["result"]["layer"], "Ground Cover");

        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(Action::Redo);

        let source = PrefabSource::from_selection(editor.session.scene(), "body").unwrap();
        editor
            .session
            .place_prefab(
                editor.session.revision(),
                "floor".into(),
                source.content_hash().unwrap(),
                &source,
                "linked",
                Transform::default(),
                None,
            )
            .unwrap();
        let clear = request(
            editor.session.revision(),
            json!([
                {"operation":"set_layer","object_id":"linked","layer":"Default"}
            ]),
        );
        let reply = editor.ai_command("session", "scene_components_edit", &clear);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            editor.session.scene().prefabs["linked"].parts["body"].layer_override,
            Some(LayerAssignment::default())
        );
        assert!(editor.save());
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(reopened.scene(), editor.session.scene());

        let observed = directory.observe().unwrap();
        let mut reused = settings.clone();
        reused.set_layer_name(7, None).unwrap();
        reused.set_layer_name(7, Some("Pickup".into())).unwrap();
        observed
            .replace_physics_settings(&settings, reused)
            .unwrap();
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"body"}),
        );
        assert_eq!(inspected["result"]["layer"], "Default");
    }

    #[test]
    fn a_bus_low_pass_is_set_and_cleared_through_mcp_with_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("audio-filter")).unwrap())
                .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let edit = |editor: &mut ComponentWorkspace, edit: Value| {
            let observed =
                editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
            editor.ai_command(
                "session",
                "project_audio_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":observed["revision"],
                    "expected_audio_fingerprint":observed["project_audio"]["fingerprint"],
                    "edit":edit,
                }),
            )
        };
        let cutoff = |editor: &ComponentWorkspace| {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == "music")
                .unwrap()
                .low_pass_hz
        };
        let set = edit(
            &mut editor,
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":800}),
        );
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!(cutoff(&editor), Some(800.0));
        let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
        let music = observed["project_audio"]["buses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|bus| bus["id"] == "music")
            .unwrap();
        assert_eq!(
            music["low_pass_hz"], 800.0,
            "an AI app can read it back: {music}"
        );
        editor.command(Action::Undo);
        assert_eq!(cutoff(&editor), None, "one Undo step");
        editor.command(Action::Redo);
        assert_eq!(cutoff(&editor), Some(800.0));

        for (bad, why) in [
            (
                json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":10}),
                "too low",
            ),
            (
                json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":30000}),
                "too high",
            ),
            (
                json!({"action":"set_low_pass", "bus_id":"master", "cutoff_hz":800}),
                "Master",
            ),
            (
                json!({"action":"set_low_pass", "bus_id":"drums", "cutoff_hz":800}),
                "missing bus",
            ),
            (
                json!({"action":"set_low_pass", "bus_id":"music"}),
                "no cutoff given",
            ),
        ] {
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(cutoff(&editor), Some(800.0), "{why}");
        }
        let cleared = edit(
            &mut editor,
            json!({"action":"set_low_pass", "bus_id":"music", "cutoff_hz":null}),
        );
        assert_eq!(cleared["ok"], true, "{cleared}");
        assert_eq!(cutoff(&editor), None);

        // High-pass: its own cutoff, set in one Undo step and refused when wrong.
        let high = |editor: &ComponentWorkspace| {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == "music")
                .unwrap()
                .high_pass_hz
        };
        let set = edit(
            &mut editor,
            json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":300}),
        );
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!((high(&editor), cutoff(&editor)), (Some(300.0), None));
        let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
        let listed = observed["project_audio"]["buses"].to_string();
        assert!(listed.contains("\"high_pass_hz\":300"), "{listed}");
        editor.command(Action::Undo);
        assert_eq!(high(&editor), None, "one Undo step");
        editor.command(Action::Redo);
        for (bad, why) in [
            (
                json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":10}),
                "too low",
            ),
            (
                json!({"action":"set_high_pass", "bus_id":"master", "cutoff_hz":300}),
                "Master",
            ),
            (
                json!({"action":"set_high_pass", "bus_id":"music"}),
                "no cutoff given",
            ),
        ] {
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(high(&editor), Some(300.0), "{why}");
        }
        let cleared = edit(
            &mut editor,
            json!({"action":"set_high_pass", "bus_id":"music", "cutoff_hz":null}),
        );
        assert_eq!(cleared["ok"], true, "{cleared}");
        assert_eq!(high(&editor), None);

        // Reverb: set in one Undo step, read back, and refused when wrong.
        let reverb = |editor: &ComponentWorkspace| {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == "sfx")
                .unwrap()
                .reverb
        };
        let set = edit(
            &mut editor,
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":0.4}),
        );
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!(reverb(&editor), 0.4);
        let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
        let listed = observed["project_audio"]["buses"].to_string();
        assert!(listed.contains("\"reverb\":0.4"), "{listed}");
        editor.command(Action::Undo);
        assert_eq!(reverb(&editor), 0.0, "one Undo step");
        editor.command(Action::Redo);
        for (bad, why) in [
            (
                json!({"action":"set_reverb", "bus_id":"sfx"}),
                "no amount given",
            ),
            (
                json!({"action":"set_reverb", "bus_id":"sfx", "amount":2}),
                "too much",
            ),
            (
                json!({"action":"set_reverb", "bus_id":"sfx", "amount":-1}),
                "negative",
            ),
            (
                json!({"action":"set_reverb", "bus_id":"master", "amount":0.4}),
                "Master",
            ),
        ] {
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(reverb(&editor), 0.4, "{why}");
        }

        // Echo: its own setting, set in one Undo step and refused when wrong.
        let echo = |editor: &ComponentWorkspace| {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == "sfx")
                .unwrap()
                .echo
        };
        let set = edit(
            &mut editor,
            json!({"action":"set_echo", "bus_id":"sfx", "amount":0.3}),
        );
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!((echo(&editor), reverb(&editor)), (0.3, 0.4));
        let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
        let listed = observed["project_audio"]["buses"].to_string();
        assert!(listed.contains("\"echo\":0.3"), "{listed}");
        editor.command(Action::Undo);
        assert_eq!(
            (echo(&editor), reverb(&editor)),
            (0.0, 0.4),
            "one Undo step"
        );
        editor.command(Action::Redo);
        for (bad, why) in [
            (
                json!({"action":"set_echo", "bus_id":"sfx"}),
                "no amount given",
            ),
            (
                json!({"action":"set_echo", "bus_id":"sfx", "amount":2}),
                "too much",
            ),
            (
                json!({"action":"set_echo", "bus_id":"sfx", "amount":-1}),
                "negative",
            ),
            (
                json!({"action":"set_echo", "bus_id":"master", "amount":0.4}),
                "Master",
            ),
        ] {
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(echo(&editor), 0.3, "{why}");
        }
    }

    #[test]
    fn project_audio_edit_tunes_effects_and_sets_an_eq_and_compressor_in_one_undo_step_each() {
        use rot_scene::audio_mixer::{AudioBus, BusCompressor, BusEq};
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("audio-effects")).unwrap())
                .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let edit = |editor: &mut ComponentWorkspace, edit: Value| {
            let observed =
                editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
            editor.ai_command(
                "session",
                "project_audio_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":observed["revision"],
                    "expected_audio_fingerprint":observed["project_audio"]["fingerprint"],
                    "edit":edit,
                }),
            )
        };
        let bus = |editor: &ComponentWorkspace, id: &str| -> AudioBus {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == id)
                .unwrap()
                .clone()
        };
        let untouched = |id: &str, name: &str| AudioBus::new(id, name);

        // Each change is one Undo step, and fields left out are kept.
        let steps = [
            json!({"action":"set_reverb", "bus_id":"sfx", "amount":0.5, "size":0.8}),
            json!({"action":"set_reverb", "bus_id":"sfx", "damping":0.6}),
            json!({"action":"set_echo", "bus_id":"sfx", "time_ms":120, "feedback_db":-3}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"low_db":-6}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":{"high_db":4}}),
            json!({"action":"set_compressor", "bus_id":"master", "compressor":{"ratio":3}}),
        ];
        for step in &steps {
            let done = edit(&mut editor, step.clone());
            assert_eq!(done["ok"], true, "{step}: {done}");
        }
        let sfx = bus(&editor, "sfx");
        assert_eq!(
            [
                sfx.reverb,
                sfx.reverb_size,
                sfx.reverb_damping,
                sfx.echo,
                sfx.echo_ms,
                sfx.echo_feedback_db
            ],
            [0.5, 0.8, 0.6, 0.0, 120.0, -3.0]
        );
        assert_eq!(
            bus(&editor, "music").eq,
            Some(BusEq {
                low_db: -6.0,
                high_db: 4.0,
                ..BusEq::default()
            })
        );
        assert_eq!(
            bus(&editor, "master").compressor,
            Some(BusCompressor {
                ratio: 3.0,
                ..BusCompressor::default()
            })
        );
        let observed = editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone();
        let listed = observed["project_audio"]["buses"].to_string();
        for field in [
            "\"reverb_size\":0.8",
            "\"echo_ms\":120",
            "\"low_db\":-6",
            "\"ratio\":3",
        ] {
            assert!(listed.contains(field), "{field}: {listed}");
        }
        editor.command(Action::Undo);
        assert_eq!(bus(&editor, "master"), untouched("master", "Master"));
        editor.command(Action::Undo);
        assert_eq!(bus(&editor, "music").eq.map(|eq| eq.high_db), Some(0.0));
        editor.command(Action::Undo);
        assert_eq!(bus(&editor, "music"), untouched("music", "Music"));
        editor.command(Action::Redo);

        for (bad, why) in [
            (
                json!({"action":"set_reverb", "bus_id":"sfx"}),
                "no field given",
            ),
            (
                json!({"action":"set_reverb", "bus_id":"sfx", "size":2}),
                "size too large",
            ),
            (
                json!({"action":"set_echo", "bus_id":"sfx", "time_ms":5}),
                "time too short",
            ),
            (
                json!({"action":"set_echo", "bus_id":"sfx", "feedback_db":0}),
                "feedback",
            ),
            (
                json!({"action":"set_reverb", "bus_id":"master", "size":0.8}),
                "Master reverb",
            ),
            (
                json!({"action":"set_echo", "bus_id":"master", "time_ms":100}),
                "Master echo",
            ),
            (
                json!({"action":"set_eq", "bus_id":"music", "eq":{"low_db":30}}),
                "gain",
            ),
            (
                json!({"action":"set_eq", "bus_id":"music", "eq":{"bass":1}}),
                "unknown field",
            ),
            (json!({"action":"set_eq", "bus_id":"music"}), "no eq given"),
            (
                json!({"action":"set_compressor", "bus_id":"master", "compressor":{"ratio":0}}),
                "ratio",
            ),
        ] {
            let before = editor.audio_settings.clone();
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(editor.audio_settings, before, "{why}");
        }

        // Null removes the EQ and the compressor; Master may have both.
        for step in [
            json!({"action":"set_eq", "bus_id":"master", "eq":{}}),
            json!({"action":"set_eq", "bus_id":"music", "eq":null}),
        ] {
            assert_eq!(edit(&mut editor, step.clone())["ok"], true, "{step}");
        }
        assert_eq!(bus(&editor, "master").eq, Some(BusEq::default()));
        assert_eq!(bus(&editor, "music").eq, None);
    }

    #[test]
    fn project_audio_edit_round_trips_a_duck_and_a_snapshot() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("audio-duck")).unwrap())
            .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let inspect = |editor: &mut ComponentWorkspace| {
            editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone()
        };
        let edit = |editor: &mut ComponentWorkspace, edit: Value| {
            let observed = inspect(editor);
            editor.ai_command(
                "session",
                "project_audio_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":observed["revision"],
                    "expected_audio_fingerprint":observed["project_audio"]["fingerprint"],
                    "edit":edit,
                }),
            )
        };
        for step in [
            json!({"action":"add", "bus_id":"voice", "name":"Voice"}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"listen_to":"voice"}}),
            json!({"action":"set_duck", "bus_id":"music", "duck":{"amount_db":14}}),
            json!({"action":"set_volume", "bus_id":"sfx", "volume":0.5}),
            json!({"action":"capture_snapshot", "name":"Calm"}),
            json!({"action":"set_volume", "bus_id":"sfx", "volume":1}),
            json!({"action":"apply_snapshot", "name":"Calm"}),
            json!({"action":"capture_snapshot", "name":"Busy"}),
            json!({"action":"rename_snapshot", "name":"Busy", "new_name":"Loud"}),
            json!({"action":"remove_snapshot", "name":"Loud"}),
        ] {
            let done = edit(&mut editor, step.clone());
            assert_eq!(done["ok"], true, "{step}: {done}");
            // The reply holds the whole of a small mixer.
            let (audio, done) = (&editor.audio_settings, &done["result"]);
            assert_eq!(done["buses"], json!(audio.buses), "{step}");
            assert_eq!(done["snapshots"], json!(audio.snapshots), "{step}");
            assert!(done["next_bus_offset"].is_null() && done["next_snapshot_offset"].is_null());
        }
        // The agent reads back what it wrote, in the file's own form.
        let audio = inspect(&mut editor)["project_audio"].clone();
        let music = audio["buses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|bus| bus["id"] == "music")
            .unwrap()
            .clone();
        assert_eq!(
            music["duck"],
            json!({"listen_to":"voice","threshold_db":-30.0,"amount_db":14.0,"attack_ms":50.0,"release_ms":500.0})
        );
        assert_eq!(
            audio["snapshots"],
            json!([{"name":"Calm","volumes":{"master":1.0,"music":1.0,"sfx":0.5,"ui":1.0,"voice":1.0}}])
        );
        let sfx = |editor: &ComponentWorkspace| {
            editor
                .audio_settings
                .buses
                .iter()
                .find(|bus| bus.id == "sfx")
                .unwrap()
                .volume
        };
        assert_eq!(sfx(&editor), 0.5, "Calm was applied");
        // Shared Undo takes back the removal, then the rename.
        editor.command(Action::Undo);
        assert_eq!(editor.audio_settings.snapshots[1].name, "Loud");
        editor.command(Action::Undo);
        assert_eq!(editor.audio_settings.snapshots[1].name, "Busy");
        for (bad, why) in [
            (
                json!({"action":"apply_snapshot", "name":"Combat"}),
                "unknown",
            ),
            (
                json!({"action":"rename_snapshot", "name":"Busy", "new_name":"calm"}),
                "a clash",
            ),
            (
                json!({"action":"set_duck", "bus_id":"sfx", "duck":{"amount_db":3}}),
                "a new duck without listen_to",
            ),
            (
                json!({"action":"set_duck", "bus_id":"voice", "duck":{"listen_to":"music"}}),
                "a ring",
            ),
            (
                json!({"action":"remove", "bus_id":"voice"}),
                "a listened bus",
            ),
        ] {
            let before = editor.audio_settings.clone();
            let refused = edit(&mut editor, bad);
            assert_eq!(refused["ok"], false, "{why}: {refused}");
            assert_eq!(editor.audio_settings, before, "{why}");
        }

        // With effects: Muffled holds the low-pass, Clear holds none.
        let run = |editor: &mut ComponentWorkspace, step: Value| {
            let done = edit(editor, step.clone());
            assert_eq!(done["ok"], true, "{step}: {done}");
        };
        let music = |editor: &ComponentWorkspace| editor.audio_settings.buses[1].effects();
        let low_pass = |hz: Value| json!({"action":"set_low_pass","bus_id":"music","cutoff_hz":hz});
        run(
            &mut editor,
            json!({"action":"capture_snapshot","name":"Clear","effects":true}),
        );
        run(&mut editor, low_pass(json!(500)));
        run(
            &mut editor,
            json!({"action":"capture_snapshot","name":"Muffled","effects":true}),
        );
        run(
            &mut editor,
            json!({"action":"apply_snapshot","name":"Clear"}),
        );
        assert_eq!(music(&editor).low_pass_hz, None);
        run(
            &mut editor,
            json!({"action":"apply_snapshot","name":"Muffled"}),
        );
        assert_eq!(music(&editor).low_pass_hz, Some(500.0));
        editor.command(Action::Undo);
        assert_eq!(music(&editor).low_pass_hz, None, "one Undo step");
        editor.command(Action::Redo);
        // Left out, an existing snapshot keeps its kind and a new one holds
        // volumes only; false drops the effects.
        run(&mut editor, low_pass(json!(700)));
        run(
            &mut editor,
            json!({"action":"capture_snapshot","name":"Muffled"}),
        );
        let snapshot = |editor: &ComponentWorkspace, name: &str| {
            editor.audio_settings.snapshot(name).unwrap().clone()
        };
        assert_eq!(
            snapshot(&editor, "Muffled").effects["music"].low_pass_hz,
            Some(700.0)
        );
        assert!(!snapshot(&editor, "Calm").holds_effects());
        run(
            &mut editor,
            json!({"action":"capture_snapshot","name":"Calm"}),
        );
        assert!(!snapshot(&editor, "Calm").holds_effects());
        run(
            &mut editor,
            json!({"action":"capture_snapshot","name":"Clear","effects":false}),
        );
        assert!(!snapshot(&editor, "Clear").holds_effects());
        // The agent reads the effects back, an absent filter as null.
        let listed = inspect(&mut editor)["project_audio"]["snapshots"].clone();
        let muffled = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["name"] == "Muffled")
            .unwrap();
        assert_eq!(muffled["effects"]["music"]["low_pass_hz"], 700.0);
        assert!(muffled["effects"]["sfx"]["low_pass_hz"].is_null());

        // Removing a bus takes its values out of every snapshot.
        assert!(snapshot(&editor, "Muffled").effects.contains_key("ui"));
        run(&mut editor, json!({"action":"remove","bus_id":"ui"}));
        let muffled = snapshot(&editor, "Muffled");
        assert!(!muffled.effects.contains_key("ui") && !muffled.volumes.contains_key("ui"));

        // Save and reopen gives the same mixer.
        let saved = editor.audio_settings.clone();
        editor.command(Action::Save);
        drop(editor);
        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        assert_eq!(reopened.audio_settings, saved);
    }

    #[test]
    fn project_audio_of_many_snapshots_is_edited_and_read_within_the_reply_limit() {
        use rot_scene::audio_mixer::{
            AudioBus, AudioSnapshot, BusCompressor, BusDuck, BusEffects, BusEq,
        };
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("audio-many")).unwrap())
            .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        // Ten buses with every effect, and fifty snapshots of them all.
        let before = editor.audio_settings.clone();
        let mut settings = before.clone();
        settings.buses.extend(
            (0..6).map(|index| AudioBus::new(format!("bus-{index}"), format!("Bus {index}"))),
        );
        for bus in &mut settings.buses[1..] {
            bus.set_effects(BusEffects {
                low_pass_hz: Some(812.3),
                high_pass_hz: Some(61.7),
                reverb: 0.3,
                echo: 0.2,
                eq: Some(BusEq::default()),
                compressor: Some(BusCompressor::default()),
                ..BusEffects::default()
            });
            if bus.id != "sfx" {
                bus.duck = Some(BusDuck::under("sfx"));
            }
        }
        settings.snapshots = (0..50)
            .map(|index| AudioSnapshot {
                name: format!("Snapshot {index}"),
                volumes: settings.buses.iter().map(|b| (b.id.clone(), 0.5)).collect(),
                effects: settings
                    .buses
                    .iter()
                    .map(|bus| (bus.id.clone(), bus.effects()))
                    .collect(),
            })
            .collect();
        editor
            .observed_audio()
            .unwrap()
            .replace_audio_settings(&before, settings)
            .unwrap();
        editor.refresh_audio_settings();
        assert_eq!(editor.audio_settings.snapshots.len(), 50);

        // Every reply is one the bridge can send.
        let call = |editor: &mut ComponentWorkspace, op: &str, args: Value| {
            let reply = editor.ai_command("session", op, &args);
            let bytes = serde_json::to_vec(&reply).unwrap().len();
            assert!(
                bytes < rot_support::connection::LIMIT,
                "{op} {args}: {bytes} bytes"
            );
            assert_eq!(reply["ok"], true, "{op} {args}: {reply}");
            reply["result"].clone()
        };
        let scene = call(&mut editor, "scene_inspect", json!({}));
        let capture = |editor: &mut ComponentWorkspace, revision: &Value, fingerprint: &Value| {
            call(
                editor,
                "project_audio_edit",
                json!({
                    "expected_session_token":"session",
                    "expected_revision":revision,
                    "expected_audio_fingerprint":fingerprint,
                    "edit":{"action":"capture_snapshot","name":"Fresh","effects":true},
                }),
            )
        };
        let receipt = capture(
            &mut editor,
            &scene["revision"],
            &scene["project_audio"]["fingerprint"],
        );
        assert_eq!(receipt["buses"].as_array().unwrap().len(), 10);
        assert!(receipt["next_snapshot_offset"].is_string());
        assert_eq!(receipt["snapshot_count"], 51);
        assert_eq!(receipt["bus_count"], 10);
        editor.command(Action::Undo);
        assert_eq!(editor.audio_settings.snapshots.len(), 50, "one Undo step");
        editor.command(Action::Redo);
        assert_eq!(editor.audio_settings.snapshots.len(), 51);

        // The receipt's fingerprint is the next edit's guard, and so is a
        // fresh read's.
        let scene = call(&mut editor, "scene_inspect", json!({}));
        let audio = &scene["project_audio"];
        assert_eq!(audio["fingerprint"], receipt["fingerprint"]);
        let volume = call(
            &mut editor,
            "project_audio_edit",
            json!({
                "expected_session_token":"session",
                "expected_revision":scene["revision"],
                "expected_audio_fingerprint":receipt["fingerprint"],
                "edit":{"action":"set_volume","bus_id":"music","volume":0.25},
            }),
        );
        assert_eq!(volume["buses"][1]["volume"], 0.25);
        assert!(volume["bus"].is_null(), "it is in the list");

        // The first page starts the list, and the pages after it finish it.
        let mut names = Vec::new();
        let mut pages = 0;
        let mut page = call(&mut editor, "scene_inspect", json!({}))["project_audio"].clone();
        assert_eq!(page["buses"].as_array().unwrap().len(), 10);
        loop {
            pages += 1;
            assert_eq!(page["snapshot_count"], 51);
            assert_eq!(page["fingerprint"], volume["fingerprint"]);
            for snapshot in page["snapshots"].as_array().unwrap() {
                let whole: AudioSnapshot = serde_json::from_value(snapshot.clone()).unwrap();
                assert_eq!(Some(&whole), editor.audio_settings.snapshot(&whole.name));
                names.push(whole.name);
            }
            let next = page["next_snapshot_offset"].clone();
            if next.is_null() {
                break;
            }
            page = call(
                &mut editor,
                "project_audio_inspect",
                json!({"snapshot_offset":next}),
            );
            assert!(page["buses"].is_null(), "only the list asked for");
        }
        let all: Vec<_> = editor
            .audio_settings
            .snapshots
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(names, all);
        assert!(pages > 2, "{pages}");

        // Reading more changes nothing, and a wrong offset is refused.
        let revision = editor.session.revision();
        let both = call(&mut editor, "project_audio_inspect", json!({}));
        assert!(both["buses"].is_array() && both["snapshots"].is_array());
        assert_eq!(editor.session.revision(), revision);
        for bad in [
            json!({"snapshot_offset":"52"}),
            json!({"bus_offset":"11"}),
            json!({"snapshot_offset":2}),
            json!({"offset":"0"}),
        ] {
            let refused = editor.ai_command("session", "project_audio_inspect", &bad);
            assert_eq!(refused["error"]["code"], "invalid_arguments", "{bad}");
        }

        // With more buses than any reply holds, the lists are still paged,
        // and a snapshot too large to send says so.
        let before = editor.audio_settings.clone();
        let mut settings = before.clone();
        let one = settings.buses[1].clone();
        settings.buses.extend((0..200).map(|index| AudioBus {
            id: format!("more-{index}"),
            name: format!("More {index}"),
            ..one.clone()
        }));
        settings.snapshots.truncate(3);
        settings.snapshots[1].name = "é".repeat(12_800);
        settings.snapshots[2].name = "Calm".into();
        settings.snapshots[0].effects = settings
            .buses
            .iter()
            .map(|b| (b.id.clone(), b.effects()))
            .collect();
        editor
            .observed_audio()
            .unwrap()
            .replace_audio_settings(&before, settings)
            .unwrap();
        editor.refresh_audio_settings();
        let page = call(&mut editor, "scene_inspect", json!({}))["project_audio"].clone();
        // Its place in the list, and a name cut short where that is what
        // does not fit. The rest can still be read.
        assert_eq!(
            page["snapshots"][0],
            json!({"index":0,"name":"Snapshot 0","too_large":true})
        );
        let long = &page["snapshots"][1];
        assert_eq!(
            (&long["index"], &long["too_large"]),
            (&json!(1), &json!(true))
        );
        assert_eq!(long["name_start"], "é".repeat(64));
        let mut last = page["snapshots"].clone();
        let mut next = page["next_snapshot_offset"].clone();
        for _ in 0..3 {
            if next.is_null() {
                break;
            }
            let page = call(
                &mut editor,
                "project_audio_inspect",
                json!({"snapshot_offset":next}),
            );
            last = page["snapshots"].clone();
            next = page["next_snapshot_offset"].clone();
        }
        assert_eq!(last.as_array().unwrap().last().unwrap()["name"], "Calm");
        // An edit far down the list still answers with its bus.
        let scene = call(&mut editor, "scene_inspect", json!({}));
        let far = call(
            &mut editor,
            "project_audio_edit",
            json!({
                "expected_session_token":"session",
                "expected_revision":scene["revision"],
                "expected_audio_fingerprint":scene["project_audio"]["fingerprint"],
                "edit":{"action":"set_volume","bus_id":"more-199","volume":0.5},
            }),
        );
        assert_eq!(far["bus"]["id"], "more-199");
        assert_eq!(far["bus"]["volume"], 0.5);
        let mut read = page["buses"].as_array().unwrap().len();
        let mut next = page["next_bus_offset"].clone();
        while !next.is_null() {
            let page = call(
                &mut editor,
                "project_audio_inspect",
                json!({"bus_offset":next}),
            );
            read += page["buses"].as_array().unwrap().len();
            next = page["next_bus_offset"].clone();
        }
        assert_eq!(read, 210);
    }

    #[test]
    fn project_audio_edits_share_history_and_reject_crossed_profiles() {
        use rot_scene::component_audio::AudioSource;
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let mut legacy = Scene::empty("audio-settings");
        legacy
            .objects
            .push(rot_scene::Object::cube("speaker", None));
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "source".into(),
            enabled: true,
            kind: Component::AudioSource(AudioSource {
                bus: "ambience".into(),
                ..Default::default()
            }),
        });
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let inspect = |editor: &mut ComponentWorkspace| {
            editor.ai_command("session", "scene_inspect", &json!({}))["result"].clone()
        };
        let request = |observed: &Value, edit: Value| {
            json!({
                "expected_session_token":"session",
                "expected_revision":observed["revision"],
                "expected_audio_fingerprint":observed["project_audio"]["fingerprint"],
                "edit":edit,
            })
        };
        let observed = inspect(&mut editor);
        assert_eq!(observed["project_audio"]["buses"][0]["id"], "master");
        let add = request(
            &observed,
            json!({"action":"add","bus_id":"ambience","name":"Ambience"}),
        );
        assert_eq!(
            editor.ai_command("session", "project_audio_edit", &add)["ok"],
            true
        );
        assert_eq!(
            editor.ai_command("session", "project_audio_edit", &add)["error"]["code"],
            "stale_revision"
        );
        let observed = inspect(&mut editor);
        let rename = request(
            &observed,
            json!({"action":"rename","bus_id":"ambience","name":"Rain"}),
        );
        assert_eq!(
            editor.ai_command("session", "project_audio_edit", &rename)["ok"],
            true
        );
        assert_eq!(editor.audio_settings.buses.last().unwrap().name, "Rain");
        assert_eq!(
            editor.session.scene().objects[0].components[0].kind,
            scene.objects[0].components[0].kind
        );
        editor.command(Action::Undo);
        assert_eq!(editor.audio_settings.buses.last().unwrap().name, "Ambience");
        editor.command(Action::Redo);
        assert_eq!(editor.audio_settings.buses.last().unwrap().name, "Rain");
        let observed = inspect(&mut editor);
        let crossed = editor.startup_project.as_ref().unwrap().observe().unwrap();
        let before = crossed.audio_settings().unwrap();
        let mut after = before.clone();
        after.buses[0].volume = 0.5;
        crossed.replace_audio_settings(&before, after).unwrap();
        let remove = request(&observed, json!({"action":"remove","bus_id":"ambience"}));
        assert_eq!(
            editor.ai_command("session", "project_audio_edit", &remove)["error"]["code"],
            "stale_audio_profile"
        );
        let observed = inspect(&mut editor);
        let remove = request(&observed, json!({"action":"remove","bus_id":"ambience"}));
        assert_eq!(
            editor.ai_command("session", "project_audio_edit", &remove)["ok"],
            true
        );
        assert_eq!(editor.audio_settings.route("ambience"), "master");
        assert_eq!(
            editor.session.scene().objects[0].components[0].kind,
            scene.objects[0].components[0].kind
        );
    }
    #[test]
    fn audio_clip_assignment_uses_audio_revision_and_survives_save_and_reopen() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        std::fs::write(root.join("Assets/tone.wav"), wav).unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let asset_id = assets.infos().next().unwrap().id.clone();
        let revision = assets.revision().to_string();
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("audio-test")).unwrap())
            .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(assets);
        editor
            .create_object(Some("speaker"), "Speaker", None, None, Transform::default())
            .unwrap();
        let mut request = json!({
            "expected_session_token": "session", "expected_revision": editor.session.revision().to_string(),
            "edits": [
                {"operation":"add", "object_id":"speaker", "component":{
                    "id":"emitter", "enabled":true, "type":"audio_source",
                    "clip": asset_id, "looping":true, "spatial_blend":1
                }},
                {"operation":"add", "object_id":"speaker", "component":{
                    "id":"ears", "enabled":true, "type":"audio_listener"
                }}
            ]
        });
        let result = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(result["error"]["code"], "asset_revision_required");
        request["expected_asset_revision"] = json!(revision);
        let result = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(result["ok"], true, "{result}");
        let copy = root.join("reopen.json");
        editor.session.scene().save_new(&copy).unwrap();
        let reopened = ComponentSession::open(&copy).unwrap();
        assert!(reopened
            .scene()
            .sound_asset_references()
            .assets
            .contains(&asset_id));
        assert_eq!(
            reopened.scene().objects[0].components,
            editor.session.scene().objects[0].components
        );
        editor.command(Action::Undo);
        assert!(editor.session.scene().objects[0].components.is_empty());
    }

    #[test]
    fn ui_input_field_is_created_from_the_menu_and_edited_through_mcp_with_undo() {
        use rot_scene::game_ui::{UiInputField, UiRect};
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateUiInputField);
        let created = editor.session.scene().clone();
        assert_eq!(created.objects.len(), 2, "a Canvas and the Input Field");
        let field = created
            .objects
            .iter()
            .find(|object| object.parent.is_some())
            .unwrap();
        assert_eq!(field.name, "Input Field");
        let kinds: Vec<_> = field.components.iter().map(|c| &c.kind).collect();
        assert!(matches!(
            kinds[..],
            [
                Component::UiRect(UiRect {
                    offset_min: [-80.0, -15.0],
                    offset_max: [80.0, 15.0],
                    ..
                }),
                Component::UiImage(_),
                Component::UiInputField(_)
            ]
        ));
        assert_eq!(kinds[2], &Component::UiInputField(UiInputField::default()));
        let (object_id, component_id) = (field.id.clone(), field.components[2].id.clone());
        editor.command(Action::Undo);
        assert!(editor.session.scene().objects.is_empty(), "one Undo step");
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &created);

        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let replace = |value: serde_json::Value| {
            let mut component = json!({"id":component_id, "enabled":true, "type":"ui_input_field"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            json!([{"operation":"replace", "object_id":object_id, "component":component}])
        };
        let changed = edit(
            &mut editor,
            replace(json!({
                "text":"Ada\nLovelace",
                "placeholder":"Your name",
                "max_length":4096,
                "line_type":"multi_line_submit"
            })),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":object_id, "component_id":component_id}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "ui_input_field", "{inspected}");
        assert_eq!(
            (
                &component["text"],
                &component["placeholder"],
                &component["max_length"],
                &component["line_type"]
            ),
            (
                &json!("Ada\nLovelace"),
                &json!("Your name"),
                &json!(4096),
                &json!("multi_line_submit")
            )
        );
        editor.command(Action::Undo);
        assert_eq!(
            editor.session.scene(),
            &created,
            "the edit is one Undo step"
        );
        editor.command(Action::Redo);
        let multiline = editor.session.scene().clone();

        // Out-of-range fields and a second interactive component are refused.
        let revision = editor.session.revision();
        for invalid in [
            json!({"max_length":0}),
            json!({"max_length":UiInputField::MAX_LENGTH + 1}),
            json!({"text":"longer than four", "max_length":4}),
            json!({"text":"two\nlines"}),
            json!({"caret":"end"}),
        ] {
            let refused = edit(&mut editor, replace(invalid));
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let password_multiline = edit(
            &mut editor,
            replace(json!({"content_type":"password","line_type":"multi_line_newline"})),
        );
        assert_eq!(password_multiline["ok"], false, "{password_multiline}");
        assert!(
            password_multiline["error"]["message"]
                .as_str()
                .unwrap()
                .contains("requires Single Line"),
            "{password_multiline}"
        );
        let second = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":object_id,
                "component":{"id":"extra-slider", "enabled":true, "type":"ui_slider"}}]),
        );
        assert_eq!(second["ok"], false, "{second}");
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &multiline);

        let password = edit(
            &mut editor,
            replace(json!({"text":"Practice", "content_type":"password"})),
        );
        assert_eq!(password["ok"], true, "{password}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":object_id, "component_id":component_id}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["text"], "Practice");
        assert_eq!(component["content_type"], "password");
        let saved = editor.session.scene().clone();
        for (operation, expected) in [("scene_undo", &multiline), ("scene_redo", &saved)] {
            let response = editor.ai_command(
                "session",
                operation,
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string()
                }),
            );
            assert_eq!(response["ok"], true, "{response}");
            assert_eq!(editor.session.scene(), expected);
        }
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn ui_slider_is_created_from_the_menu_and_edited_through_mcp_with_undo() {
        use rot_scene::game_ui::{UiRect, UiSlider};
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateUiSlider);
        let created = editor.session.scene().clone();
        assert_eq!(created.objects.len(), 2, "a Canvas and the Slider");
        let slider = created
            .objects
            .iter()
            .find(|object| object.parent.is_some())
            .unwrap();
        assert_eq!(slider.name, "Slider");
        let kinds: Vec<_> = slider.components.iter().map(|c| &c.kind).collect();
        assert!(matches!(
            kinds[..],
            [
                Component::UiRect(UiRect {
                    offset_min: [-80.0, -10.0],
                    offset_max: [80.0, 10.0],
                    ..
                }),
                Component::UiImage(_),
                Component::UiSlider(_)
            ]
        ));
        assert_eq!(kinds[2], &Component::UiSlider(UiSlider::default()));
        let (object_id, component_id) = (slider.id.clone(), slider.components[2].id.clone());
        editor.command(Action::Undo);
        assert!(editor.session.scene().objects.is_empty(), "one Undo step");
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &created);

        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let replace = |value: serde_json::Value| {
            let mut component = json!({"id":component_id, "enabled":true, "type":"ui_slider"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            json!([{"operation":"replace", "object_id":object_id, "component":component}])
        };
        let changed = edit(
            &mut editor,
            replace(json!({"max_value":10, "value":4, "whole_numbers":true, "direction":"up"})),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":object_id, "component_id":component_id}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "ui_slider", "{inspected}");
        assert_eq!(
            (
                &component["max_value"],
                &component["value"],
                &component["direction"]
            ),
            (&json!(10.0), &json!(4.0), &json!("up"))
        );
        let revision = editor.session.revision();
        for invalid in [
            json!({"max_value":10, "value":11}),
            json!({"min_value":3, "max_value":3, "value":3}),
            json!({"fill_color":[2, 0, 0, 1]}),
            json!({"handle":true}),
        ] {
            let refused = edit(&mut editor, replace(invalid));
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let both = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":object_id, "component":{
                "id":"extra-button", "enabled":true, "type":"ui_button"}}]),
        );
        assert_eq!(both["ok"], false, "a Button cannot join a Slider: {both}");
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &created);
    }

    #[test]
    fn a_sprite_is_created_from_the_menu_and_edited_through_mcp_with_undo() {
        use rot_scene::sprite::SpriteRenderer;
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let before = editor.session.scene().clone();
        editor.command(Action::CreateSprite);
        let created = editor.session.scene().clone();
        assert_eq!(created.objects.len(), before.objects.len() + 1);
        let object = created.objects.last().unwrap();
        assert_eq!(object.name, "Sprite");
        assert_eq!(
            object.components[0].kind,
            Component::SpriteRenderer(SpriteRenderer::default())
        );
        let (object_id, component_id) = (object.id.clone(), object.components[0].id.clone());
        let replace = |editor: &mut ComponentWorkspace, fields: Value| {
            let mut component =
                json!({"id":component_id, "enabled":true, "type":"sprite_renderer"});
            component
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":object_id, "component":component}]
                }),
            )
        };
        let stored = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":object_id, "component_id":component_id}))
                .unwrap()["component"]
                .clone()
        };
        let edited = replace(
            &mut editor,
            json!({"size":[2, 3], "color":[1, 0.5, 0.5, 0.8], "flip_x":true, "columns":4,
                "rows":2, "frame":5, "sorting_order":3, "animation":{"fps":8, "last":6}}),
        );
        assert_eq!(edited["ok"], true, "{edited}");
        let component = stored(&mut editor);
        assert_eq!(
            (&component["type"], &component["size"], &component["flip_x"]),
            (&json!("sprite_renderer"), &json!([2.0, 3.0]), &json!(true)),
            "{component}"
        );
        assert_eq!(
            [&component["frame"], &component["sorting_order"]],
            [&json!(5), &json!(3)]
        );
        let animation = &component["animation"];
        assert_eq!(
            [&animation["last"], &animation["looping"]],
            [&json!(6), &json!(true)]
        );
        let revision = editor.session.revision();
        for invalid in [
            json!({"size":[0, 1]}),
            json!({"color":[2, 0, 0, 1]}),
            json!({"texture":"bad id"}),
            json!({"order":3}),
            json!({"columns":2, "rows":2, "frame":4}),
            json!({"sorting_order":40000}),
            json!({"animation":{"fps":0}}),
        ] {
            let refused = replace(&mut editor, invalid.clone());
            assert_eq!(refused["ok"], false, "{invalid}: {refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &created, "one Undo for the edit");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "and one for the creation");
        let catalog = rot_scene::component_catalog::catalog();
        assert!(catalog["sprite_renderer"]["size"].is_object());
    }

    #[test]
    fn a_text_localization_key_is_set_through_mcp_with_one_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateUiText);
        let before = editor.session.scene().clone();
        let (object_id, component_id) = before
            .objects
            .iter()
            .find_map(|object| {
                object.components.iter().find_map(|component| {
                    matches!(component.kind, Component::UiText(_))
                        .then(|| (object.id.clone(), component.id.clone()))
                })
            })
            .unwrap();
        let replace = |editor: &mut ComponentWorkspace, key: Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":object_id, "component":{
                        "id":component_id, "enabled":true, "type":"ui_text", "text":"Play",
                        "key":key}}]
                }),
            )
        };
        let stored = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":object_id, "component_id":component_id}))
                .unwrap()["component"]
                .clone()
        };
        assert_eq!(stored(&mut editor)["key"], "", "no key on a new Text");
        let edited = replace(&mut editor, json!("menu.play"));
        assert_eq!(edited["ok"], true, "{edited}");
        let component = stored(&mut editor);
        assert_eq!(
            (&component["key"], &component["text"]),
            (&json!("menu.play"), &json!("Play"))
        );
        let revision = editor.session.revision();
        for invalid in [json!("k".repeat(129)), json!(7)] {
            let refused = replace(&mut editor, invalid.clone());
            assert_eq!(refused["ok"], false, "{invalid}: {refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        let catalog = rot_scene::component_catalog::catalog();
        assert!(catalog["ui_text"]["key"]
            .to_string()
            .contains("host.locale"));
    }

    #[test]
    fn a_toggle_is_created_from_the_menu_with_its_label_in_one_undo_step() {
        use rot_scene::game_ui::{UiAlignX, UiImage, UiToggle};
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let before = editor.session.scene().clone();
        editor.command(Action::CreateUiToggle);
        let created = editor.session.scene().clone();
        assert_eq!(
            created.objects.len(),
            3,
            "a Canvas, the Toggle and its label"
        );
        let canvas = &created.objects[0];
        assert!(matches!(canvas.components[0].kind, Component::UiCanvas(_)));
        let toggle = created
            .objects
            .iter()
            .find(|object| object.name == "Toggle")
            .unwrap();
        assert_eq!(toggle.parent.as_deref(), Some(canvas.id.as_str()));
        let kinds: Vec<_> = toggle.components.iter().map(|c| &c.kind).collect();
        let Component::UiRect(rect) = kinds[0] else {
            panic!("a Rect Transform first: {kinds:?}");
        };
        assert_eq!((rect.offset_min, rect.offset_max), ([-12.0; 2], [12.0; 2]));
        assert_eq!(kinds[1], &Component::UiImage(UiImage::default()));
        assert_eq!(kinds[2], &Component::UiToggle(UiToggle::default()));
        // The label is its child, to the right of the box and left-aligned.
        let label = created
            .objects
            .iter()
            .find(|object| object.parent.as_deref() == Some(toggle.id.as_str()))
            .unwrap();
        let (Component::UiRect(rect), Component::UiText(text)) =
            (&label.components[0].kind, &label.components[1].kind)
        else {
            panic!("a Rect Transform and Text: {:?}", label.components);
        };
        assert_eq!((rect.anchor_min, rect.anchor_max), ([1.0, 0.0], [1.0, 1.0]));
        assert_eq!(
            (rect.offset_min, rect.offset_max),
            ([8.0, 0.0], [168.0, 0.0])
        );
        assert_eq!(
            (text.text.as_str(), text.align_x),
            ("Toggle", UiAlignX::Left)
        );
        assert_eq!(
            editor
                .selected_index
                .map(|index| created.objects[index].id.as_str()),
            Some(toggle.id.as_str()),
            "the new Toggle is selected"
        );
        created.validate().unwrap();
        // A second one, with the Canvas selected, joins that Canvas.
        editor.select(Some(canvas.id.clone()));
        editor.command(Action::CreateUiToggle);
        let two = editor.session.scene().clone();
        assert_eq!(two.objects.len(), 5, "no second Canvas");
        assert!(editor.save());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &created);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step each");
    }

    #[test]
    fn a_toggle_replaces_a_button_and_is_edited_through_mcp_with_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        // A Canvas with a Button under it; the Button becomes a Toggle.
        editor.command(Action::CreateUiButton);
        let before = editor.session.scene().clone();
        let object = before
            .objects
            .iter()
            .find(|object| object.parent.is_some())
            .unwrap();
        let object_id = object.id.clone();
        let button_id = object
            .components
            .iter()
            .find(|component| matches!(component.kind, Component::UiButton(_)))
            .unwrap()
            .id
            .clone();
        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let toggle = |value: serde_json::Value| {
            let mut component = json!({"id":"mute", "enabled":true, "type":"ui_toggle"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            component
        };
        // A Toggle cannot join the Button; it can take its place in one step.
        let both = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":object_id, "component":toggle(json!({}))}]),
        );
        assert_eq!(both["ok"], false, "{both}");
        let swapped = edit(
            &mut editor,
            json!([
                {"operation":"remove", "object_id":object_id, "component_id":button_id},
                {"operation":"add", "object_id":object_id, "component":toggle(json!({}))}
            ]),
        );
        assert_eq!(swapped["ok"], true, "{swapped}");
        let stored = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":object_id, "component_id":"mute"}))
                .unwrap()["component"]
                .clone()
        };
        let component = stored(&mut editor);
        assert_eq!(
            (
                &component["type"],
                &component["is_on"],
                &component["interactable"]
            ),
            (&json!("ui_toggle"), &json!(false), &json!(true)),
            "{component}"
        );
        let on = edit(
            &mut editor,
            json!([{"operation":"replace", "object_id":object_id,
                "component":toggle(json!({"is_on":true, "check_color":[0.1, 0.8, 0.2, 1.0]}))}]),
        );
        assert_eq!(on["ok"], true, "{on}");
        assert_eq!(stored(&mut editor)["is_on"], true);
        // A group is stored, and read back by the Inspector's own reader.
        let grouped = edit(
            &mut editor,
            json!([{"operation":"replace", "object_id":object_id,
                "component":toggle(json!({"is_on":true, "check_color":[0.1, 0.8, 0.2, 1.0],
                    "group":"difficulty"}))}]),
        );
        assert_eq!(grouped["ok"], true, "{grouped}");
        assert_eq!(stored(&mut editor)["group"], "difficulty");
        editor.command(Action::Undo);
        assert_eq!(stored(&mut editor)["group"], "", "one Undo step");
        let revision = editor.session.revision();
        for invalid in [
            json!({"check_color":[2, 0, 0, 1]}),
            json!({"is_on":"yes"}),
            json!({"value":1}),
            json!({"group":"g".repeat(65)}),
            json!({"group":" difficulty"}),
        ] {
            let refused = edit(
                &mut editor,
                json!([{"operation":"replace", "object_id":object_id, "component":toggle(invalid)}]),
            );
            assert_eq!(refused["ok"], false, "{refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(stored(&mut editor)["is_on"], false, "one Undo per edit");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "the swap was one step");
        let catalog = rot_scene::component_catalog::catalog();
        assert!(catalog["ui_toggle"]["is_on"].is_object());
    }

    #[test]
    fn layout_group_is_added_and_edited_through_mcp_with_undo() {
        use rot_scene::game_ui::{UiChildAlign, UiLayout, UiLayoutDirection};
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        // A Canvas with a Button under it; the Button's object becomes the panel.
        editor.command(Action::CreateUiButton);
        let panel = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.parent.is_some())
            .unwrap()
            .id
            .clone();
        let before = editor.session.scene().clone();
        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let group = |value: serde_json::Value| {
            let mut component = json!({"id":"panel-layout", "enabled":true, "type":"ui_layout"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            component
        };
        let added = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":panel, "component":group(json!({
                "direction":"horizontal", "spacing":12, "padding":[4, 8, 4, 8],
                "child_align":"center"}))}]),
        );
        assert_eq!(added["ok"], true, "{added}");
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::UiLayout(layout) => Some(layout.clone()),
                    _ => None,
                })
        };
        assert_eq!(
            stored(&editor),
            Some(UiLayout {
                direction: UiLayoutDirection::Horizontal,
                spacing: 12.0,
                padding: [4.0, 8.0, 4.0, 8.0],
                child_align: UiChildAlign::Center,
                ..UiLayout::default()
            })
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);
        // The same group as a grid, in one more Undo step.
        let row = editor.session.scene().clone();
        let gridded = edit(
            &mut editor,
            json!([{"operation":"replace", "object_id":panel, "component":group(json!({
                "direction":"grid", "columns":4, "cell_size":[64, 48], "spacing":6}))}]),
        );
        assert_eq!(gridded["ok"], true, "{gridded}");
        assert_eq!(
            stored(&editor),
            Some(UiLayout {
                direction: UiLayoutDirection::Grid,
                spacing: 6.0,
                columns: 4,
                cell_size: [64.0, 48.0],
                ..UiLayout::default()
            })
        );
        editor.command(Action::Undo);
        assert_eq!(
            editor.session.scene(),
            &row,
            "the grid edit is one Undo step"
        );
        editor.command(Action::Redo);
        let revision = editor.session.revision();
        for invalid in [
            json!({"direction":"diagonal"}),
            json!({"spacing":20000}),
            json!({"padding":[0, -1, 0, 0]}),
            json!({"padding":[0, 0, 0]}),
            json!({"wrap":true}),
            json!({"direction":"grid", "columns":0}),
            json!({"direction":"grid", "columns":65}),
            json!({"direction":"grid", "cell_size":[0, 40]}),
            json!({"direction":"grid", "cell_size":[40]}),
        ] {
            let refused = edit(
                &mut editor,
                json!([{"operation":"replace", "object_id":panel, "component":group(invalid)}]),
            );
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let second = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":panel, "component":{
                "id":"panel-layout-2", "enabled":true, "type":"ui_layout"}}]),
        );
        assert_eq!(second["ok"], false, "one group per object: {second}");
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn joint_motor_is_added_and_edited_through_mcp_with_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("joints")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let call = |editor: &mut ComponentWorkspace, op: &str, mut args: serde_json::Value| {
            args["expected_session_token"] = json!("session");
            args["expected_revision"] = json!(editor.session.revision().to_string());
            editor.ai_command("session", op, &args)
        };
        let created = call(
            &mut editor,
            "scene_create",
            json!({"object_id":"wheel", "name":"Wheel"}),
        );
        assert_eq!(created["ok"], true, "{created}");
        let body = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"wheel", "component":{
                "id":"wheel-body", "enabled":true, "type":"rigid_body", "body_type":"dynamic"}}]}),
        );
        assert_eq!(body["ok"], true, "{body}");
        let before = editor.session.scene().clone();
        let joint = |value: serde_json::Value| {
            let mut component = json!({"id":"wheel-joint", "enabled":true, "type":"joint"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            component
        };
        let added = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"wheel", "component":joint(json!({
                "kind":"hinge", "axis":[0, 0, 1],
                "motor":{"target_velocity":-4, "max_force":80}}))}]}),
        );
        assert_eq!(added["ok"], true, "{added}");
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Joint { motor, .. } => Some(*motor),
                    _ => None,
                })
        };
        let motor = stored(&editor).unwrap().unwrap();
        assert_eq!((motor.target_velocity, motor.max_force), (-4.0, 80.0));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"wheel", "component_id":"wheel-joint"}),
        );
        assert_eq!(
            inspected["result"]["component"]["motor"],
            json!({"target_velocity":-4.0, "max_force":80.0}),
            "{inspected}"
        );

        let revision = editor.session.revision();
        for invalid in [
            json!({"kind":"ball", "motor":{"target_velocity":1, "max_force":1}}),
            json!({"kind":"hinge", "motor":{"target_velocity":20000, "max_force":1}}),
            json!({"kind":"hinge", "motor":{"target_velocity":1, "max_force":-1}}),
            json!({"kind":"hinge", "motor":{"target_velocity":1}}),
            json!({"kind":"hinge", "motor":{"target_velocity":1, "max_force":1, "servo":true}}),
        ] {
            let refused = call(
                &mut editor,
                "scene_components_edit",
                json!({"edits":[{"operation":"replace", "object_id":"wheel",
                    "component":joint(invalid)}]}),
            );
            assert_eq!(refused["ok"], false, "{refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        // Clearing the motor is an ordinary edit.
        let cleared = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"replace", "object_id":"wheel",
                "component":joint(json!({"kind":"hinge", "axis":[0, 0, 1], "motor":null}))}]}),
        );
        assert_eq!(cleared["ok"], true, "{cleared}");
        assert_eq!(stored(&editor), Some(None));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn timeline_is_added_and_edited_through_mcp_with_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("timeline")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let call = |editor: &mut ComponentWorkspace, op: &str, mut args: serde_json::Value| {
            args["expected_session_token"] = json!("session");
            args["expected_revision"] = json!(editor.session.revision().to_string());
            editor.ai_command("session", op, &args)
        };
        for (id, name) in [("door", "Door"), ("lift", "Lift"), ("director", "Director")] {
            let created = call(
                &mut editor,
                "scene_create",
                json!({"object_id":id, "name":name}),
            );
            assert_eq!(created["ok"], true, "{created}");
        }
        let before = editor.session.scene().clone();
        let timeline = |value: serde_json::Value| {
            let mut component =
                json!({"id":"director-timeline", "enabled":true, "type":"timeline"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            component
        };
        let tracks = json!([
            {"target":"door", "keys":[
                {"time":0, "translation":[0, 0, 0], "ease":"curve", "curve":[0.34, 1.56, 0.64, 1]},
                {"time":2, "translation":[0, 3, 0], "ease":"smooth"}]},
            {"target":"lift", "keys":[{"time":1, "rotation":[0, 1.5, 0], "scale":[2, 2, 2]}]}
        ]);
        let added = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"director",
                "component":timeline(json!({"duration":2, "looping":true, "tracks":tracks,
                    "events":[{"time":2, "name":"shut"}, {"time":0.5, "name":"creak"}]}))}]}),
        );
        assert_eq!(added["ok"], true, "{added}");
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::Timeline(timeline) => Some(timeline.clone()),
                    _ => None,
                })
        };
        let made = stored(&editor).unwrap();
        assert_eq!(
            (made.duration, made.looping, made.tracks.len()),
            (2.0, true, 2)
        );
        assert_eq!(made.tracks[0].keys[1].translation, [0.0, 3.0, 0.0]);
        assert_eq!(made.tracks[0].keys[0].curve, Some([0.34, 1.56, 0.64, 1.0]));
        let events: Vec<_> = made
            .events
            .iter()
            .map(|event| (event.time, event.name.as_str()))
            .collect();
        assert_eq!(events, [(2.0, "shut"), (0.5, "creak")], "in authored order");
        assert_eq!(made.tracks[1].keys[0].scale, [2.0; 3]);
        assert_eq!(
            made.tracks[0].keys[0].scale, [1.0; 3],
            "scale defaults to one"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);

        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"director", "component_id":"director-timeline"}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "timeline", "{inspected}");
        assert_eq!(component["tracks"][0]["keys"][1]["ease"], "smooth");
        assert_eq!(component["tracks"][0]["keys"][0]["ease"], "curve");
        assert_eq!(
            serde_json::from_value::<[f32; 4]>(component["tracks"][0]["keys"][0]["curve"].clone())
                .unwrap(),
            [0.34, 1.56, 0.64, 1.0]
        );
        assert!(component["tracks"][0]["keys"][1].get("curve").is_none());
        assert_eq!(component["tracks"][1]["target"], "lift");
        assert_eq!(
            component["events"],
            json!([{"time":2.0, "name":"shut"}, {"time":0.5, "name":"creak"}])
        );

        let revision = editor.session.revision();
        for invalid in [
            json!({"duration":0}),
            json!({"duration":2, "tracks":[{"target":"gate", "keys":[{"time":0}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[{"time":1}, {"time":1}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[{"time":3}]}]}),
            json!({"duration":2, "tracks":[
                {"target":"door", "keys":[{"time":0}]}, {"target":"door", "keys":[{"time":1}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[{"time":0, "ease":"bounce"}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[
                {"time":0, "ease":"curve", "curve":[1.5, 0, 1, 1]}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[
                {"time":0, "ease":"smooth", "curve":[0.5, 0, 0.5, 1]}]}]}),
            json!({"duration":2, "tracks":[{"target":"door", "keys":[{"time":0, "ease":"curve"}]}]}),
            json!({"curve":"linear"}),
            json!({"duration":2, "events":[{"time":2.5, "name":"late"}]}),
            json!({"duration":2, "events":[{"time":1, "name":""}]}),
            json!({"duration":2, "events":[{"time":1}]}),
            json!({"duration":2, "events":[{"time":1, "name":"a", "volume":1}]}),
        ] {
            let refused = call(
                &mut editor,
                "scene_components_edit",
                json!({"edits":[{"operation":"replace", "object_id":"director",
                    "component":timeline(invalid)}]}),
            );
            assert_eq!(refused["ok"], false, "{refused}");
        }
        assert_eq!(editor.session.revision(), revision);

        // Deleting an object a track targets takes that track with it, as
        // one Undo step, and leaves the other track.
        let whole = editor.session.scene().clone();
        let deleted = call(&mut editor, "scene_delete", json!({"object_id":"door"}));
        assert_eq!(deleted["ok"], true, "{deleted}");
        let left = stored(&editor).unwrap();
        assert_eq!(left.tracks.len(), 1);
        assert_eq!(left.tracks[0].target, "lift");
        assert_eq!(left.events.len(), 2);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &whole, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn nav_agent_is_added_and_edited_through_mcp_with_undo() {
        use rot_scene::navigation::NavAgent;
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("nav")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let created = editor.ai_command(
            "session",
            "scene_create",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"walker",
                "name":"Walker",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let before = editor.session.scene().clone();

        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let agent = |operation: &str, value: serde_json::Value| {
            let mut component = json!({"id":"walker-nav", "enabled":true, "type":"nav_agent"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            json!([{"operation":operation, "object_id":"walker", "component":component}])
        };
        let added = edit(&mut editor, agent("add", json!({})));
        assert_eq!(added["ok"], true, "{added}");
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::NavAgent(agent) => Some(agent.clone()),
                    _ => None,
                })
        };
        assert_eq!(stored(&editor), Some(NavAgent::default()));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);

        let changed = edit(
            &mut editor,
            agent(
                "replace",
                json!({"speed":6, "stopping_distance":0.5, "radius":0.3}),
            ),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"walker", "component_id":"walker-nav"}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "nav_agent", "{inspected}");
        assert_eq!(
            (
                &component["speed"],
                &component["stopping_distance"],
                &component["max_slope_degrees"]
            ),
            (&json!(6.0), &json!(0.5), &json!(45.0))
        );
        let revision = editor.session.revision();
        for invalid in [
            json!({"speed":-1}),
            json!({"radius":0}),
            json!({"max_slope_degrees":90}),
            json!({"height":2}),
        ] {
            let refused = edit(&mut editor, agent("replace", invalid));
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let second = edit(
            &mut editor,
            json!([{"operation":"add", "object_id":"walker", "component":{
                "id":"walker-nav-2", "enabled":true, "type":"nav_agent"}}]),
        );
        assert_eq!(second["ok"], false, "one Nav Agent per object: {second}");
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(stored(&editor), Some(NavAgent::default()));
    }

    #[test]
    fn lua_asset_can_attach_to_an_empty_object() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(
            root.join("Assets/game.lua"),
            "return {on_start = function() end}",
        )
        .unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let script = assets.infos().next().unwrap().id.clone();
        let asset_revision = assets.revision().to_string();
        let path = root.join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("test")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(assets);
        editor
            .create_object(Some("game"), "Game", None, None, Transform::default())
            .unwrap();
        let added = editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":asset_revision,
                "edits":[{
                    "operation":"add", "object_id":"game",
                    "component":{
                        "id":"game-script", "enabled":true, "type":"script", "source_kind":"asset",
                        "binding":{"object_id":"game", "source_id":script, "enabled":true, "properties":{}}
                    }
                }]
            }),
        );
        assert_eq!(added["ok"], true, "{added}");
        let game = &editor.session.scene().objects[0];
        assert!(matches!(
            game.components.as_slice(),
            [ComponentInstance {
                kind: Component::Script { .. },
                ..
            }]
        ));
        editor.command(Action::Undo);
        assert!(editor.session.scene().objects[0].components.is_empty());
    }

    #[test]
    fn script_replace_keeps_omitted_movement_and_can_explicitly_clear() {
        use rot_scene::component_scene::ScriptMovement;
        let scene = rot_scene::component_scene::ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        let mut object = scene.objects[0].clone();
        let mut component: ComponentInstance = serde_json::from_value(json!({
            "id":"driver","enabled":true,"type":"script","source_kind":"asset",
            "movement":"kinematic_sphere",
            "binding":{"object_id":object.id,"source_id":"drive","enabled":true,"properties":{}}
        }))
        .unwrap();
        object.components.push(component.clone());
        let Component::Script { movement, .. } = &mut component.kind else {
            unreachable!()
        };
        *movement = ScriptMovement::Ordinary;
        for explicit in [false, true] {
            ComponentEdit::Replace {
                object_id: object.id.clone(),
                component: component.clone(),
            }
            .apply(&mut object, explicit, false, false)
            .unwrap();
            assert!(
                matches!(object.components.last().unwrap().kind, Component::Script {movement,..}
                if movement == if explicit { ScriptMovement::Ordinary } else { ScriptMovement::KinematicSphere })
            );
        }
    }

    #[test]
    fn script_property_list_inspection_reports_declared_edit_operations() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(
            root.join("Assets/lists.lua"),
            r#"return { properties = {
                lines = { "Default", "Next" },
                steps = { "number", 1, 2.5 },
                stops = { "object" },
                assets = { "asset" },
                prefabs = { "prefab" },
                scenes = { "scene" },
                target = "object",
            } }"#,
        )
        .unwrap();
        let (assets, issues) = rot_assets::AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let path = root.join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let id = scene.objects[0].id.clone();
        let overrides = json!({
            "lines":{"type":"text_list","value":["Changed"]},
            "steps":{"type":"number","value":9.0},
            "stops":{"type":"object_list","value":[id,null]},
            "target":{"type":"object_list","value":[]},
        });
        scene.objects[0].components.push(serde_json::from_value(json!({
            "id":"lists", "enabled":true, "type":"script", "source_kind":"asset",
            "binding":{"object_id":id,"enabled":true,"source_id":assets.infos().next().unwrap().id,
                "properties":overrides}
        })).unwrap());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(assets);
        let revision = editor.session.revision();

        let overview = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":id}),
        );
        assert_eq!(overview["ok"], true, "{overview}");
        assert!(overview["result"].get("script_properties").is_none());
        let detail = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":id,"component_id":"lists"}),
        );
        assert_eq!(detail["ok"], true, "{detail}");
        let result = &detail["result"];
        assert_eq!(result["component"]["binding"]["properties"], overrides);
        let fields = result["script_properties"]
            .as_array()
            .expect("Lua property declarations");
        let row = |name| fields.iter().find(|field| field["name"] == name).unwrap();
        assert_eq!(fields.len(), 7);
        assert_eq!(
            row("lines"),
            &json!({"name":"lines","default":{"type":"text_list","value":["Default","Next"]},
            "value":overrides["lines"],"overridden":true,"edit":{"operation":"set_script_text_list"}})
        );
        assert_eq!(
            row("steps"),
            &json!({"name":"steps","default":{"type":"number_list","value":[1.0,2.5]},
            "value":{"type":"number_list","value":[1.0,2.5]},"overridden":false,"edit":{"operation":"set_script_number"}})
        );
        for (name, reference_kind, ty) in [
            ("stops", "object", "object_list"),
            ("assets", "asset", "asset_list"),
            ("prefabs", "prefab", "prefab_list"),
            ("scenes", "scene", "scene_list"),
        ] {
            let default = json!({"type":ty,"value":[]});
            let current = overrides.get(name);
            assert_eq!(
                row(name),
                &json!({"name":name,"default":default,"value":current.unwrap_or(&default),
                "overridden":current.is_some(),"edit":{"operation":"set_script_reference","reference_kind":reference_kind}})
            );
        }
        assert_eq!(
            row("target"),
            &json!({"name":"target","default":{"type":"object_ref","value":null},
            "value":{"type":"object_ref","value":null},"overridden":false})
        );
        assert!(result["list_property_guidance"]
            .as_str()
            .unwrap()
            .contains("arguments.operation"));
        assert_eq!(editor.session.revision(), revision);
    }

    #[test]
    fn a_script_text_list_is_edited_through_mcp_with_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let id = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(json!({
                "id":"talk", "enabled":true, "type":"script", "source_kind":"asset",
                "binding":{"object_id":id, "enabled":true, "source_id":"talk-lua",
                    "properties":{
                        "lines":{"type":"text_list", "value":["Hello", "Mind the gap"]},
                        "title":{"type":"text", "value":"Guide"}
                    }}
            }))
            .unwrap(),
        );
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let set = |editor: &mut ComponentWorkspace, operation: &str, name: &str, value: Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":operation, "object_id":id, "component_id":"talk",
                        "name":name, "value":value}]
                }),
            )
        };
        let lines = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":id, "component_id":"talk"}))
                .unwrap()["component"]["binding"]["properties"]["lines"]
                .clone()
        };
        let edited = set(
            &mut editor,
            "set_script_text_list",
            "lines",
            json!(["Hello", "Mind the gap", "Goodbye"]),
        );
        assert_eq!(edited["ok"], true, "{edited}");
        assert_eq!(
            lines(&mut editor),
            json!({"type":"text_list", "value":["Hello", "Mind the gap", "Goodbye"]})
        );
        // A list is not text, and text is not a list.
        let revision = editor.session.revision();
        for (operation, name, value) in [
            ("set_script_text", "lines", json!("one line")),
            ("set_script_text_list", "title", json!(["a"])),
            ("set_script_text_list", "lines", json!(["ok", 2])),
            ("set_script_text_list", "lines", json!("not a list")),
        ] {
            let refused = set(&mut editor, operation, name, value.clone());
            assert_eq!(
                refused["ok"], false,
                "{operation} {name} {value}: {refused}"
            );
        }
        assert_eq!(editor.session.revision(), revision);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn particle_drag_is_set_through_mcp_with_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let id = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(json!({"id":"smoke", "enabled":true, "type":"particle_system"}))
                .unwrap(),
        );
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let replace = |editor: &mut ComponentWorkspace, drag: Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":id, "component":{
                        "id":"smoke", "enabled":true, "type":"particle_system", "drag":drag}}]
                }),
            )
        };
        let stored = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":id, "component_id":"smoke"}))
                .unwrap()["component"]
                .clone()
        };
        assert!(
            stored(&mut editor).get("drag").is_none(),
            "none in a new system"
        );
        let edited = replace(&mut editor, json!(1.5));
        assert_eq!(edited["ok"], true, "{edited}");
        assert_eq!(stored(&mut editor)["drag"], 1.5);
        // A force is stored beside it, and refused out of range.
        let force = |editor: &mut ComponentWorkspace, force: Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":id, "component":{
                        "id":"smoke", "enabled":true, "type":"particle_system", "drag":1.5,
                        "force":force}}]
                }),
            )
        };
        assert!(stored(&mut editor).get("force").is_none(), "none yet");
        let pushed = force(&mut editor, json!([2.0, 0.5, 0.0]));
        assert_eq!(pushed["ok"], true, "{pushed}");
        assert_eq!(stored(&mut editor)["force"], json!([2.0, 0.5, 0.0]));
        for invalid in [json!([0, 2000, 0]), json!([1, 2]), json!(3)] {
            let refused = force(&mut editor, invalid.clone());
            assert_eq!(refused["ok"], false, "{invalid}: {refused}");
        }
        editor.command(Action::Undo);
        assert!(stored(&mut editor).get("force").is_none(), "one Undo step");
        let revision = editor.session.revision();
        for invalid in [json!(-1), json!(101), json!("thick")] {
            let refused = replace(&mut editor, invalid.clone());
            assert_eq!(refused["ok"], false, "{invalid}: {refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo step");
        let catalog = rot_scene::component_catalog::catalog();
        assert!(catalog["particle_system"]["drag"].is_object());
    }

    #[test]
    fn particle_collision_is_set_through_mcp_with_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let id = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(
                json!({"id":"sparks", "enabled":true, "type":"particle_system"}),
            )
            .unwrap(),
        );
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let replace = |editor: &mut ComponentWorkspace, collision: Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":id, "component":{
                        "id":"sparks", "enabled":true, "type":"particle_system",
                        "collision":collision}}]
                }),
            )
        };
        let stored = |editor: &mut ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":id, "component_id":"sparks"}))
                .unwrap()["component"]["collision"]
                .clone()
        };
        assert_eq!(stored(&mut editor), Value::Null, "off in a new system");
        let edited = replace(&mut editor, json!({"bounce":0.8}));
        assert_eq!(edited["ok"], true, "{edited}");
        assert_eq!(
            stored(&mut editor),
            json!({"bounce":0.8f32, "lifetime_loss":0.0, "radius_scale":1.0})
        );
        let revision = editor.session.revision();
        for invalid in [
            json!({"bounce":1.5}),
            json!({"lifetime_loss":-0.1}),
            json!({"radius_scale":2.0}),
            json!({"radius":1.0}),
        ] {
            let refused = replace(&mut editor, invalid.clone());
            assert_eq!(refused["ok"], false, "{invalid}: {refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        let catalog = rot_scene::component_catalog::catalog();
        assert!(catalog["particle_system"]["collision"]
            .to_string()
            .contains("lifetime_loss"));
    }

    #[test]
    fn a_spinning_trailing_spark_is_built_through_mcp_with_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut legacy = Scene::empty("sparks");
        legacy
            .objects
            .push(rot_scene::Object::cube("emitter", None));
        let scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let spark = json!({
            "id":"sparks", "enabled":true, "type":"particle_system",
            "start_rotation":[0.0, 360.0], "spin":[180.0, 360.0],
            "random_spin_direction":true,
            "sheet_columns":2, "sheet_rows":2, "sheet_mode":"random",
            "trail":{"time":0.4, "width":0.3}
        });
        let edit = |editor: &mut ComponentWorkspace, operation: &str, component: &Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":operation, "object_id":"emitter",
                        "component":component}]
                }),
            )
        };
        let revision = editor.session.revision();
        for (field, invalid) in [
            ("sheet_columns", json!(0)),
            ("sheet_rows", json!(300)),
            ("sheet_frame_rate", json!(0.0)),
            ("sheet_mode", json!("pingpong")),
            ("start_rotation", json!([90.0, 0.0])),
            ("spin", json!([0.0, 40_000.0])),
            ("trail", json!({"time":20.0})),
            ("trail", json!({"width":0.0})),
            ("trail", json!({"length":1.0})),
        ] {
            let mut component = spark.clone();
            component[field] = invalid.clone();
            let refused = edit(&mut editor, "add", &component);
            assert_eq!(refused["ok"], false, "{field} {invalid}: {refused}");
        }
        let mut component = spark.clone();
        component["sheet_columns"] = json!(32);
        component["sheet_rows"] = json!(16);
        let refused = edit(&mut editor, "add", &component);
        assert!(
            refused.to_string().contains("sheet"),
            "more than 256 frames: {refused}"
        );
        assert_eq!(editor.session.revision(), revision);

        let added = edit(&mut editor, "add", &spark);
        assert_eq!(added["ok"], true, "{added}");
        let stored = editor
            .inspect_components(&json!({"object_id":"emitter", "component_id":"sparks"}))
            .unwrap()["component"]
            .clone();
        assert_eq!(stored["spin"], json!([180.0, 360.0]));
        assert_eq!(stored["sheet_mode"], "random");
        assert_eq!(
            stored["trail"],
            json!({"time":0.4f32, "width":0.3f32, "fade":true}),
            "the trail's unset fields take their defaults"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"random_spin_direction\": true"), "{saved}");
        assert!(
            !saved.contains("sheet_frame_rate"),
            "defaults stay out of the file"
        );

        // Turning the trail off again is one replace.
        let mut off = spark.clone();
        off["trail"] = Value::Null;
        let replaced = edit(&mut editor, "replace", &off);
        assert_eq!(replaced["ok"], true, "{replaced}");
        let catalog = rot_scene::component_catalog::catalog();
        for field in ["sheet_columns", "sheet_mode", "spin", "trail"] {
            assert!(catalog["particle_system"][field].is_object(), "{field}");
        }
    }

    #[test]
    fn a_rocket_with_noise_and_a_burst_is_built_through_mcp_with_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut legacy = Scene::empty("fireworks");
        for id in ["rocket", "burst"] {
            legacy.objects.push(rot_scene::Object::cube(id, None));
        }
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        let burst = scene
            .objects
            .iter()
            .position(|object| object.id == "burst")
            .unwrap();
        scene.objects[burst].components.push(
            serde_json::from_value(
                json!({"id":"burst-system", "enabled":true, "type":"particle_system"}),
            )
            .unwrap(),
        );
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let rocket = json!({
            "id":"rocket-system", "enabled":true, "type":"particle_system",
            "noise":{"strength":2.0, "scroll_speed":0.5},
            "sub_emitters":[{"target":"burst", "count":40}]
        });
        let edit = |editor: &mut ComponentWorkspace, object: &str, component: &Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"add", "object_id":object, "component":component}]
                }),
            )
        };
        let revision = editor.session.revision();
        for (field, invalid) in [
            ("noise", json!({"strength":-1.0})),
            ("noise", json!({"frequency":0.0})),
            ("noise", json!({"scroll_speed":500.0})),
            ("noise", json!({"octaves":3})),
            ("sub_emitters", json!([{"target":"missing"}])),
            ("sub_emitters", json!([{"target":"rocket"}])),
            ("sub_emitters", json!([{"target":"burst", "count":0}])),
            (
                "sub_emitters",
                json!([{"target":"burst", "trigger":"birth"}]),
            ),
            (
                "sub_emitters",
                json!([{"target":"burst", "inherit_color":true}]),
            ),
            (
                "sub_emitters",
                Value::Array(vec![json!({"target":"burst"}); 5]),
            ),
        ] {
            let mut component = rocket.clone();
            component[field] = invalid.clone();
            let refused = edit(&mut editor, "rocket", &component);
            assert_eq!(refused["ok"], false, "{field} {invalid}: {refused}");
        }
        assert_eq!(editor.session.revision(), revision);

        let added = edit(&mut editor, "rocket", &rocket);
        assert_eq!(added["ok"], true, "{added}");
        let stored = editor
            .inspect_components(&json!({"object_id":"rocket", "component_id":"rocket-system"}))
            .unwrap()["component"]
            .clone();
        assert_eq!(
            stored["noise"],
            json!({"strength":2.0, "frequency":0.5, "scroll_speed":0.5}),
            "unset noise fields take their defaults"
        );
        assert_eq!(
            stored["sub_emitters"],
            json!([{"trigger":"death", "target":"burst", "count":40}])
        );
        // The burst cannot target the rocket back: that is a cycle.
        let refused = editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[{"operation":"replace", "object_id":"burst", "component":
                    {"id":"burst-system", "enabled":true, "type":"particle_system",
                     "sub_emitters":[{"target":"rocket"}]}}]
            }),
        );
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused.to_string().contains("lead back"), "{refused}");

        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo step");
        editor.command(Action::Redo);
        assert!(editor.save());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"sub_emitters\""), "{saved}");
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
        let catalog = rot_scene::component_catalog::catalog();
        for field in ["noise", "sub_emitters"] {
            assert!(catalog["particle_system"][field].is_object(), "{field}");
        }
        assert!(catalog["particle_system"]["sub_emitters"]
            .to_string()
            .contains("collision"));
    }

    #[test]
    fn script_numbers_are_guarded_per_component_and_share_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        for (index, object) in scene.objects.iter_mut().take(2).enumerate() {
            object.components.push(serde_json::from_value(json!({
                "id":format!("drive-{index}"), "enabled":true,"type":"script","source_kind":"asset",
                "binding":{"object_id":object.id,"enabled":true,"source_id":"shared-drive",
                    "properties":{
                        "speed":{"type":"number","value":index + 1},
                        "horn":{"type":"sound_ref","value":{"asset_id":"horn-wav","gain":0.5}}
                    }}
            })).unwrap());
        }
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let id = &scene.objects[0].id;
        let mut request = json!({
            "expected_session_token":"session","expected_revision":"0","edits":[
                {"operation":"set_script_number","object_id":id,"component_id":"drive-0","name":"speed","value":2.5}
            ]
        });
        let edited = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(edited["result"]["revision"], "1", "{edited}");
        let detail = editor
            .inspect_components(&json!({"object_id":id,"component_id":"drive-0"}))
            .unwrap();
        assert_eq!(
            detail["component"]["binding"]["properties"]["speed"],
            json!({"type":"number","value":2.5})
        );
        assert_eq!(
            detail["component"]["binding"]["properties"]["horn"]["value"]["asset_id"],
            "horn-wav"
        );
        assert_eq!(editor.session.scene().objects[1], scene.objects[1]);

        request["edits"][0]["value"] = Value::Null;
        let stale = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(stale["ok"], false);
        request["expected_revision"] = json!("1");
        request["edits"][0]["name"] = json!("horn");
        let collision = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(collision["ok"], false);
        assert_eq!(editor.session.revision(), 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn script_boolean_edits_preserve_explicit_false_and_share_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        for (index, object) in scene.objects.iter_mut().take(2).enumerate() {
            object.components.push(
                serde_json::from_value(json!({
                    "id":format!("machine-script-{index}"), "enabled":true,"type":"script","source_kind":"asset",
                    "binding":{"object_id":object.id,"enabled":true,"source_id":"shared-drive",
                        "properties":{
                            "auto_start":{"type":"bool","value":true},
                            "speed":{"type":"number","value":index + 1},
                            "horn":{"type":"sound_ref","value":{"asset_id":"horn-wav","gain":0.5}}
                        }}
                }))
                .unwrap(),
            );
        }
        scene.save_new(&path).unwrap();
        let id = &scene.objects[0].id;
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut request = json!({
            "expected_session_token":"session","expected_revision":"0","edits":[
                {"operation":"set_script_bool","object_id":id,"component_id":"machine-script-0",
                    "name":"auto_start","value":false}
            ]
        });
        let edited = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(edited["result"]["revision"], "1", "{edited}");
        let properties = |editor: &ComponentWorkspace| {
            editor
                .inspect_components(&json!({"object_id":id,"component_id":"machine-script-0"}))
                .unwrap()["component"]["binding"]["properties"]
                .clone()
        };
        let changed = properties(&editor);
        assert_eq!(
            changed,
            json!({
                "auto_start":{"type":"bool","value":false},
                "speed":{"type":"number","value":1.0},
                "horn":{"type":"sound_ref","value":{"asset_id":"horn-wav","gain":0.5}}
            })
        );
        assert_eq!(editor.session.scene().objects[1], scene.objects[1]);

        let stale = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(stale["error"]["code"], "stale_revision");
        request["expected_revision"] = json!("1");
        for (name, value) in [("speed", json!(true)), ("horn", Value::Null)] {
            request["edits"][0]["name"] = json!(name);
            request["edits"][0]["value"] = value;
            let collision = editor.ai_command("session", "scene_components_edit", &request);
            assert_eq!(collision["error"]["code"], "invalid_arguments");
        }
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(properties(&editor), changed);

        request["edits"][0]["name"] = json!("auto_start");
        request["edits"][0]["value"] = Value::Null;
        let removed = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(removed["result"]["revision"], "2", "{removed}");
        assert!(properties(&editor).get("auto_start").is_none());
        editor.command(Action::Undo);
        assert_eq!(properties(&editor), changed);
        assert!(editor.save());
        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        assert_eq!(properties(&reopened), changed);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn f11_binding_warnings_preserve_and_repair_saved_button_and_axis_definitions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keys.scene");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("keys")).unwrap()).unwrap();
        let button = json!({"kind":{"type":"button","keys":["f11","f12"]}});
        let axis = json!({"kind":{"type":"axis1d","negative":["a"],"positive":["f11"]}});
        let mut actions = rot_scene::input::ActionMap::new();
        for (id, definition) in [("button", &button), ("axis", &axis)] {
            actions.insert(
                id.into(),
                serde_json::from_value(definition.clone()).unwrap(),
            );
        }
        rot_scene::input::write_project_actions(directory.path(), &actions).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let cmd =
            |editor: &mut ComponentWorkspace, op, args| editor.ai_command("session", op, &args);
        let list = cmd(&mut editor, "behavior_inspect", json!({"kind":"actions"}));
        let warnings = json!([{"code":"player_fullscreen_shortcut","key":"f11","platform":"linux",
            "message":Text::InputF11Conflict.plain()}]);
        for ((id, definition), item) in [("axis", &axis), ("button", &button)]
            .into_iter()
            .zip(list["result"]["page"]["items"].as_array().unwrap())
        {
            assert_eq!(item["id"], id);
            assert_eq!(&item["definition"], definition);
            assert_eq!(item["binding_warnings"], warnings);
            let request =
                json!({"expected_session_token":"session","expected_revision":"0","action_id":id});
            let exact = cmd(&mut editor, "behavior_action", request.clone());
            assert_eq!(&exact["result"]["definition"], definition);
            assert_eq!(exact["result"]["binding_warnings"], warnings);
            let mut edit = request;
            edit["definition"] = definition.clone();
            edit["definition"]["label"] = json!("Preserved");
            let revised = cmd(&mut editor, "behavior_action_set", edit);
            assert_eq!(revised["result"]["binding_warnings"], warnings);
            editor.command(Action::Undo);
            // Reopen to exercise existing storage and restore the local revision.
            assert!(editor.save());
            editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
            assert_eq!(editor.input_action_map, actions);
        }
        let repaired = cmd(
            &mut editor,
            "behavior_action_set",
            json!({
                "expected_session_token":"session","expected_revision":"0","action_id":"axis",
                "definition":{"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}}
            }),
        );
        assert_eq!(repaired["result"]["changed"], true);
        assert!(repaired["result"].get("binding_warnings").is_none());
    }

    #[test]
    fn component_action_edits_use_guarded_shared_history_and_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keys.scene");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("keys")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let command =
            |editor: &mut ComponentWorkspace, op, args| editor.ai_command("session", op, &args);
        let edit = |revision, negative, positive| {
            json!({
                "expected_session_token":"session","expected_revision":revision,"action_id":"move",
                "definition":{"label":"Move","kind":{"type":"axis1d","negative":[negative],"positive":[positive]}}
            })
        };
        assert_eq!(
            command(&mut editor, "behavior_inspect", json!({"kind":"actions"}))["result"]["page"]
                ["total"],
            0
        );
        assert_eq!(
            command(&mut editor, "behavior_action_set", edit("1", "a", "d"))["error"]["code"],
            "stale_revision"
        );
        assert_eq!(
            command(&mut editor, "behavior_action_set", edit("0", "a", "escape"))["error"]["code"],
            "invalid_arguments"
        );
        let set = command(&mut editor, "behavior_action_set", edit("0", "a", "d"));
        assert_eq!(set["result"]["revision"], "1", "{set}");
        let exact = |revision| json!({"expected_session_token":"session","expected_revision":revision,"action_id":"move"});
        assert_eq!(
            command(&mut editor, "behavior_action", exact("1"))["result"]["definition"],
            edit("1", "a", "d")["definition"]
        );
        assert_eq!(
            command(&mut editor, "behavior_action_set", edit("1", "a", "d"))["result"]["changed"],
            false
        );
        let removed = command(&mut editor, "behavior_action_remove", exact("1"));
        assert_eq!(removed["result"]["revision"], "2", "{removed}");
        // A removed ID can be used again; the project map holds no reserve.
        let recreated = command(&mut editor, "behavior_action_set", edit("2", "a", "l"));
        assert_eq!(recreated["result"]["changed"], true, "{recreated}");
        editor.command(Action::Undo);
        assert!(editor.input_action_map.is_empty());
        editor.command(Action::Undo);
        let first: rot_scene::input::ActionDefinition =
            serde_json::from_value(edit("0", "a", "d")["definition"].clone()).unwrap();
        assert_eq!(editor.input_action_map["move"], first);
        editor.command(Action::Redo);
        assert!(editor.input_action_map.is_empty());
        editor.command(Action::Undo);
        assert!(editor.save());
        assert_eq!(
            rot_scene::input::read_project_actions(directory.path()).unwrap(),
            editor.input_action_map
        );
        assert!(ComponentSession::open(&path)
            .unwrap()
            .scene()
            .actions
            .is_empty());
    }

    #[test]
    fn inspect_first_page_reports_live_context_and_bounds_selection() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("Riverside village");
        std::fs::create_dir(&project).unwrap();
        let path = project.join("start.scene");
        let mut scene = rot_render::benchmark::scene(5_000).unwrap();
        scene.id = "village".into();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let inspect = |editor: &mut ComponentWorkspace, args: Value| {
            let reply = editor.ai_command("session", "scene_inspect", &args);
            assert_eq!(reply["ok"], true, "{reply}");
            reply["result"].clone()
        };
        let offset = json!({"offset":"16"});
        let second_page = inspect(&mut editor, offset.clone());
        assert_eq!(second_page["objects"][0]["id"], scene.objects[16].id);
        assert_eq!(second_page["next_offset"], "32");
        assert_eq!(second_page["stored_coordinate_space"], "local");
        assert!(second_page["transform_conventions"].is_null());
        for key in [
            "project_name",
            "scene_name",
            "active_object_id",
            "selected_count",
            "selected_object_ids",
            "assembly_guidance",
            "primitive_guidance",
        ] {
            assert!(second_page.get(key).is_none(), "{key}");
        }

        let row = editor.rows.len() - 1;
        let id = &scene.objects[editor.rows[row].0].id;
        editor.select_row(row, egui::Modifiers::NONE);
        let first_page = inspect(&mut editor, json!({}));
        assert_eq!(first_page["project_name"], "Riverside village");
        assert_eq!(first_page["scene_name"], "village");
        assert_eq!(first_page["scene_id"], "village");
        assert_eq!(first_page["stored_coordinate_space"], "local");
        assert_eq!(first_page["transform_conventions"]["up"], "+Y");
        assert_eq!(first_page["objects"].as_array().unwrap().len(), 16);
        assert!(first_page["objects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|object| object["id"] != *id));
        assert_eq!(first_page["next_offset"], "16");
        assert_eq!(first_page["object_count"], 5_000);
        assert_eq!(first_page["active_object_id"], *id);
        assert_eq!(first_page["selected_count"], 1);
        assert_eq!(first_page["selected_object_ids"], json!([id]));
        assert!(first_page["assembly_guidance"]
            .as_str()
            .unwrap()
            .contains("scene_prefab"));
        assert_eq!(inspect(&mut editor, offset), second_page);

        editor.select_row(0, egui::Modifiers::SHIFT);
        let range = inspect(&mut editor, json!({"offset":"0"}));
        assert_eq!(range["selected_count"], 5_000);
        assert_eq!(range["selected_object_ids"].as_array().unwrap().len(), 16);
        assert_eq!(range["active_object_id"], *id);
        assert_eq!(range["selected_object_ids"][0], *id);
        let bytes = serde_json::to_vec(&range).unwrap().len();
        assert!(bytes < 8_192, "first page is {bytes} bytes");

        editor.select(None);
        let cleared = inspect(&mut editor, json!({}));
        assert!(cleared["active_object_id"].is_null());
        assert_eq!(cleared["selected_count"], 0);
        assert_eq!(cleared["selected_object_ids"], json!([]));
        assert_eq!(cleared["revision"], "0");
    }

    #[test]
    fn create_child_composes_local_rotation_and_shares_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("trial")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let right_angle = std::f64::consts::FRAC_PI_2;
        let group = editor.ai_command("session", "scene_group_create", &json!({
            "expected_session_token":"session","expected_revision":"0","object_id":"cottage","name":"Cottage",
            "transform":{"translation":[4,0,2],"rotation":[0,right_angle,0],"scale":[1,1,1]}
        }));
        assert_eq!(group["result"]["revision"], "1", "{group}");
        let mut args = json!({
            "expected_session_token":"session","expected_revision":"1","object_id":"roof","name":"Roof",
            "parent_id":"missing","transform":{"translation":[1,2,0],"rotation":[right_angle,0,0],"scale":[1,1,1]}
        });
        assert_eq!(
            editor.ai_command("session", "scene_create", &args)["error"]["code"],
            "invalid_arguments"
        );
        assert_eq!(editor.session.revision(), 1);
        args["parent_id"] = "cottage".into();
        assert_eq!(
            editor.ai_command("session", "scene_create", &args)["result"]["revision"],
            "2"
        );
        let scene = editor.session.scene();
        assert_eq!(scene.objects[1].parent.as_deref(), Some("cottage"));
        let roof = scene.world_matrices().unwrap()[1];
        let close = |values: [f64; 3], expected: [f64; 3]| {
            values
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        };
        assert!(close(roof.w_axis.truncate().to_array(), [4., 2., 1.]));
        assert!(close(roof.y_axis.truncate().to_array(), [1., 0., 0.]));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects.len(), 1);
    }

    #[test]
    fn hierarchy_placement_orders_roots_and_shares_editor_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cottage.scene");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("cottage")).unwrap()).unwrap();
        scene.objects = [
            ("cottage", None),
            ("door", None),
            ("anchor", Some("cottage")),
            ("roof_child", Some("roof")),
            ("roof", None),
            ("scaled", None),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (id, parent))| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            enabled: true,
            transform: Transform {
                translation: [index as f32 + 1.0, 2.0, -1.0],
                rotation: match id {
                    "cottage" | "scaled" => [0.2, 0.6, 0.1],
                    _ => [0.0; 3],
                },
                scale: match id {
                    "cottage" => [1.5; 3],
                    "scaled" => [1.0, 2.0, 3.0],
                    _ => [1.0; 3],
                },
            },
            components: Vec::new(),
        })
        .collect();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor
            .scene_view
            .locked
            .extend(["roof".into(), "cottage".into()]);
        editor.refresh_view();

        let mut args = json!({
            "expected_session_token":"session","expected_revision":"0",
            "object_ids":["roof","roof_child","door"],"before_id":"anchor",
        });
        let reparent = |editor: &mut ComponentWorkspace, args: &Value| {
            editor.ai_command("session", "scene_reparent", args)
        };
        editor.select(Some("roof".into()));
        editor.inspector_scrub =
            editor.begin_inspector_scrub(vec![editor.selected_index.unwrap_or(0)]);
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(
            reparent(&mut editor, &args)["error"]["code"],
            "drafts_pending"
        );
        editor.refresh();
        let reply = reparent(&mut editor, &args);
        assert_eq!(reply["result"]["revision"], "1", "{reply}");
        assert_eq!(reply["result"]["changed"], true);
        let placed = editor.session.scene().clone();
        let siblings = placed
            .objects
            .iter()
            .filter(|object| object.parent.as_deref() == Some("cottage"))
            .map(|object| object.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(siblings, ["roof", "door", "anchor"]);
        let child = placed
            .objects
            .iter()
            .find(|object| object.id == "roof_child")
            .unwrap();
        assert_eq!(child.parent.as_deref(), Some("roof"));
        let original_world = scene.world_matrices().unwrap();
        for (object, actual) in placed.objects.iter().zip(placed.world_matrices().unwrap()) {
            let original = scene
                .objects
                .iter()
                .position(|old| old.id == object.id)
                .unwrap();
            assert!(
                actual.abs_diff_eq(original_world[original], 2e-6),
                "{}",
                object.id
            );
        }

        assert_eq!(
            reparent(&mut editor, &args)["error"]["code"],
            "stale_revision"
        );
        args["expected_revision"] = json!("1");
        assert_eq!(reparent(&mut editor, &args)["result"]["changed"], false);
        let mut selected_anchor = args.clone();
        selected_anchor["object_ids"] = json!(["roof", "anchor"]);
        assert_eq!(
            reparent(&mut editor, &selected_anchor)["result"]["changed"],
            false
        );
        for (selection, destination, value, code) in [
            (
                json!(["roof", "roof"]),
                "before_id",
                json!("anchor"),
                "invalid_arguments",
            ),
            (
                json!(["roof", "missing"]),
                "before_id",
                json!("anchor"),
                "object_not_found",
            ),
            (
                json!(["door"]),
                "after_id",
                json!("missing"),
                "object_not_found",
            ),
            (
                json!(["cottage"]),
                "before_id",
                json!("roof_child"),
                "invalid_arguments",
            ),
            (
                json!(["door", "roof"]),
                "parent_id",
                json!("scaled"),
                "invalid_arguments",
            ),
        ] {
            let mut invalid = json!({
                "expected_session_token":"session", "expected_revision":"1",
                "object_ids":selection
            });
            invalid[destination] = value;
            let reply = reparent(&mut editor, &invalid);
            assert_eq!(reply["error"]["code"], code, "{reply}");
            assert_eq!(editor.session.scene(), &placed);
            assert_eq!(editor.session.revision(), 1);
        }

        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        let reply = editor.ai_command(
            "session",
            "scene_redo",
            &json!({
                "expected_session_token":"session","expected_revision":"2",
            }),
        );
        assert_eq!(reply["result"]["revision"], "3", "{reply}");
        assert_eq!(editor.session.scene(), &placed);

        let reply = reparent(
            &mut editor,
            &json!({
                "expected_session_token":"session","expected_revision":"3",
                "object_id":"door","parent_id":null,
            }),
        );
        assert_eq!(reply["result"]["revision"], "4", "{reply}");
        assert_eq!(
            editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == "door")
                .unwrap()
                .parent,
            None
        );
    }

    #[test]
    fn builtin_plane_uses_guarded_geometry_and_existing_scene_format() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("floor")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut args = json!({
            "expected_session_token":"session","expected_revision":"0",
            "object_id":"floor","name":"Floor","primitive":"plane",
        });
        let created = editor.ai_command("session", "scene_create", &args);
        assert_eq!(created["result"]["revision"], "1", "{created}");
        let [component] = editor.session.scene().objects[0].components.as_slice() else {
            panic!("a Plane has exactly one Mesh Renderer");
        };
        assert!(matches!(
            component.kind,
            Component::MeshRenderer {
                geometry: Geometry::Primitive {
                    shape: Primitive::Plane
                },
                ..
            }
        ));
        let component_id = component.id.clone();
        let check_projection = |editor: &ComponentWorkspace| {
            let draw = &editor.preview.as_ref().unwrap().scene().objects[0];
            assert_eq!(draw.primitive, Some(Primitive::Plane));
            assert!(draw.mesh.is_none());
            assert!(draw.collider.is_none());
        };
        check_projection(&editor);

        args.as_object_mut().unwrap().remove("name");
        args["primitive"] = Value::Null;
        let stale = editor.ai_command("session", "scene_primitive", &args);
        assert_eq!(stale["error"]["code"], "stale_revision");
        args["expected_revision"] = json!("1");
        let cube = editor.ai_command("session", "scene_primitive", &args);
        assert_eq!(cube["result"]["component_id"], component_id, "{cube}");
        assert!(editor.preview.as_ref().unwrap().scene().objects[0]
            .primitive
            .is_none());
        args["expected_revision"] = json!("2");
        args["primitive"] = json!("plane");
        let plane = editor.ai_command("session", "scene_primitive", &args);
        assert_eq!(plane["result"]["component_id"], component_id, "{plane}");
        check_projection(&editor);
        editor.command(Action::Undo);
        assert!(editor.preview.as_ref().unwrap().scene().objects[0]
            .primitive
            .is_none());
        editor.command(Action::Redo);
        check_projection(&editor);
        assert!(editor.save());
        let bytes = std::fs::read(&path).unwrap();
        let saved: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved["format_version"], 23);
        assert_eq!(
            saved["scene"]["objects"][0]["components"][0]["geometry"],
            json!({"type":"primitive","shape":"plane"})
        );
        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        check_projection(&reopened);
    }

    #[test]
    fn create_rejects_an_existing_id_and_uses_editor_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut args = json!({
            "expected_session_token":"session","expected_revision":"0",
            "object_id":scene.objects[0].id,"name":"Roof","primitive":"triangular_prism",
        });
        let rejected = editor.ai_command("session", "scene_create", &args);
        assert_eq!(rejected["error"]["code"], "invalid_arguments");
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);

        args["object_id"] = json!("agent-prism");
        let created = editor.ai_command("session", "scene_create", &args);
        assert_eq!(created["result"]["revision"], "1");
        let node = editor.session.scene().objects.last().unwrap();
        assert_eq!(node.id, "agent-prism");
        assert!(matches!(
            node.components[0].kind,
            Component::MeshRenderer {
                geometry: Geometry::Primitive {
                    shape: Primitive::TriangularPrism
                },
                ..
            }
        ));
        let component = node.components[0].id.clone();
        args["expected_revision"] = json!("1");
        args.as_object_mut().unwrap().remove("name");
        args["primitive"] = Value::Null;
        let swapped = editor.ai_command("session", "scene_primitive", &args);
        assert_eq!(swapped["result"]["component_id"], component, "{swapped}");
        assert!(matches!(
            editor.session.scene().objects.last().unwrap().components[0].kind,
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                ..
            }
        ));
        editor.command(Action::Undo);
        let shape = editor.session.scene().objects.last().unwrap();
        assert_eq!(shape.components[0].id, component);
        assert!(matches!(
            shape.components[0].kind,
            Component::MeshRenderer {
                geometry: Geometry::Primitive {
                    shape: Primitive::TriangularPrism
                },
                ..
            }
        ));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn component_batch_validates_global_ids_without_leaving_partial_edits() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let first = &scene.objects[0];
        let second = &scene.objects[1];
        let mut request = json!({
            "expected_session_token":"session","expected_revision":"0","edits":[
                {"operation":"set_enabled","object_id":first.id,"component_id":first.components[0].id,"enabled":false},
                {"operation":"add","object_id":second.id,"component":first.components[0]},
            ]
        });
        let refused = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(refused["ok"], false);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);

        request["edits"][1]["component"]["id"] = json!("new-component");
        let accepted = editor.ai_command("session", "scene_components_edit", &request);
        assert_eq!(accepted["result"]["revision"], "1");
        assert!(!editor.session.scene().objects[0].components[0].enabled);
        assert_eq!(
            editor.session.scene().objects[1]
                .components
                .last()
                .unwrap()
                .id,
            "new-component"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn copy_local_channels_is_exact_guarded_and_atomic() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].transform.rotation = [0.25, -0.125, 0.5];
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let source = &scene.objects[0];
        let target = &scene.objects[1];
        let mut args = json!({
            "expected_session_token":"session","expected_revision":"0",
            "source_object_id":source.id,"object_ids":[target.id,"missing"],
            "channels":["rotation"]
        });
        let call = |editor: &mut ComponentWorkspace, args: &Value| {
            editor.ai_command("session", "scene_copy_local_transform", args)
        };
        assert_eq!(
            call(&mut editor, &args)["error"]["code"],
            "object_not_found"
        );
        assert_eq!(editor.session.scene(), &scene);
        args["object_ids"] = json!([target.id]);
        let moved = call(&mut editor, &args);
        assert_eq!(moved["result"]["changed_count"], 1, "{moved}");
        let mut expected = target.clone();
        expected.transform.rotation = source.transform.rotation;
        assert_eq!(editor.session.scene().objects[1], expected);
        assert_eq!(call(&mut editor, &args)["error"]["code"], "stale_revision");
        args["expected_revision"] = json!("1");
        assert_eq!(call(&mut editor, &args)["result"]["changed_count"], 0);
        assert_eq!(editor.session.revision(), 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn object_batches_validate_every_target_and_share_one_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut edits = json!({
            "expected_session_token":"session", "expected_revision":"0",
            "transforms": scene.objects.iter().take(2).map(|object| {
                let mut transform = object.transform.clone();
                transform.translation[1] += 1.0;
                json!({"object_id":object.id,"transform":transform})
            }).collect::<Vec<_>>()
        });
        let second = edits["transforms"][1]["object_id"].clone();
        edits["transforms"][1]["object_id"] = json!("missing");
        let rejected = editor.ai_command("session", "scene_transform_many", &edits);
        assert_eq!(rejected["error"]["code"], "object_not_found");
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);
        edits["transforms"][1]["object_id"] = second;
        let moved = editor.ai_command("session", "scene_transform_many", &edits);
        assert_eq!(moved["result"]["revision"], "1");
        assert_eq!(moved["result"]["diff_count"], 2);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        let ids: Vec<_> = scene
            .objects
            .iter()
            .take(2)
            .map(|object| &object.id)
            .collect();
        let deleted = editor.ai_command(
            "session",
            "scene_delete_many",
            &json!({
                "expected_session_token":"session", "expected_revision":"2", "object_ids":ids
            }),
        );
        assert_eq!(deleted["result"]["revision"], "3");
        assert_eq!(
            editor.session.scene().objects.len(),
            scene.objects.len() - 2
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn component_commands_share_history_and_guard_authored_drafts() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let token = "scene-token";
        let before = editor.ai_command(token, "scene_inspect", &json!({}));
        let mut changed = before["result"]["objects"][0]["transform"].clone();
        changed["translation"][0] = json!(2.0);
        let args = json!({
            "expected_session_token":token,
            "expected_revision":"0",
            "object_id":scene.objects[0].id,
            "transform":changed,
        });

        editor.inspector_scrub =
            editor.begin_inspector_scrub(vec![editor.selected_index.unwrap_or(0)]);
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(
            editor.ai_command(token, "scene_transform", &args)["error"]["code"],
            "drafts_pending"
        );
        assert!(editor.inspector_scrub.is_some());
        editor.rebuild_draft();

        let mut out_of_bounds = args.clone();
        out_of_bounds["transform"]["scale"][0] = json!(1000.0000001);
        assert_eq!(
            editor.ai_command(token, "scene_transform", &out_of_bounds)["error"]["code"],
            "invalid_arguments"
        );
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(
            editor.ai_command(token, "scene_transform", &args)["result"]["revision"],
            "1"
        );
        assert_eq!(editor.draft.as_ref().unwrap().transform.translation[0], 2.0);
        assert_eq!(
            editor.ai_command(token, "scene_transform", &args)["error"]["code"],
            "stale_revision"
        );

        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(
            editor.ai_command(
                token,
                "scene_redo",
                &json!({
                    "expected_session_token":token, "expected_revision":"2"
                })
            )["result"]["revision"],
            "3"
        );
        assert_eq!(editor.draft.as_ref().unwrap().transform.translation[0], 2.0);
    }

    #[test]
    fn mcp_collider_fit_undo_and_save_keep_the_material() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let object_id = &scene.objects[0].id;
        let token = "collider-token";
        let added = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token, "expected_revision": "0", "edits": [{
                    "operation": "add", "object_id": object_id, "component": {
                        "id": "capsule", "enabled": true, "type": "collider",
                        "role": "blocker", "offset": [0, 1, 0],
                        "shape": {"type": "capsule", "radius": 0.25, "height": 1.5},
                        "friction": 0.25, "bounciness": 0.75
                    }
                }]
            }),
        );
        assert_eq!(added["result"]["revision"], "1", "{added}");
        let fit = editor.ai_command(token, "scene_components_edit", &json!({
            "expected_session_token": token, "expected_revision": "1", "edits": [{
                "operation": "fit_capsule_to_mesh", "object_id": object_id, "component_id": "capsule"
            }]
        }));
        assert_eq!(fit["result"]["revision"], "2", "{fit}");
        let inspect = |editor: &mut ComponentWorkspace| {
            editor.ai_command(
                token,
                "scene_components_inspect",
                &json!({
                   "object_id": object_id, "component_id": "capsule"
                }),
            )["result"]["component"]
                .clone()
        };
        let fitted = inspect(&mut editor);
        assert_eq!(fitted["friction"], 0.25);
        assert_eq!(fitted["bounciness"], 0.75);
        assert_eq!(fitted["offset"], json!([0.0, 0.0, 0.0]));
        assert!(fitted["shape"]["radius"].as_f64().unwrap() > 0.7);
        editor.command(Action::Save);
        let reopened = ComponentSession::open(&path).unwrap();
        let capsule = reopened.scene().objects[0]
            .components
            .iter()
            .find(|component| component.id == "capsule")
            .unwrap();
        assert_eq!(serde_json::to_value(capsule).unwrap(), fitted);
        editor.command(Action::Undo);
        assert_eq!(inspect(&mut editor)["shape"]["radius"], 0.25);
    }

    #[test]
    fn mcp_and_editor_rigid_body_edit_undo_and_reopen_roundtrip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let obj_id = scene.objects[0].id.clone();
        let token = "rb-token";

        let added = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "0",
                "edits": [{
                    "operation": "add",
                    "object_id": obj_id,
                    "component": {
                        "id": "cube-rb",
                        "enabled": true,
                        "type": "rigid_body",
                        "body_type": "dynamic",
                        "mass": 2.5
                    }
                }]
            }),
        );
        assert_eq!(added["result"]["revision"], "1");

        let inspected = editor.ai_command(
            token,
            "scene_components_inspect",
            &json!({ "object_id": obj_id }),
        );
        let comps = inspected["result"]["components"].as_array().unwrap();
        assert!(comps
            .iter()
            .any(|c| c["id"] == "cube-rb" && c["type"] == "rigid_body"));

        let replaced = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "1",
                "edits": [{
                    "operation": "replace",
                    "object_id": obj_id,
                    "component": {
                        "id": "cube-rb",
                        "enabled": true,
                        "type": "rigid_body",
                        "body_type": "kinematic",
                        "ccd": true
                    }
                }]
            }),
        );
        assert_eq!(replaced["result"]["revision"], "2");

        editor.command(Action::Save);
        let reopened = ComponentSession::open(&path).unwrap();
        assert!(reopened.scene().objects[0].components.iter().any(|c| {
            c.id == "cube-rb"
                && matches!(
                    c.kind,
                    Component::RigidBody {
                        body_type: rot_scene::RigidBodyType::Kinematic,
                        ccd: true,
                        wind: 0.0,
                        ..
                    }
                )
        }));

        editor.command(Action::Undo);
        assert!(editor.session.scene().objects[0]
            .components
            .iter()
            .any(|c| {
                c.id == "cube-rb"
                    && matches!(
                        c.kind,
                        Component::RigidBody {
                            body_type: rot_scene::RigidBodyType::Dynamic,
                            mass,
                            ..
                        } if (mass - 2.5).abs() < 1e-6
                    )
            }));
    }

    #[test]
    fn mcp_and_editor_joint_and_character_controller_edit_undo_and_reopen_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "hero".into(),
            name: "Hero".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "hero-mesh".into(),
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
            }],
        });
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path.clone(), session);
        let token = "joint-cc-token";

        let added = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "0",
                "edits": [
                    {
                        "operation": "add",
                        "object_id": "hero",
                        "component": {
                            "id": "hero-cc",
                            "enabled": true,
                            "type": "character_controller",
                            "radius": 0.45,
                            "step_height": 0.35
                        }
                    },
                    {
                        "operation": "add",
                        "object_id": "hero",
                        "component": {
                            "id": "hero-joint",
                            "enabled": true,
                            "type": "joint",
                            "kind": "hinge",
                            "limits": [-1.2, 1.2]
                        }
                    }
                ]
            }),
        );
        assert_eq!(added["result"]["revision"], "1");

        let inspected = editor.ai_command(
            token,
            "scene_components_inspect",
            &json!({ "object_id": "hero" }),
        );
        let comps = inspected["result"]["components"].as_array().unwrap();
        assert!(comps
            .iter()
            .any(|c| c["id"] == "hero-cc" && c["type"] == "character_controller"));
        assert!(comps
            .iter()
            .any(|c| c["id"] == "hero-joint" && c["type"] == "joint"));

        let replaced = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "1",
                "edits": [{
                    "operation": "replace",
                    "object_id": "hero",
                    "component": {
                        "id": "hero-cc",
                        "enabled": true,
                        "type": "character_controller",
                        "slope_limit_degrees": 55.0
                    }
                }]
            }),
        );
        assert_eq!(replaced["result"]["revision"], "2");

        editor.command(Action::Save);
        let reopened = ComponentSession::open(&path).unwrap();
        assert!(reopened
            .scene()
            .objects
            .iter()
            .find(|o| o.id == "hero")
            .unwrap()
            .components
            .iter()
            .any(|c| {
                c.id == "hero-cc"
                    && matches!(
                        c.kind,
                        Component::CharacterController {
                            slope_limit_degrees,
                            ..
                        } if (slope_limit_degrees - 55.0).abs() < 1e-6
                    )
            }));

        editor.command(Action::Undo);
        assert!(editor
            .session
            .scene()
            .objects
            .iter()
            .find(|o| o.id == "hero")
            .unwrap()
            .components
            .iter()
            .any(|c| {
                c.id == "hero-cc"
                    && matches!(
                        c.kind,
                        Component::CharacterController {
                            slope_limit_degrees,
                            ..
                        } if (slope_limit_degrees - 45.0).abs() < 1e-6
                    )
            }));
    }

    #[test]
    fn mcp_inspect_and_edit_support_skin_component() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "bone".into(),
            name: "Bone".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "hero".into(),
            name: "Hero".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "hero-mesh".into(),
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
            }],
        });
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        let token = "skin-mcp-token";

        let added = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "0",
                "edits": [{
                    "operation": "add",
                    "object_id": "hero",
                    "component": {
                        "id": "hero-skin",
                        "enabled": true,
                        "type": "skin",
                        "joints": ["bone"],
                        "inverse_bind_matrices": [glam::Mat4::IDENTITY.to_cols_array()]
                    }
                }]
            }),
        );
        assert_eq!(added["result"]["revision"], "1");

        let inspected = editor.ai_command(
            token,
            "scene_components_inspect",
            &json!({ "object_id": "hero" }),
        );
        let comps = inspected["result"]["components"].as_array().unwrap();
        assert!(comps
            .iter()
            .any(|c| c["id"] == "hero-skin" && c["type"] == "skin" && c["joints_count"] == 1));
    }

    #[test]
    fn mcp_animator_blend_edit_checks_assets_and_shares_history_and_save() {
        use rot_assets::{
            fixtures::{animated_glb, AnimatedFixture},
            AssetStore,
        };

        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("locomotion.scene");
        let fixture = animated_glb(AnimatedFixture {
            clip_name: "Idle",
            second_clip_name: Some("Run"),
            ..Default::default()
        });
        for file in ["Rig.glb", "Foreign.glb"] {
            std::fs::write(project.path().join(file), &fixture).unwrap();
        }
        let mut assets = AssetStore::open(project.path()).unwrap();
        let model = assets.import_glb_at(0, "rig", "Rig.glb").unwrap();
        let other = assets.import_glb_at(1, "foreign", "Foreign.glb").unwrap();

        let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("locomotion")).unwrap())
            .unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.meshes = assets.mesh_snapshots();
        let asset_revision = assets.revision().to_string();
        editor.assets = Some(assets);
        let owner = editor.place_model(&model.id, None, None).unwrap();
        let baseline = editor.session.scene().clone();
        let component = baseline
            .objects
            .iter()
            .find(|object| object.id == owner)
            .unwrap()
            .components
            .iter()
            .find(|component| matches!(component.kind, Component::Animator { .. }))
            .unwrap();
        let idle = &model.clips["Idle"].id;
        let run = &model.clips["Run"].id;
        let machine = json!({
            "entry_state":"Locomotion",
            "parameters":{"speed":{"type":"float","default":0}},
            "states":[{
                "name":"Locomotion","looping":true,
                "blend":{"parameter":"speed","children":[
                    {"clip":idle,"threshold":0},{"clip":run,"threshold":1}
                ]},
                "events":[{"name":"footstep","time":0.5,"clip":run}]
            }]
        });
        let mut animator = serde_json::to_value(component).unwrap();
        animator["state_machine"] = machine.clone();
        let revision = editor.session.revision();
        let edit = json!({
            "expected_session_token":"session","expected_revision":revision.to_string(),
            "expected_asset_revision":asset_revision,
            "edits":[
                {"operation":"set_tags","object_id":owner,"tags":["player"]},
                {"operation":"replace","object_id":owner,"component":animator},
            ]
        });
        let machine_pointer = "/edits/1/component/state_machine/states/0";
        for (pointer, value, error) in [
            ("/expected_revision", json!("0"), "stale_revision"),
            (
                "/expected_asset_revision",
                json!("1"),
                "stale_asset_revision",
            ),
            (
                &format!("{machine_pointer}/blend/children/1/clip"),
                json!(other.clips["Run"].id),
                "invalid_clip",
            ),
            (
                &format!("{machine_pointer}/blend/children/1/threshold"),
                json!(0),
                "invalid_arguments",
            ),
            (
                &format!("{machine_pointer}/events/0/time"),
                json!(1.25),
                "invalid_arguments",
            ),
        ] {
            let mut bad = edit.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            let reply = editor.ai_command("session", "scene_components_edit", &bad);
            assert_eq!(reply["error"]["code"], error, "{reply}");
            assert_eq!(editor.session.revision(), revision);
            assert_eq!(editor.session.scene(), &baseline);
        }
        let mut unpinned = edit.clone();
        unpinned
            .as_object_mut()
            .unwrap()
            .remove("expected_asset_revision");
        let reply = editor.ai_command("session", "scene_components_edit", &unpinned);
        assert_eq!(reply["error"]["code"], "asset_revision_required", "{reply}");
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &baseline);

        let reply = editor.ai_command("session", "scene_components_edit", &edit);
        assert_eq!(reply["ok"], true, "{reply}");
        let inspect = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":owner,"component_id":component.id}),
        );
        let actual = &inspect["result"]["animation"]["state_machine"];
        assert_eq!(actual["entry_state"], "Locomotion");
        let state = &actual["states"][0];
        assert_eq!(state["blend"]["children"][1]["clip"], *run);
        assert_eq!(state["events"], machine["states"][0]["events"]);
        let updated = editor.session.scene().clone();
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &baseline);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &updated);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &updated);
    }

    #[test]
    fn mcp_animator_layers_guard_dormant_clips_and_share_history() {
        use rot_assets::{
            fixtures::{animated_glb, AnimatedFixture},
            AssetStore,
        };

        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let project = tempfile::Builder::new()
            .prefix("animator-layers-mcp-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let path = project.path().join("runner.scene");
        let fixture = animated_glb(AnimatedFixture {
            clip_name: "Run",
            second_clip_name: Some("Wave"),
            ..Default::default()
        });
        for file in ["Rig.glb", "Foreign.glb"] {
            std::fs::write(project.path().join(file), &fixture).unwrap();
        }
        let mut assets = AssetStore::open(project.path()).unwrap();
        let model = assets.import_glb_at(0, "rig", "Rig.glb").unwrap();
        let other = assets.import_glb_at(1, "foreign", "Foreign.glb").unwrap();
        ComponentScene::from_legacy(&Session::new(Scene::empty("runner")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.meshes = assets.mesh_snapshots();
        let asset_revision = assets.revision().to_string();
        editor.assets = Some(assets);
        let owner = editor.place_model(&model.id, None, None).unwrap();
        let baseline = editor.session.scene().clone();
        let component = baseline
            .objects
            .iter()
            .find(|object| object.id == owner)
            .unwrap()
            .components
            .iter()
            .find(|component| matches!(component.kind, Component::Animator { .. }))
            .unwrap();
        let Component::Animator { binding, .. } = &component.kind else {
            unreachable!();
        };
        let mask = binding.targets.first_key_value().unwrap().0;
        let layer = json!({
            "name":"Wave","clip":model.clips["Wave"].id,"mask_root":mask,
            "weight":0.0,"weight_parameter":"wave"
        });
        let mut animator = serde_json::to_value(component).unwrap();
        animator["state_machine"] = json!({
            "entry_state":"Run",
            "parameters":{"wave":{"type":"float","default":1.0},"ready":{"type":"bool"}},
            "states":[{"name":"Run","clip":model.clips["Run"].id}],
            "layers":[layer]
        });
        let revision = editor.session.revision();
        let edit = json!({
            "expected_session_token":"session","expected_revision":revision.to_string(),
            "expected_asset_revision":asset_revision,
            "edits":[
                {"operation":"set_tags","object_id":owner,"tags":["runner"]},
                {"operation":"replace","object_id":owner,"component":animator}
            ]
        });
        let layer_pointer = "/edits/1/component/state_machine/layers/0";
        for (pointer, value, error) in [
            (
                "/expected_asset_revision",
                json!("1"),
                "stale_asset_revision",
            ),
            (
                &format!("{layer_pointer}/clip"),
                json!(other.clips["Wave"].id),
                "invalid_clip",
            ),
            (
                &format!("{layer_pointer}/mask_root"),
                json!("Unmapped"),
                "invalid_arguments",
            ),
            (
                &format!("{layer_pointer}/weight_parameter"),
                json!("ready"),
                "invalid_arguments",
            ),
            (
                &format!("{layer_pointer}/weight"),
                json!(1.25),
                "invalid_arguments",
            ),
        ] {
            let mut bad = edit.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            let reply = editor.ai_command("session", "scene_components_edit", &bad);
            assert_eq!(reply["error"]["code"], error, "{reply}");
            assert_eq!(editor.session.revision(), revision);
            assert_eq!(editor.session.scene(), &baseline);
        }
        let mut unpinned = edit.clone();
        unpinned
            .as_object_mut()
            .unwrap()
            .remove("expected_asset_revision");
        let reply = editor.ai_command("session", "scene_components_edit", &unpinned);
        assert_eq!(reply["error"]["code"], "asset_revision_required", "{reply}");
        assert_eq!(editor.session.scene(), &baseline);

        let reply = editor.ai_command("session", "scene_components_edit", &edit);
        assert_eq!(reply["ok"], true, "{reply}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":owner,"component_id":component.id}),
        );
        assert_eq!(
            inspected["result"]["animation"]["state_machine"]["layers"],
            json!([layer])
        );
        let updated = editor.session.scene().clone();
        let resources = crate::scene_editor::play_checks::component_check_assets(
            &updated,
            editor.assets.as_ref(),
        )
        .unwrap();
        assert!(resources
            .assets
            .unwrap()
            .clips()
            .contains_key(&model.clips["Wave"].id));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &baseline);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &updated);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &updated);
    }

    #[test]
    fn mcp_inspect_and_edit_roundtrip_animator_state_machine_and_reject_invalid_clips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "bone".into(),
            name: "Bone".into(),
            enabled: true,
            parent: Some("rig".into()),
            transform: Transform::default(),
            components: vec![],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "rig-anim".into(),
                enabled: true,
                kind: Component::Animator {
                    binding: rot_scene::AnimationBinding {
                        clip: "clip_idle".into(),
                        looping: true,
                        targets: BTreeMap::from([("Bone".into(), "bone".into())]),
                    },
                    start_playback: rot_scene::component_scene::AnimatorStart::OnPlay {},
                    playback_speed: 1.0,
                    state_machine: None,
                    root_motion: None,
                },
            }],
        });
        scene.save_new(&path).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, session);
        let token = "sm-mcp-token";

        // Reject adding state machine referencing an unavailable clip when no assets loaded.
        let rejected = editor.ai_command(
            token,
            "scene_components_edit",
            &json!({
                "expected_session_token": token,
                "expected_revision": "0",
                "edits": [{
                    "operation": "replace",
                    "object_id": "rig",
                    "component": {
                        "id": "rig-anim",
                        "enabled": true,
                        "type": "animator",
                        "binding": {
                            "clip": "clip_idle",
                            "looping": true,
                            "targets": { "Bone": "bone" }
                        },
                        "state_machine": {
                            "entry_state": "Idle",
                            "parameters": { "go": { "type": "trigger" } },
                            "states": [
                                { "name": "Idle", "clip": "clip_idle", "looping": true },
                                { "name": "Run", "clip": "missing_clip", "looping": true }
                            ],
                            "transitions": [{
                                "from": "Idle",
                                "to": "Run",
                                "duration": 0.2,
                                "conditions": [{ "op": "triggered", "parameter": "go" }]
                            }]
                        }
                    }
                }]
            }),
        );
        assert!(
            rejected["error"]["code"] == "asset_revision_required",
            "expected missing asset revision: {rejected}"
        );

        // Direct session update with valid state machine structure roundtrips via scene_components_inspect.
        let mut edited =
            editor.session.scene().objects[editor.session.scene().objects.len() - 1].clone();
        if let Component::Animator { state_machine, .. } = &mut edited.components[0].kind {
            *state_machine = Some(rot_scene::AnimatorStateMachine {
                groups: Vec::new(),
                entry_state: "Idle".into(),
                parameters: BTreeMap::from([("go".into(), rot_scene::AnimatorParam::Trigger {})]),
                layers: Vec::new(),
                states: vec![
                    rot_scene::AnimatorState {
                        name: "Idle".into(),
                        clip: "clip_idle".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    },
                    rot_scene::AnimatorState {
                        name: "Run".into(),
                        clip: "clip_idle".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.5,
                        position: None,
                    },
                ],
                transitions: vec![rot_scene::AnimatorTransition {
                    from: Some("Idle".into()),
                    to: "Run".into(),
                    duration: 0.2,
                    has_exit_time: false,
                    exit_time: 1.0,
                    conditions: vec![rot_scene::AnimatorCondition::Triggered {
                        parameter: "go".into(),
                    }],
                }],
            });
        }
        editor.session.put_object(0, edited).unwrap();
        editor.refresh();

        let inspected = editor.ai_command(
            token,
            "scene_components_inspect",
            &json!({ "object_id": "rig", "component_id": "rig-anim" }),
        );
        assert_eq!(
            inspected["result"]["animation"]["state_machine"]["entry_state"],
            "Idle"
        );
        assert_eq!(
            inspected["result"]["animation"]["state_machine"]["states"][1]["speed"],
            1.5
        );
    }
}
