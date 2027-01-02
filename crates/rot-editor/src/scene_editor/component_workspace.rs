//! The editor owns v23 scenes through ComponentSession. The viewport receives
//! a disposable projection and cannot change the authored document.
#[path = "component_debugger.rs"]
mod component_debugger;
#[path = "component_play_tests.rs"]
mod component_play_tests;
use super::project_picker;
use super::project_scenes::{
    Outcome as SceneChoice, Picker as ScenesPicker, Purpose as ScenePickerPurpose,
};
use super::{
    component_field, component_inspector, component_live, component_menu,
    component_multi::MultiInspector,
    component_view::Flag,
    hud_interaction, palette,
    project_settings::{self, ProjectPage},
    toolbar_icons::Icon,
    OpenedScene,
};
use crate::behavior_ui::{PlayShortcut, RuntimeSource, RuntimeUi};
use crate::editor_theme;
use crate::manipulation::{Pivot, Tool};
use crate::strings::Text;
use crate::ui_kit::{
    self as kit,
    tokens::{ROW_HEIGHT, SPACE_XL, SPACE_XS},
};
use crate::workspace::{Action, SceneViewState, SettingsPage, Workspace};
use eframe::egui;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentSession, DuplicatedObjects, Geometry, ObjectHierarchy,
    ObjectNode,
};
use rot_scene::{Primitive, SceneError, Transform};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

#[path = "component_animation_player.rs"]
pub(super) mod component_animation_player;
#[path = "component_audio.rs"]
pub(super) mod component_audio;
#[path = "component_markers.rs"]
pub(super) mod component_markers;
#[path = "component_particles.rs"]
pub(super) mod component_particles;
#[path = "component_post_volume.rs"]
pub(super) mod component_post_volume;
#[path = "component_world_canvas.rs"]
pub(super) mod component_world_canvas;

#[path = "component_camera.rs"]
pub(super) mod component_camera;
#[path = "component_game.rs"]
mod component_game;

#[path = "component_decal.rs"]
pub(super) mod component_decal;
#[path = "component_foliage_settings.rs"]
pub(super) mod component_foliage_settings;
#[path = "component_game_ui.rs"]
pub(super) mod component_game_ui;
#[path = "component_lens_flare.rs"]
pub(super) mod component_lens_flare;
#[path = "component_light_2d.rs"]
pub(super) mod component_light_2d;
#[path = "component_light_cookie.rs"]
pub(super) mod component_light_cookie;
#[path = "component_light_shafts.rs"]
pub(super) mod component_light_shafts;
#[path = "component_navigation.rs"]
pub(super) mod component_navigation;
#[path = "component_net_sync.rs"]
pub(super) mod component_net_sync;
#[path = "component_on_screen.rs"]
pub(super) mod component_on_screen;
#[path = "component_ribbons.rs"]
pub(super) mod component_ribbons;
#[path = "component_sequencer.rs"]
pub(super) mod component_sequencer;
#[path = "component_sprite.rs"]
pub(super) mod component_sprite;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_terrain.rs"]
mod component_terrain;
#[path = "component_tilemap.rs"]
pub(super) mod component_tilemap;
#[path = "component_timeline.rs"]
pub(super) mod component_timeline;
#[path = "component_water.rs"]
pub(super) mod component_water;
#[path = "component_wind.rs"]
mod component_wind;
#[path = "sprite_preview.rs"]
mod sprite_preview;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_pictures.rs"]
mod terrain_pictures;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_settings_request.rs"]
mod terrain_settings_request;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_settings_window.rs"]
mod terrain_settings_window;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_shape_request.rs"]
mod terrain_shape_request;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_shape_rows.rs"]
mod terrain_shape_rows;
#[cfg(any(target_os = "linux", windows))]
#[path = "terrain_shape_window.rs"]
mod terrain_shape_window;

#[path = "component_animation_preview.rs"]
pub(super) mod component_animation_preview;

#[path = "component_collider.rs"]
pub(super) mod component_collider;
#[path = "component_collider_fit.rs"]
mod component_collider_fit;

#[path = "animator_graph.rs"]
mod animator_graph;
#[path = "audio_mixer_pane.rs"]
mod audio_mixer_pane;
#[path = "behavior_tree_graph.rs"]
mod behavior_tree_graph;
#[path = "component_audio_settings.rs"]
mod component_audio_settings;
#[path = "component_build_configurations.rs"]
mod component_build_configurations;
#[path = "component_build_scenes.rs"]
mod component_build_scenes;
#[path = "component_display.rs"]
mod component_display;
#[path = "component_game_identity.rs"]
mod component_game_identity;
#[path = "component_game_variables.rs"]
mod component_game_variables;
#[path = "component_input_actions.rs"]
mod component_input_actions;
#[path = "component_input_settings.rs"]
mod component_input_settings;
#[path = "component_localization.rs"]
mod component_localization;
#[path = "component_new_scene.rs"]
pub(super) mod component_new_scene;
#[path = "component_physics_settings.rs"]
mod component_physics_settings;
#[path = "component_player.rs"]
mod component_player;
#[path = "component_quality_levels.rs"]
mod component_quality_levels;
#[path = "component_reflections.rs"]
mod component_reflections;
#[path = "component_shader_values.rs"]
mod component_shader_values;
#[path = "component_sorting_layers.rs"]
pub(super) mod component_sorting_layers;
#[path = "component_spot.rs"]
mod component_spot;
#[path = "component_text_preview.rs"]
pub(super) mod component_text_preview;

#[path = "component_folders_mcp.rs"]
mod component_folders_mcp;
#[path = "component_hierarchy_branch.rs"]
mod component_hierarchy_branch;
#[path = "component_hierarchy_folders.rs"]
mod component_hierarchy_folders;
#[path = "component_hierarchy_runtime.rs"]
mod component_hierarchy_runtime;
#[path = "component_hierarchy_search.rs"]
mod component_hierarchy_search;
#[path = "component_hierarchy_sort.rs"]
mod component_hierarchy_sort;
#[cfg(test)]
#[path = "component_hierarchy_sort_tests.rs"]
mod component_hierarchy_sort_tests;

#[path = "component_frame_debugger.rs"]
mod component_frame_debugger;

#[path = "component_ai_activity.rs"]
mod component_ai_activity;
#[path = "component_profiler.rs"]
mod component_profiler;

#[path = "component_undo_history.rs"]
mod component_undo_history;
#[path = "editor_scripts.rs"]
pub(super) mod editor_scripts;

#[path = "component_dock.rs"]
mod component_dock;
use component_dock::{LayoutKind, Pane};

#[path = "component_chrome.rs"]
mod component_chrome;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_play_players.rs"]
mod component_play_players;

#[path = "component_authoring_guides.rs"]
mod component_authoring_guides;

#[path = "component_project_switch.rs"]
mod component_project_switch;
use component_project_switch::ProjectSwitch;

#[path = "apply_play_values.rs"]
mod apply_play_values;
#[path = "component_commands.rs"]
mod component_commands;
#[path = "component_edit_target.rs"]
mod component_edit_target;
#[path = "component_hud.rs"]
mod component_hud;
#[path = "component_path_ground.rs"]
mod component_path_ground;
#[path = "component_pieces.rs"]
mod component_pieces;
#[path = "component_placement.rs"]
mod component_placement;
#[path = "component_ragdoll.rs"]
mod component_ragdoll;
#[path = "component_road.rs"]
mod component_road;
#[path = "component_two_d.rs"]
mod component_two_d;
#[path = "component_version_control.rs"]
mod component_version_control;
#[path = "play_from_view.rs"]
mod play_from_view;
#[path = "scene_drop.rs"]
mod scene_drop;
#[path = "scene_isolation.rs"]
mod scene_isolation;
#[path = "scene_saved_views.rs"]
mod scene_saved_views;
#[path = "scene_view.rs"]
mod scene_view;
#[path = "scene_view_move.rs"]
mod scene_view_move;
#[path = "scene_views.rs"]
mod scene_views;
#[path = "tutorial.rs"]
pub(super) mod tutorial;
#[path = "version_control_pane.rs"]
mod version_control_pane;
use component_commands::{Handled, ObjectClipboard};

#[path = "component_material.rs"]
pub(super) mod component_material;
#[path = "component_visual_script.rs"]
mod component_visual_script;

#[path = "component_asset_uses.rs"]
mod component_asset_uses;

#[path = "component_sensor.rs"]
pub(super) mod component_sensor;

#[path = "component_animation_clip_mcp.rs"]
pub(super) mod component_animation_clip_mcp;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_asset_address.rs"]
pub(super) mod component_asset_address;
#[path = "component_asset_batch.rs"]
pub(super) mod component_asset_batch;
#[path = "component_asset_labels.rs"]
pub(super) mod component_asset_labels;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_asset_scripts.rs"]
mod component_asset_scripts;
#[path = "component_asset_several.rs"]
mod component_asset_several;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_import_scale.rs"]
pub(super) mod component_import_scale;
#[path = "component_model_lods.rs"]
pub(super) mod component_model_lods;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_model_retarget.rs"]
pub(super) mod component_model_retarget;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_model_shapes.rs"]
mod component_model_shapes;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_project_uses.rs"]
pub(super) mod component_project_uses;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_render_sequence.rs"]
pub(super) mod component_render_sequence;
#[path = "component_sound_audition.rs"]
pub(super) mod component_sound_audition;
#[path = "component_sound_beat.rs"]
mod component_sound_beat;
#[path = "component_texture_settings.rs"]
pub(super) mod component_texture_settings;
#[path = "component_timeline_file.rs"]
pub(super) mod component_timeline_file;
#[path = "component_music_composer.rs"]
pub(super) mod music_composer;
#[cfg(any(target_os = "linux", windows))]
#[path = "component_music_mcp.rs"]
pub(super) mod music_mcp;
#[cfg(any(target_os = "linux", windows))]
#[path = "own_files.rs"]
pub(super) mod own_files;
#[path = "physics_material_files.rs"]
pub(super) mod physics_material_files;
#[cfg(any(target_os = "linux", windows))]
#[path = "project_uses.rs"]
#[cfg_attr(windows, allow(dead_code))]
pub(super) mod project_uses_scan;
#[path = "rig2d_files.rs"]
pub(super) mod rig2d_files;
#[path = "sprite_atlas_files.rs"]
pub(super) mod sprite_atlas_files;

#[path = "component_property.rs"]
pub(super) mod component_property;

#[path = "component_declared_properties.rs"]
pub(super) mod component_declared_properties;

#[path = "script_curve_field.rs"]
pub(super) mod script_curve_field;

#[path = "script_layout_mcp.rs"]
mod script_layout_mcp;

#[path = "component_sound.rs"]
pub(super) mod component_sound;

#[path = "component_transform_copy.rs"]
mod component_transform_copy;

#[path = "component_ground.rs"]
mod component_ground;

#[path = "component_transform.rs"]
pub(super) mod viewport_transform;
use glam::DMat4;
use viewport_transform::TransformTool;

#[cfg(any(unix, windows))]
#[path = "component_capture.rs"]
mod capture;

#[cfg(not(any(unix, windows)))]
type PaintedViewport = ();
#[cfg(any(unix, windows))]
use capture::PaintedViewport;

#[cfg(any(unix, windows))]
#[path = "component_mcp.rs"]
mod mcp;

#[cfg(unix)]
#[path = "component_persistence.rs"]
mod persistence;

#[path = "component_assets.rs"]
pub(super) mod asset_panel;
use asset_panel::AssetDrag;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_asset_writes.rs"]
pub(super) mod asset_writes;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_visual_script_source.rs"]
pub(super) mod visual_script_source;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_script_review.rs"]
mod script_review;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_build_review.rs"]
mod build_review;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_play_check_refresh.rs"]
mod play_check_refresh;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_scene_request.rs"]
mod scene_request;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_handoff.rs"]
mod handoff;

#[cfg(any(unix, windows))]
#[path = "component_scene_list.rs"]
mod scene_list;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_script_create.rs"]
mod script_create;

#[cfg(windows)]
#[path = "component_material_create.rs"]
mod material_create;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_probe_bake.rs"]
mod probe_bake;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_lighting_bake.rs"]
mod lighting_bake;

#[path = "component_model_placement.rs"]
mod model_placement;

#[cfg(test)]
#[path = "component_inspector_search_tests.rs"]
mod component_inspector_search_tests;
#[path = "component_value_preview.rs"]
mod component_value_preview;
#[path = "component_world_part.rs"]
pub(super) mod component_world_part;
#[path = "component_inspector_lock.rs"]
mod inspector_lock;
#[path = "component_inspector_search.rs"]
mod inspector_search;
#[path = "lua_completion.rs"]
pub(super) mod lua_completion;
#[path = "open_scenes.rs"]
mod open_scenes;
#[path = "open_scenes_move.rs"]
mod open_scenes_move;
#[path = "open_scenes_panel.rs"]
mod open_scenes_panel;
#[path = "open_scenes_switch.rs"]
mod open_scenes_switch;
#[path = "parked_document.rs"]
mod parked_document;
#[path = "prefab_change.rs"]
mod prefab_change;
#[path = "prefab_levels.rs"]
mod prefab_levels;
#[path = "prefab_marks.rs"]
mod prefab_marks;
#[path = "prefab_overrides.rs"]
mod prefab_overrides;
pub(super) use prefab_overrides::field_name;
#[path = "component_prefab_stage.rs"]
mod prefab_stage;
#[path = "prefab_variants.rs"]
mod prefab_variants;
#[path = "component_prefabs.rs"]
mod prefabs;

#[cfg(test)]
#[path = "addressed_play_tests.rs"]
mod addressed_play_tests;
#[cfg(test)]
#[path = "audio_zone_mcp_tests.rs"]
mod audio_zone_mcp_tests;
#[cfg(test)]
#[path = "button_counter_play_tests.rs"]
mod button_counter_play_tests;
#[cfg(test)]
#[path = "component_behavior_tree_tests.rs"]
mod component_behavior_tree_tests;
#[cfg(test)]
#[path = "component_build_configurations_tests.rs"]
mod component_build_configurations_tests;
#[cfg(test)]
#[path = "component_decal_inspector_tests.rs"]
mod component_decal_inspector_tests;
#[cfg(test)]
#[path = "component_inspector_commit_tests.rs"]
mod component_inspector_commit_tests;
#[cfg(test)]
#[path = "component_inspector_lock_tests.rs"]
mod component_inspector_lock_tests;
#[cfg(test)]
#[path = "component_lens_flare_tests.rs"]
mod component_lens_flare_tests;
#[cfg(test)]
#[path = "component_light_2d_tests.rs"]
mod component_light_2d_tests;
#[cfg(test)]
#[path = "component_live_sprite_tests.rs"]
mod component_live_sprite_tests;
#[cfg(test)]
#[path = "component_lod_tests.rs"]
mod component_lod_tests;
#[cfg(test)]
#[path = "component_multi_commit_tests.rs"]
mod component_multi_commit_tests;
#[cfg(test)]
#[path = "component_recovery_tests.rs"]
mod component_recovery_tests;
#[cfg(test)]
#[path = "component_value_preview_tests.rs"]
mod component_value_preview_tests;
#[cfg(test)]
#[path = "keep_across_scenes_tests.rs"]
mod keep_across_scenes_tests;
#[cfg(test)]
#[path = "kept_music_play_tests.rs"]
mod kept_music_play_tests;
#[cfg(test)]
#[path = "loading_screen_play_tests.rs"]
mod loading_screen_play_tests;
#[cfg(test)]
#[path = "nav_area_mcp_tests.rs"]
mod nav_area_mcp_tests;
#[cfg(test)]
#[path = "nav_obstacle_mcp_tests.rs"]
mod nav_obstacle_mcp_tests;
#[cfg(test)]
#[path = "open_scenes_play_tests.rs"]
mod open_scenes_play_tests;
#[cfg(test)]
#[path = "particle_preview_tests.rs"]
mod particle_preview_tests;
#[cfg(test)]
#[path = "path_mcp_tests.rs"]
mod path_mcp_tests;
#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "play_players_play_tests.rs"]
mod play_players_play_tests;
#[cfg(test)]
#[path = "post_volume_mcp_tests.rs"]
mod post_volume_mcp_tests;
#[cfg(test)]
#[path = "save_data_play_tests.rs"]
mod save_data_play_tests;
#[cfg(test)]
#[path = "save_objects_play_tests.rs"]
mod save_objects_play_tests;
#[cfg(test)]
#[path = "script_curve_tests.rs"]
mod script_curve_tests;
#[cfg(test)]
#[path = "script_group_tests.rs"]
mod script_group_tests;
#[cfg(test)]
#[path = "script_hint_tests.rs"]
mod script_hint_tests;
#[cfg(test)]
#[path = "script_layout_tests.rs"]
mod script_layout_tests;
#[cfg(test)]
#[path = "simulate_tests.rs"]
mod simulate_tests;
#[cfg(test)]
#[path = "target_group_mcp_tests.rs"]
mod target_group_mcp_tests;
#[cfg(test)]
#[path = "typed_command_play_tests.rs"]
mod typed_command_play_tests;

const RUNTIME_GENERATION: u64 = 1;

enum DeferredSelection {
    Row {
        row: usize,
        modifiers: egui::Modifiers,
        focus: Option<(usize, bool)>,
    },
    Objects(Vec<String>),
    Object(Option<String>),
    /// Another open scene, by its number, and an object of it.
    OtherScene(u64, Option<String>),
    /// What is in a folder, added to the selection when true.
    Folder(String, bool),
    Frame(usize),
}

struct HierarchyDrag {
    revision: u64,
    object_id: String,
}

#[derive(Clone, Copy, Default)]
struct ViewFlags {
    /// Not drawn or picked in the Scene view: Hide in Viewport on the object
    /// or an ancestor, or left out by Isolate Selection.
    hidden: bool,
    locked: bool,
    /// Hide in Viewport on the object or an ancestor (the Hierarchy's eye).
    eye: bool,
}

struct HierarchyRename {
    /// The object's; a folder has none.
    index: usize,
    folder: bool,
    id: String,
    revision: u64,
    name: String,
    focus: bool,
    field_id: Option<egui::Id>,
    error: Option<String>,
}

enum RenameStep {
    Keep,
    Commit,
    FocusLost,
}

impl HierarchyRename {
    fn show(&mut self, ui: &mut egui::Ui) -> RenameStep {
        let id = ui.make_persistent_id("hierarchy_rename");
        self.field_id = Some(id);
        let focused = ui.memory(|memory| memory.has_focus(id));
        let enter = focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let response = ui.add_sized(
            [ui.available_width(), ROW_HEIGHT],
            egui::TextEdit::singleline(&mut self.name)
                .id(id)
                .hint_text(Text::ComponentName.plain())
                .char_limit(1024),
        );
        if !ui.is_rect_visible(response.rect) {
            return RenameStep::FocusLost;
        }
        let first = std::mem::take(&mut self.focus);
        if first {
            response.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                use egui::text::{CCursor, CCursorRange};
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(self.name.chars().count()),
                )));
                state.store(ui.ctx(), id);
            }
        }
        if response.changed() {
            self.error = None;
        }
        if let Some(error) = &self.error {
            ui.painter().rect_stroke(
                response.rect,
                ui.visuals().widgets.active.corner_radius,
                egui::Stroke::new(1.0, editor_theme::colors(ui).error),
                egui::StrokeKind::Inside,
            );
            response.on_hover_text(error);
        }
        if enter {
            RenameStep::Commit
        } else if !first && !ui.memory(|memory| memory.has_focus(id)) {
            RenameStep::FocusLost
        } else {
            RenameStep::Keep
        }
    }
}

enum HierarchyDestination {
    Parent(Option<String>),
    /// The top of the scene, in no folder.
    Top,
    Sibling {
        id: String,
        before: bool,
    },
}

impl HierarchyDestination {
    fn place(
        &self,
        session: &mut ComponentSession,
        revision: u64,
        ids: &[&str],
    ) -> Result<u64, SceneError> {
        match self {
            Self::Parent(parent) => session.reparent_many(revision, ids, parent.as_deref()),
            Self::Top => session.put_in_folder(revision, ids, None),
            Self::Sibling { id, before } => session.place_many_next_to(revision, ids, id, *before),
        }
    }
}

fn hierarchy_drop(
    ui: &egui::Ui,
    row: &egui::Response,
    target: Option<&str>,
    revision: u64,
    selection: &HashSet<String>,
    by_name: bool,
) -> Option<(String, HierarchyDestination)> {
    let drag = row.dnd_hover_payload::<HierarchyDrag>()?;
    if drag.revision != revision
        || target.is_some_and(|id| {
            id == drag.object_id || selection.contains(id) && selection.contains(&drag.object_id)
        })
    {
        return None;
    }
    let rect = row.rect;
    let pointer_y = ui
        .input(|input| input.pointer.interact_pos())
        .map_or(rect.center().y, |pos| pos.y);
    let edge = rect.height() * 0.25;
    let near_edge = pointer_y < rect.top() + edge || pointer_y > rect.bottom() - edge;
    let before = match target {
        // Sorted by name, a place between rows means nothing in the scene:
        // the drop parents to the row instead.
        Some(_) if by_name => {
            if near_edge {
                row.show_tooltip_text(Text::HierarchySortedDropTip.plain());
            }
            None
        }
        Some(_) if pointer_y < rect.top() + edge => Some(true),
        Some(_) if pointer_y > rect.bottom() - edge => Some(false),
        _ => None,
    };
    let stroke = egui::Stroke::new(1.0, editor_theme::colors(ui).accent);
    if let Some(before) = before {
        let y = if before { rect.top() } else { rect.bottom() };
        ui.painter().hline(rect.x_range(), y, stroke);
    } else {
        ui.painter()
            .rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
    }
    let drag = row.dnd_release_payload::<HierarchyDrag>()?;
    let destination = match (target, before) {
        (Some(id), Some(before)) => HierarchyDestination::Sibling {
            id: id.into(),
            before,
        },
        (Some(id), None) => HierarchyDestination::Parent(Some(id.to_owned())),
        (None, _) => HierarchyDestination::Top,
    };
    Some((drag.object_id.clone(), destination))
}

fn sibling_move_items(
    ui: &mut egui::Ui,
    scene: &rot_scene::component_scene::ComponentScene,
    index: usize,
    selection: &HashSet<String>,
    by_name: bool,
) -> Option<HierarchyDestination> {
    if by_name {
        // Move Up and Move Down change scene order, which a sorted list
        // does not show.
        for label in [Text::ComponentMoveUp, Text::ComponentMoveDown] {
            ui.add_enabled(false, egui::Button::new(label.plain()))
                .on_disabled_hover_text(Text::HierarchySortedMoveTip.plain());
        }
        return None;
    }
    let objects = &scene.objects;
    let parent = &objects[index].parent;
    let folder = scene.folders.folder_of(&objects[index].id);
    // At the top, the objects of one folder are listed together.
    let beside = |object: &&ObjectNode| {
        &object.parent == parent && scene.folders.folder_of(&object.id) == folder
    };
    let mut first = index;
    let mut last = index;
    if selection.len() > 1 && selection.contains(&objects[index].id) {
        for (index, object) in objects
            .iter()
            .enumerate()
            .filter(|(_, object)| selection.contains(&object.id))
        {
            if !beside(&object) {
                return None;
            }
            first = first.min(index);
            last = last.max(index);
        }
    }
    let previous = objects[..first].iter().rfind(&beside);
    let next = objects[last + 1..].iter().find(&beside);
    for (target, before, label) in [
        (previous, true, Text::ComponentMoveUp),
        (next, false, Text::ComponentMoveDown),
    ] {
        let clicked = ui
            .add_enabled(target.is_some(), egui::Button::new(label.plain()))
            .clicked();
        if let Some(target) = target.filter(|_| clicked) {
            ui.close();
            return Some(HierarchyDestination::Sibling {
                id: target.id.clone(),
                before,
            });
        }
    }
    None
}

pub(super) struct ComponentWorkspace {
    session: ComponentSession,
    prefab_stage: Option<prefab_stage::PrefabStage>,
    pub(super) document_epoch: u64,
    ai_activity: component_ai_activity::RecentActivity,
    path: PathBuf,
    workspace_incarnation: u64,
    #[cfg(unix)]
    save_sequence: u64,
    #[cfg(unix)]
    pending_save: Option<persistence::PendingSave>,
    #[cfg(unix)]
    last_save: Option<serde_json::Value>,
    assets: Option<rot_assets::AssetStore>,
    runtime_asset_revision: Option<u64>,
    asset_error: Option<String>,
    asset_browser: asset_panel::Browser,
    prefab_files: BTreeMap<String, rot_assets::PrefabFile>,
    scene_files: component_declared_properties::SceneFiles,
    prefab_refresh_pending: bool,
    /// Prefab-only watcher updates need not publish a new asset catalog.
    prefab_generation: u64,
    material_files: BTreeMap<String, rot_assets::MaterialFile>,
    /// Animation Clip files in Assets by sidecar ID.
    animation_clip_files: BTreeMap<String, rot_assets::AnimationClipFile>,
    /// Timeline files in Assets by asset ID, refreshed with the clips.
    timeline_files: BTreeMap<String, rot_assets::TimelineFile>,
    /// The readable Timeline files, parsed, for previews and the Inspector.
    timeline_sequences: BTreeMap<String, rot_scene::timeline_sequence::TimelineSequence>,
    /// Material Function files in Assets by asset ID, refreshed with the clips.
    material_function_files: BTreeMap<String, rot_assets::MaterialFunctionFile>,
    /// Physics Material files in Assets by asset ID, refreshed with the
    /// clips.
    physics_material_files: BTreeMap<String, rot_assets::PhysicsMaterialFile>,
    /// The project's Sprite Atlas files and what they packed.
    sprite_atlases: sprite_atlas_files::SpriteAtlases,
    /// The Rig 2D window, while it is open.
    rig2d: Option<Box<rig2d_files::Window>>,
    /// The readable Material Function files, with their digests.
    material_functions: rot_scene::MaterialFunctionLibrary,
    /// Material Function problems already told in the Console.
    material_function_warnings: std::collections::BTreeSet<String>,
    /// Each accepted material file resolved: instances flattened onto
    /// their parents, with effective hashes. Rebuilt with `material_files`.
    material_resolved: BTreeMap<String, rot_scene::ResolvedMaterial>,
    /// Instance files whose parent is missing or broken, with the reason.
    /// They stay listed in Assets and open to choose another parent.
    broken_material_files: BTreeMap<String, (rot_assets::MaterialFile, String)>,
    applied_material_hashes: BTreeMap<String, String>,
    material_refresh_pending: bool,
    prefab_feedback: Option<prefabs::PrefabFeedback>,
    prefab_details_open: bool,
    unpack_prefab_draft: Option<prefabs::UnpackDraft>,
    pieces_dialog: Option<component_pieces::PiecesDialog>,
    #[cfg(any(target_os = "linux", windows))]
    asset_watcher: Option<super::project_assets::ProjectAssets>,
    #[cfg(any(target_os = "linux", windows))]
    own_files: own_files::OwnFiles,
    #[cfg(any(target_os = "linux", windows))]
    asset_picker: Option<(PathBuf, std::sync::mpsc::Receiver<Vec<PathBuf>>)>,
    /// A package being written or unpacked off the UI thread: what to tell
    /// the creator when it has finished. A cancelled dialog sends nothing.
    #[cfg(target_os = "linux")]
    package_job: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    #[cfg(any(target_os = "linux", windows))]
    asset_import: Option<std::sync::mpsc::Receiver<super::project_assets::ImportResult>>,
    #[cfg(any(target_os = "linux", windows))]
    asset_import_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Labels or import settings being changed on one or more assets.
    #[cfg(any(target_os = "linux", windows))]
    asset_batch: Option<component_asset_batch::PendingImports>,
    #[cfg(any(target_os = "linux", windows))]
    asset_move: Option<(String, PathBuf)>,
    #[cfg(any(target_os = "linux", windows))]
    asset_import_error: Option<String>,
    #[cfg(any(target_os = "linux", windows))]
    ai_asset_write: Option<asset_writes::PendingWrite>,
    #[cfg(any(target_os = "linux", windows))]
    ai_music: Option<music_mcp::Pending>,
    #[cfg(any(target_os = "linux", windows))]
    probe_bake: Option<probe_bake::ProbeBake>,
    #[cfg(any(target_os = "linux", windows))]
    probe_worker: Option<probe_bake::ProbeWorker>,
    #[cfg(any(target_os = "linux", windows))]
    lighting_bake: Option<lighting_bake::LightingBake>,
    #[cfg(any(target_os = "linux", windows))]
    lighting_freshness: lighting_bake::Freshness,
    #[cfg(any(target_os = "linux", windows))]
    ai_visual_script_write: Option<visual_script_source::PendingWrite>,
    #[cfg(any(target_os = "linux", windows))]
    script_review: script_review::ScriptReview,
    #[cfg(any(target_os = "linux", windows))]
    build_review: build_review::BuildReview,
    #[cfg(any(target_os = "linux", windows))]
    play_check_refresh: Option<play_check_refresh::RefreshRequest>,
    #[cfg(any(target_os = "linux", windows))]
    scene_request_review: scene_request::SceneRequestReview,
    #[cfg(any(target_os = "linux", windows))]
    handoff: handoff::Handoff,
    #[cfg(any(unix, windows))]
    ai_scene_list: Option<scene_list::PendingSceneList>,
    #[cfg(any(target_os = "linux", windows))]
    ai_asset_uses: Option<component_project_uses::PendingUses>,
    #[cfg(any(target_os = "linux", windows))]
    terrain_reply: Option<asset_writes::TerrainReply>,
    /// A script creation waiting for the new file to import.
    #[cfg(any(target_os = "linux", windows))]
    script_create: Option<script_create::PendingCreate>,
    #[cfg(windows)]
    material_create: Option<material_create::Pending>,
    /// Create > 3D Object > Terrain is writing its file: the parent the new
    /// object goes under once the mesh has imported.
    #[cfg(any(target_os = "linux", windows))]
    terrain_placement: Option<Option<String>>,
    /// The object a new terrain goes beside, and the side, when it is not
    /// placed at the origin.
    #[cfg(any(target_os = "linux", windows))]
    terrain_beside: Option<(String, rot_assets::TerrainSide)>,
    #[cfg(all(any(target_os = "linux", windows), feature = "inspection"))]
    inspection_asset_drop: bool,
    runtime: RuntimeUi,
    debugger: component_debugger::Debugger,
    game_hud: Option<component_hud::Draft>,
    hud_cache: rot_scene::hud::HudCache,
    hud_controls: hud_interaction::HudControls,
    workspace: Workspace,
    palette: Option<palette::Palette>,
    editor_scripts: editor_scripts::EditorScripts,
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) agent_panel: super::agent_panel::AgentPanel,
    project_settings: Option<ProjectPage>,
    startup_settings: Option<Result<super::project_startup::Observation, String>>,
    previous_game_name: String,
    player_settings: Option<Result<component_player::PlayerSettings, String>>,
    build_scenes_settings: Option<Result<component_build_scenes::BuildScenesSettings, String>>,
    build_configuration_rename: Option<component_build_configurations::Rename>,
    audio_settings: rot_scene::audio_mixer::AudioMixerSettings,
    /// Window → Audio Mixer.
    audio_mixer: audio_mixer_pane::MixerPane,
    /// Window → Animator.
    animator_graph: animator_graph::AnimatorGraph,
    /// Window → Behavior Tree.
    behavior_tree_graph: behavior_tree_graph::BehaviorTreeGraph,
    /// Project Settings → Game Variables, and the Visual Script menus.
    game_variables: component_game_variables::GameVariablesPage,
    shader_values: component_shader_values::ShaderValuesPage,
    localization_settings: Option<component_localization::LocalizationSettings>,
    localization_check: component_localization::LocalizationCheck,
    physics_settings: rot_scene::physics_settings::PhysicsSettings,
    physics_debug: component_collider::physics_debug_overlay::Overlay,
    physics_removal: Option<component_physics_settings::LayerRemoval>,
    physics_error: Option<String>,
    /// What the last Sorting Layers change did, when it needs saying.
    sorting_notice: Option<String>,
    input_settings_observation: Option<Result<super::project_startup::Observation, String>>,
    gamepads: rot_app::Gamepads,
    gamepad_poll_frame: Option<u64>,
    start_action_choice: String,
    start_target: Option<(super::project_startup::ScenePin, String)>,
    scene_picker: Option<ScenesPicker>,
    version_control: super::version_control::Tracker,
    /// The tutorial the creator is following.
    tutorial: Option<tutorial::Progress>,
    version_control_pane: version_control_pane::VersionControlPane,
    startup_project: Result<super::project_startup::ProjectDirectory, String>,
    #[cfg(any(unix, windows))]
    startup_context_cache: std::cell::RefCell<Option<super::project_startup::Observation>>,
    pub(super) play_checks: super::play_checks::Host,
    input_actions: crate::input_ui::InputUi,
    /// The project's Input Actions as last read; every scene uses them.
    pub(super) input_action_map: rot_scene::input::ActionMap,
    meshes: rot_app::MeshMap,
    textures: rot_app::TextureMap,
    /// `textures` as the last frame's language draws them.
    shown_textures: rot_app::language_textures::ShownTextures,
    /// The Scene view: its camera, draw mode and switches.
    view: scene_view::SceneView,
    /// The other Scene views, and which one the commands and tools use.
    views: scene_views::SceneViews,
    preview: Result<rot_render::component_preview::ComponentPreview, rot_scene::SceneError>,
    preview_world: Vec<DMat4>,
    component_markers: component_markers::Guides,
    /// Paints the Canvases in the world that the Scene view shows.
    scene_canvases: rot_app::GameUiWorld,
    particle_preview: component_particles::ScenePreview,
    sprite_preview: sprite_preview::ScenePreview,
    line_preview: component_ribbons::LinePreview,
    local_transform_copy: Option<Transform>,
    sequencer: component_sequencer::Sequencer,
    animation_preview: Option<component_animation_preview::AnimationPreview>,
    transform_tool: TransformTool,
    inspector_scrub: Option<viewport_transform::InspectorScrub>,
    /// The component number being dragged in the Inspector.
    value_preview: Option<component_value_preview::ValuePreview>,
    /// A dragged number was put back; the Inspector has yet to end the drag.
    value_drag_ended: bool,
    /// Counts the pictures drawn of dragged numbers.
    value_stamps: u64,
    value_budget: std::time::Duration,
    /// What the last refresh left out of the Scene view.
    view_filter: component_value_preview::ViewFilter,
    inspector_scrub_release: viewport_transform::PointerRelease,
    collider_tool: component_collider::ColliderTool,
    /// Drags of the handles editor scripts draw in the Scene view.
    script_handles: component_collider::script_handles::Tool,
    area_light_tool: component_collider::area_light::Tool,
    #[cfg(any(target_os = "linux", windows))]
    terrain_shape: terrain_shape_window::ShapeWindow,
    #[cfg(any(target_os = "linux", windows))]
    terrain_settings: terrain_settings_window::SettingsWindow,
    #[cfg(any(target_os = "linux", windows))]
    terrain_pictures: terrain_pictures::Pictures,
    #[cfg(any(target_os = "linux", windows))]
    terrain_tool: component_collider::terrain_sculpt::Tool,
    foliage_tool: component_collider::foliage::Tool,
    tile_tool: component_collider::tilemap_paint::Tool,
    collider_fit: Option<component_collider_fit::Picker>,
    collider_fit_feedback: Option<(u64, String, Text)>,
    rows: Vec<(usize, usize)>,
    /// The rows in Name order while the Hierarchy is sorted by name.
    hierarchy_name_order: Option<component_hierarchy_sort::NameOrder>,
    collapsed_objects: HashSet<String>,
    /// What the Hierarchy lists when the scene has folders.
    arranged: component_hierarchy_folders::Arranged,
    /// Hidden and locked, by a folder's place in the scene's list.
    folder_flags: Vec<ViewFlags>,
    /// The folder a click chose. See [`Self::folder`].
    current_folder: Option<String>,
    /// A folder row to focus, and whether to scroll to it.
    folder_focus: Option<(String, bool)>,
    /// Full rows in display order: the open rows, sorted when by name.
    /// `None` is every row in scene order.
    visible_rows: Option<Vec<usize>>,
    hierarchy_focus: Option<(usize, bool)>,
    hierarchy_clipboard_focus: Option<egui::Id>,
    scene_clipboard_focus: bool,
    /// What Rename, Duplicate and Delete act on.
    edit_target: component_edit_target::EditTarget,
    scene_clipboard_anchor: Option<egui::Id>,
    hierarchy_rename: Option<HierarchyRename>,
    hierarchy_name_click: Option<egui::Id>,
    hierarchy_search: component_hierarchy_search::Search,
    /// The Inspector's search field (P5B-260). Kept across selections.
    inspector_search: inspector_search::InspectorSearch,
    hierarchy_search_index: component_hierarchy_search::SearchIndex,
    hierarchy_search_reveal: Option<String>,
    /// Objects only the running game has, as Hierarchy rows in Play.
    runtime_rows: component_hierarchy_runtime::RuntimeRows,
    /// Script logs waiting, in order, for a frame that names their object,
    /// with the frames each has waited.
    held_logs: std::collections::VecDeque<(rot_behavior::ScriptLog, u8)>,
    /// Changes whenever `rows` or `visible_rows` change.
    hierarchy_layout: u64,
    parents: Vec<Option<usize>>,
    scene_view: SceneViewState,
    /// The remembered Scene view camera and saved views (P5B-259).
    saved_views: scene_saved_views::SavedViews,
    /// The scenes open beside this one (P5B-290); usually none.
    open_scenes: open_scenes::OpenScenes,
    /// Tools → Measure (P5B-259).
    measure: component_collider::scene_measure::MeasureTool,
    view_flags: Vec<ViewFlags>,
    isolation: Option<scene_isolation::Isolation>,
    selection: HashSet<String>,
    selection_anchor: Option<String>,
    selected_index: Option<usize>,
    /// The objects the Inspector stays on while the selection changes.
    /// `None` follows the selection. Not saved.
    inspector_lock: Option<HashSet<String>>,
    /// The one object the Inspector shows, as `selected_index` is for the
    /// selection. The drafts belong to it.
    inspected_index: Option<usize>,
    /// The Inspector's padlock was clicked this frame.
    inspector_lock_clicked: bool,
    selection_after_property: Option<DeferredSelection>,
    // The selected object's working copy also drives an active Transform scrub.
    // Text still being edited lives with the individual control.
    draft: Option<ObjectNode>,
    // Numeric input belongs to a particular version of a card. A replacement
    // can reuse its component ID while exposing a different set of fields.
    card_generations: Vec<u64>,
    animator_draft_revisions: BTreeMap<String, u64>,
    multi_draft: Option<MultiInspector>,
    material_draft: Option<component_material::Draft>,
    visual_script: Option<component_visual_script::Editor>,
    script_property: Option<component_property::Draft>,
    manual_property_menu_focus: Option<egui::Id>,
    script_declarations: std::cell::RefCell<component_declared_properties::Cache>,
    /// Console notes from MCP edits that dropped undeclared group fields.
    group_notes: std::cell::RefCell<Vec<String>>,
    sound_cue: Option<component_sound::Draft>,
    sound_audition: component_sound_audition::SoundAudition,
    music_composer: music_composer::Composer,
    #[cfg(any(target_os = "linux", windows))]
    render_sequence: component_render_sequence::RenderWindow,
    sensor_binding: Option<component_sensor::Draft>,
    display_draft: Option<component_display::Draft>,
    /// The missing sky panorama already reported, with the loaded texture count.
    sky_panorama_warned: Option<(String, usize)>,
    /// The unusable lookup table already reported, why, and the texture count.
    lookup_table_warned: Option<(String, String, usize)>,
    screen_color: rot_render::ScreenColorCache,
    pub(super) gpu_workers: rot_render::GpuWorkers,
    screen_color_renderer: Option<eframe::egui_wgpu::RenderState>,
    screen_color_context: Option<egui::Context>,
    camera_authoring: component_camera::Authoring,
    light_aim: Option<component_spot::AimPicker>,
    material_usage: component_material::Usage,
    asset_uses: Option<std::sync::Arc<component_asset_uses::AssetUses>>,
    asset_uses_dialog: Option<component_asset_uses::Dialog>,
    authoring_guides: Option<component_authoring_guides::Dialog>,
    pub(super) documentation: super::documentation::Documentation,
    asset_use_reveal: Option<(usize, String)>,
    edit_scene_during_play: bool,
    live_inspector: component_live::LiveInspectorState,
    component_picker: component_inspector::ComponentPicker,
    component_menu_picker: component_inspector::ComponentPicker,
    inspector_error: Option<String>,
    rejected_camera_output_revision: Option<u64>,
    error: Option<String>,
    console: crate::console::Console,
    pub(super) profiler: super::profiler::Profiler,
    frame_debugger: super::frame_debugger::FrameDebugger,
    undo_history: component_undo_history::UndoHistory,
    dock: Option<egui_tiles::Tree<Pane>>,
    other_dock: Option<egui_tiles::Tree<Pane>>,
    active_layout: LayoutKind,
    layout_loaded: bool,
    layout_band: Option<bool>,
    dock_dirty: bool,
    /// `dock_ui` has taken `dock` out while panes draw.
    dock_borrowed: bool,
    /// Dock changes a pane asked for while `dock_ui` held the tree.
    dock_requests: Vec<component_dock::DockRequest>,
    /// The maximized pane and the saved named layouts.
    dock_layouts: component_dock::DockLayouts,
    /// Panes in their own windows; their tiles stay in `dock`, hidden.
    popped: component_dock::PoppedPanes,
    dock_dragging: bool,
    closing_tabs: Vec<egui_tiles::TileId>,
    pane_focus: Option<(Pane, Option<u64>)>,
    painted_viewports: [Option<PaintedViewport>; 2],
    live_views: Vec<rot_render::ViewKey>,
    viewport_presentation_frame: Option<u64>,
    focused_view: rot_render::ViewKey,
    draw_camera_preview: bool,
    camera_preview: component_camera::CameraPreview,
    material_preview: component_material::Preview,
    model_shapes: component_model_shapes::Preview,
    open_path: Option<String>,
    project_switch: Option<ProjectSwitch>,
    new_scene: Option<component_new_scene::NewScene>,
    open_focused: bool,
    browser: project_picker::FileBrowser,
    #[cfg(any(target_os = "linux", windows))]
    build: super::component_build::BuildUi,
    /// Play's extra players and the cook that starts them.
    #[cfg(any(target_os = "linux", windows))]
    extra_players: super::extra_players::ExtraPlayers,
    #[cfg(any(target_os = "linux", windows))]
    build_after_save: Option<Action>,
    native_close: Option<NativeClose>,
    close_pending: bool,
    close_prompt_focused: bool,
    clear_play_save_data_pending: bool,
    close_approved: bool,
    /// The Exit prompt in front of the user returns to the project hub.
    close_to_hub: bool,
    pub(super) hub_requested: bool,
    /// Objects copied by Copy or Cut. The operating system clipboard is not used.
    object_clip: Option<ObjectClipboard>,
    focus_game_requested: bool,
    game_view: component_game::GameView,
    about_requested: bool,
    url_request: Option<String>,
    pub(super) recovery_requested: bool,
    #[cfg(any(unix, windows))]
    capture: capture::ComponentCapture,
    #[cfg(any(unix, windows))]
    pub(super) request_connection: bool,
    #[cfg(any(unix, windows))]
    pub(super) revoke_ai_connection: bool,
    /// Prefab instance marks for Hierarchy rows, rebuilt with the rows.
    prefab_marks: prefab_marks::Marks,
    /// The Inspector's Overrides list and its Apply All question.
    prefab_change: Option<prefab_change::Draft>,
    prefab_overrides: prefab_overrides::State,
    /// Assets > Create > Lua Completion Files: its question or result.
    lua_completion: lua_completion::State,
}

pub(super) fn project_directory(scene_path: &std::path::Path) -> &std::path::Path {
    scene_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeClose {
    Ready,
    AfterInput,
}

pub(super) enum HistoryStepError {
    PlayActive,
    Scene(SceneError),
}

impl HistoryStepError {
    pub(super) fn is_player_profile_conflict(&self) -> bool {
        matches!(self, Self::Scene(SceneError::Invalid(reason))
            if reason == super::project_startup::PLAYER_HISTORY_CHANGED)
    }
}

impl ComponentWorkspace {
    pub(super) fn new(path: PathBuf, session: ComponentSession) -> Self {
        Self::open_in_project(path, session, None)
    }
    #[cfg(test)]
    pub(super) fn test_parts(
        &mut self,
    ) -> (&mut ComponentSession, &mut Option<rot_assets::AssetStore>) {
        (&mut self.session, &mut self.assets)
    }
    /// Takes the meshes of the attached asset store, as loading does.
    #[cfg(test)]
    pub(super) fn test_adopt_meshes(&mut self) {
        if let Some(store) = &self.assets {
            self.meshes = store.mesh_snapshots();
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn test_adopt_prefabs(&mut self, mut files: Vec<rot_assets::PrefabFile>) {
        let mut issues = Vec::new();
        self.adopt_prefabs(&mut files, &mut issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn test_adopt_materials(
        &mut self,
        mut files: Vec<rot_assets::MaterialFile>,
    ) -> Vec<rot_assets::ProjectFileIssue> {
        let mut issues = Vec::new();
        self.adopt_material_files(&mut files, &mut issues);
        issues
    }

    pub(super) fn open_in_project(
        path: PathBuf,
        session: ComponentSession,
        mut prior: Option<&mut Self>,
    ) -> Self {
        let mut editor = Self::assemble(path, session, prior.as_deref_mut());
        if let Some(prior) = prior {
            editor.take_kept_scenes(prior);
        }
        editor.load_editor_scripts();
        editor
    }

    /// The workspace without its editor scripts: none of them is read.
    pub(super) fn assemble(
        path: PathBuf,
        session: ComponentSession,
        prior: Option<&mut Self>,
    ) -> Self {
        let mut prior = prior.filter(|prior| {
            prior
                .startup_project
                .as_ref()
                .is_ok_and(|project| project.direct_sibling(&path))
        });
        let object_clip = prior
            .as_deref_mut()
            .and_then(|prior| prior.object_clip.take())
            .map(ObjectClipboard::inherit);
        // A tutorial goes on in another scene of its project.
        let tutorial = prior.as_deref_mut().and_then(|prior| prior.tutorial.take());
        let (assets, asset_error) = match prior.as_deref_mut() {
            Some(prior) => (prior.assets.take(), prior.asset_error.take()),
            None => {
                #[cfg(any(target_os = "linux", windows))]
                {
                    (None, None)
                }
                #[cfg(not(any(target_os = "linux", windows)))]
                match rot_assets::AssetStore::open_project(project_directory(&path)) {
                    Ok((assets, diagnostics)) => (Some(assets), diagnostics.into_iter().next()),
                    Err(error) => (None, Some(error.to_string())),
                }
            }
        };
        let startup_project =
            super::project_startup::ProjectDirectory::capture(project_directory(&path));
        let observed_settings = startup_project
            .as_ref()
            .ok()
            .and_then(|project| project.observe().ok());
        let audio_settings = observed_settings
            .as_ref()
            .and_then(|observed| observed.audio_settings().ok())
            .unwrap_or_default();
        let physics_settings = observed_settings
            .as_ref()
            .and_then(|observed| observed.physics_settings().ok())
            .unwrap_or_default();
        let game_variables = component_game_variables::GameVariablesPage::new(
            observed_settings
                .as_ref()
                .and_then(|observed| observed.game_variables().ok())
                .unwrap_or_default(),
        );
        let shader_values = component_shader_values::ShaderValuesPage::new(
            observed_settings
                .as_ref()
                .and_then(|observed| observed.shader_values().ok())
                .unwrap_or_default(),
        );
        let input_action_map = observed_settings
            .as_ref()
            .and_then(|observed| observed.input_actions().ok())
            .unwrap_or_default();
        let mut runtime = RuntimeUi::default();
        runtime.set_audio_settings(audio_settings.clone());
        if let Some(input) = observed_settings.and_then(|observed| observed.input_settings().ok()) {
            runtime.set_input_settings(input);
        }
        let projection = rot_render::component_preview::project_editor_with_world(
            session.scene(),
            &BTreeSet::new(),
            BTreeSet::new(),
            physics_settings.sorting_layers(),
        );
        let (preview, preview_world) = match projection {
            Ok((preview, world)) => (
                Ok(preview.with_object_layers(session.scene(), &physics_settings)),
                world,
            ),
            Err(error) => (Err(error), Vec::new()),
        };
        let (
            meshes,
            textures,
            mut asset_browser,
            prefab_files,
            material_files,
            material_resolved,
            broken_material_files,
            applied_material_hashes,
        ) = match prior.as_deref_mut() {
            Some(prior) => (
                std::mem::take(&mut prior.meshes),
                std::mem::take(&mut prior.textures),
                {
                    let mut browser = std::mem::take(&mut prior.asset_browser);
                    browser.cancel_file_operations();
                    browser
                },
                std::mem::take(&mut prior.prefab_files),
                std::mem::take(&mut prior.material_files),
                std::mem::take(&mut prior.material_resolved),
                std::mem::take(&mut prior.broken_material_files),
                // What the previous scene's copies matched, not this one's.
                Default::default(),
            ),
            None => (
                assets
                    .as_ref()
                    .map_or_else(Default::default, rot_assets::AssetStore::mesh_snapshots),
                assets
                    .as_ref()
                    .map_or_else(Default::default, rot_assets::AssetStore::texture_snapshots),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        };
        let animation_clip_files = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.animation_clip_files))
            .unwrap_or_default();
        let timeline_files = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.timeline_files))
            .unwrap_or_default();
        let timeline_sequences = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.timeline_sequences))
            .unwrap_or_default();
        let material_function_files = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.material_function_files))
            .unwrap_or_default();
        let physics_material_files = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.physics_material_files))
            .unwrap_or_default();
        let sprite_atlases = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.sprite_atlases))
            .unwrap_or_default();
        let material_functions = prior
            .as_deref_mut()
            .map(|prior| std::mem::take(&mut prior.material_functions))
            .unwrap_or_default();
        let debugger = component_debugger::Debugger::after(
            prior.as_deref_mut().map(|prior| &mut prior.debugger),
        );
        asset_browser.selected = None;
        let mut preview = preview;
        if let Ok(preview) = &mut preview {
            // Only a missing parent fails here, and that refused above.
            let _ = preview.set_ground(session.scene(), &meshes);
        }
        let fit = !session.scene().objects.is_empty();
        let (rows, parents) = hierarchy_rows(&session.scene().objects);
        let component_markers = component_markers::guides(session.scene(), &rows, &parents);
        let mut editor = Self {
            preview,
            preview_world,
            component_markers,
            particle_preview: Default::default(),
            sprite_preview: Default::default(),
            line_preview: Default::default(),
            local_transform_copy: None,
            sequencer: Default::default(),
            animation_preview: None,
            transform_tool: TransformTool::default(),
            inspector_scrub: None,
            value_preview: None,
            value_drag_ended: false,
            value_stamps: 0,
            // Tests run unoptimized on busy computers and set their own.
            value_budget: if cfg!(test) {
                std::time::Duration::MAX
            } else {
                component_value_preview::MOVEMENT_BUDGET
            },
            view_filter: Default::default(),
            inspector_scrub_release: viewport_transform::PointerRelease::Idle,
            collider_tool: Default::default(),
            script_handles: Default::default(),
            area_light_tool: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            terrain_shape: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            terrain_settings: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            terrain_pictures: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            terrain_tool: Default::default(),
            foliage_tool: Default::default(),
            tile_tool: Default::default(),
            collider_fit: None,
            collider_fit_feedback: None,
            rows,
            collapsed_objects: HashSet::new(),
            arranged: Default::default(),
            folder_flags: Vec::new(),
            current_folder: None,
            folder_focus: None,
            hierarchy_name_order: None,
            visible_rows: None,
            hierarchy_focus: None,
            hierarchy_clipboard_focus: None,
            scene_clipboard_focus: false,
            edit_target: Default::default(),
            scene_clipboard_anchor: None,
            hierarchy_rename: None,
            hierarchy_name_click: None,
            hierarchy_search: Default::default(),
            inspector_search: Default::default(),
            hierarchy_search_index: Default::default(),
            runtime_rows: Default::default(),
            held_logs: Default::default(),
            hierarchy_layout: 0,
            hierarchy_search_reveal: None,
            parents,
            scene_view: SceneViewState::default(),
            saved_views: Default::default(),
            open_scenes: Default::default(),
            measure: Default::default(),
            view_flags: Vec::new(),
            isolation: None,
            palette: None,
            editor_scripts: Default::default(),
            audio_mixer: Default::default(),
            animator_graph: Default::default(),
            behavior_tree_graph: Default::default(),
            project_settings: None,
            startup_settings: None,
            previous_game_name: String::new(),
            player_settings: None,
            build_scenes_settings: None,
            build_configuration_rename: None,
            audio_settings,
            game_variables,
            shader_values,
            localization_settings: None,
            localization_check: Default::default(),
            shown_textures: Default::default(),
            physics_settings,
            physics_debug: Default::default(),
            physics_removal: None,
            physics_error: None,
            sorting_notice: None,
            input_settings_observation: None,
            gamepads: Default::default(),
            gamepad_poll_frame: None,
            start_action_choice: String::new(),
            start_target: None,
            scene_picker: None,
            version_control: Default::default(),
            tutorial,
            version_control_pane: Default::default(),
            startup_project,
            #[cfg(any(unix, windows))]
            startup_context_cache: Default::default(),
            play_checks: Default::default(),
            input_actions: Default::default(),
            input_action_map,
            session,
            ai_activity: Default::default(),
            prefab_stage: None,
            document_epoch: 0,
            path,
            workspace_incarnation: super::GENERATION
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            #[cfg(unix)]
            save_sequence: 0,
            #[cfg(unix)]
            pending_save: None,
            #[cfg(unix)]
            last_save: None,
            assets,
            runtime_asset_revision: None,
            asset_error,
            asset_browser,
            prefab_files,
            scene_files: Default::default(),
            prefab_refresh_pending: false,
            prefab_generation: 0,
            material_files,
            animation_clip_files,
            timeline_files,
            timeline_sequences,
            material_function_files,
            physics_material_files,
            sprite_atlases,
            rig2d: None,
            material_functions,
            material_function_warnings: Default::default(),
            material_resolved,
            broken_material_files,
            applied_material_hashes,
            material_refresh_pending: false,
            prefab_feedback: None,
            prefab_details_open: false,
            unpack_prefab_draft: None,
            pieces_dialog: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_watcher: prior.and_then(|prior| prior.asset_watcher.take()),
            #[cfg(any(target_os = "linux", windows))]
            own_files: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            asset_picker: None,
            #[cfg(target_os = "linux")]
            package_job: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_import: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_import_cancel: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_batch: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_move: None,
            #[cfg(any(target_os = "linux", windows))]
            asset_import_error: None,
            #[cfg(any(target_os = "linux", windows))]
            ai_asset_write: None,
            #[cfg(any(target_os = "linux", windows))]
            ai_music: None,
            #[cfg(any(target_os = "linux", windows))]
            probe_bake: None,
            #[cfg(any(target_os = "linux", windows))]
            probe_worker: None,
            #[cfg(any(target_os = "linux", windows))]
            lighting_bake: None,
            #[cfg(any(target_os = "linux", windows))]
            lighting_freshness: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            ai_visual_script_write: None,
            #[cfg(any(target_os = "linux", windows))]
            script_review: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            build_review: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            play_check_refresh: None,
            #[cfg(any(target_os = "linux", windows))]
            scene_request_review: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            handoff: Default::default(),
            #[cfg(any(unix, windows))]
            ai_scene_list: None,
            #[cfg(any(target_os = "linux", windows))]
            ai_asset_uses: None,
            #[cfg(any(target_os = "linux", windows))]
            terrain_reply: None,
            #[cfg(any(target_os = "linux", windows))]
            script_create: None,
            #[cfg(windows)]
            material_create: None,
            #[cfg(any(target_os = "linux", windows))]
            terrain_placement: None,
            #[cfg(any(target_os = "linux", windows))]
            terrain_beside: None,
            #[cfg(all(any(target_os = "linux", windows), feature = "inspection"))]
            inspection_asset_drop: false,
            runtime,
            debugger,
            game_hud: None,
            hud_cache: Default::default(),
            hud_controls: Default::default(),
            workspace: Workspace::detached(),
            meshes,
            textures,
            scene_canvases: Default::default(),
            view: scene_view::SceneView::new(fit),
            views: Default::default(),
            selected_index: None,
            inspector_lock: None,
            inspected_index: None,
            inspector_lock_clicked: false,
            selection: HashSet::new(),
            selection_anchor: None,
            selection_after_property: None,
            draft: None,
            card_generations: Vec::new(),
            animator_draft_revisions: BTreeMap::new(),
            multi_draft: None,
            material_draft: None,
            visual_script: None,
            script_property: None,
            manual_property_menu_focus: None,
            script_declarations: Default::default(),
            group_notes: Default::default(),
            sound_cue: None,
            sound_audition: Default::default(),
            music_composer: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            render_sequence: Default::default(),
            sensor_binding: None,
            display_draft: None,
            sky_panorama_warned: None,
            lookup_table_warned: None,
            screen_color: Default::default(),
            gpu_workers: Default::default(),
            screen_color_renderer: None,
            screen_color_context: None,
            light_aim: None,
            camera_authoring: Default::default(),
            material_usage: component_material::Usage::default(),
            asset_uses: None,
            asset_uses_dialog: None,
            authoring_guides: None,
            documentation: Default::default(),
            asset_use_reveal: None,
            edit_scene_during_play: false,
            live_inspector: Default::default(),
            component_picker: Default::default(),
            component_menu_picker: Default::default(),
            inspector_error: None,
            rejected_camera_output_revision: None,
            error: None,
            console: crate::console::Console::default(),
            profiler: Default::default(),
            frame_debugger: Default::default(),
            undo_history: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            agent_panel: super::agent_panel::AgentPanel::default(),
            dock: None,
            other_dock: None,
            active_layout: LayoutKind::Default,
            layout_loaded: false,
            layout_band: None,
            dock_dirty: false,
            dock_borrowed: false,
            dock_requests: Vec::new(),
            dock_layouts: Default::default(),
            popped: Default::default(),
            dock_dragging: false,
            closing_tabs: Vec::new(),
            pane_focus: None,
            painted_viewports: Default::default(),
            live_views: Vec::with_capacity(3),
            viewport_presentation_frame: None,
            focused_view: Default::default(),
            draw_camera_preview: false,
            camera_preview: Default::default(),
            material_preview: Default::default(),
            model_shapes: Default::default(),
            open_path: None,
            project_switch: None,
            new_scene: None,
            open_focused: false,
            browser: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            build: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            extra_players: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            build_after_save: None,
            native_close: None,
            close_pending: false,
            close_prompt_focused: false,
            clear_play_save_data_pending: false,
            close_approved: false,
            close_to_hub: false,
            hub_requested: false,
            object_clip,
            focus_game_requested: false,
            game_view: Default::default(),
            about_requested: false,
            url_request: None,
            recovery_requested: false,
            #[cfg(any(unix, windows))]
            capture: Default::default(),
            #[cfg(any(unix, windows))]
            request_connection: false,
            #[cfg(any(unix, windows))]
            revoke_ai_connection: false,
            prefab_marks: Default::default(),
            prefab_change: None,
            prefab_overrides: Default::default(),
            lua_completion: Default::default(),
        };
        if let Some(assets) = editor.assets.take() {
            let mut issues = Vec::new();
            let prefabs: Vec<_> = editor.prefab_files.values().cloned().collect();
            let materials = if editor.material_files.is_empty() {
                let (mut mats, mat_issues) = assets.read_project_materials();
                issues.extend(mat_issues);
                editor.adopt_material_files(&mut mats, &mut issues);
                mats
            } else {
                issues.extend(editor.broken_material_issues());
                editor
                    .material_files
                    .values()
                    .chain(editor.broken_material_files.values().map(|(file, _)| file))
                    .cloned()
                    .collect()
            };
            editor
                .asset_browser
                .refresh(&assets, Vec::new(), &issues, &prefabs, &materials);
            editor.assets = Some(assets);
        }
        #[cfg(any(target_os = "linux", windows))]
        editor.reconcile_opened();
        editor.select(
            editor
                .session
                .scene()
                .objects
                .first()
                .map(|object| object.id.clone()),
        );
        editor.refresh_disclosure();
        editor
    }

    pub(super) fn agent_prefab_name(&self) -> Option<&str> {
        self.prefab_stage.as_ref().map(|stage| stage.name())
    }

    #[cfg(any(target_os = "linux", windows))]
    fn agent_scene_key(&self) -> Option<super::agent_panel::SavedSceneKey> {
        if self.prefab_stage.is_some() {
            return None;
        }
        super::agent_panel::SavedSceneKey::from_pin(&self.session.file_pin()?)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn restore_scene_conversation(
        &mut self,
        previous: &mut Self,
        pin: &super::project_startup::ScenePin,
    ) {
        if !previous.agent_panel.has_scene_conversations() {
            return;
        }
        let (Ok(previous_project), Ok(project)) =
            (&previous.startup_project, &self.startup_project)
        else {
            return;
        };
        if !pin.matches_project(previous_project)
            || !pin.matches_project(project)
            || !previous_project.direct_sibling(&previous.path)
        {
            return;
        }
        let Some(arriving) = self.agent_scene_key() else {
            return;
        };
        let leaving = previous.agent_scene_key();
        self.agent_panel = previous.agent_panel.for_sibling_scene(leaving, arriving);
    }

    #[cfg(any(target_os = "linux", windows))]
    fn can_manage_saved_conversation(&self) -> bool {
        self.prefab_stage.is_none()
            && self.startup_project.is_ok()
            && self.session.path().is_some()
            && !self.session.is_dirty()
            && !self.inspector_changed()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn manage_saved_conversation(
        &mut self,
        action: super::agent_panel::ConversationAction,
    ) {
        let (key, _scene_pin) = match self.conversation_management_key(action) {
            Ok((key, pin)) => (Ok(key), pin),
            Err(error) => (Err(error), None),
        };
        self.agent_panel.save_or_forget_conversation(
            action,
            self.startup_project.as_ref().ok(),
            key,
        );
    }

    #[cfg(any(target_os = "linux", windows))]
    fn conversation_management_key(
        &self,
        action: super::agent_panel::ConversationAction,
    ) -> Result<
        (
            super::agent_panel::SavedSceneKey,
            Option<super::project_startup::SavedSceneReadPin>,
        ),
        String,
    > {
        let save_scene = Text::AgentConversationSaveScene.plain();
        let saved = self
            .can_manage_saved_conversation()
            .then(|| self.session.saved_pin())
            .flatten()
            .ok_or(save_scene)?;
        let pin =
            if matches!(action, super::agent_panel::ConversationAction::Save) {
                let project = self.startup_project.as_ref().map_err(|_| save_scene)?;
                Some(project.verify_saved_scene_for_read(
                    &saved,
                    Text::AgentConversationSceneChanged.plain(),
                )?)
            } else {
                None
            };
        let key = super::agent_panel::SavedSceneKey::from_pin(&saved).ok_or(save_scene)?;
        Ok((key, pin))
    }

    #[cfg(any(target_os = "linux", windows))]
    fn observe_agent_conversation(&mut self) {
        if self.prefab_stage.is_none() && self.agent_panel.needs_conversation_observation() {
            let key = self.agent_scene_key();
            self.agent_panel
                .observe_saved_conversation(self.startup_project.as_ref().ok(), key);
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn agent_script_fault_current(&self, fault: &crate::console::ScriptFault) -> bool {
        let source = fault.source.observe(self.assets.as_ref());
        self.prefab_stage.is_none()
            && self.document_epoch == fault.document_epoch
            && self.session.scene().id == fault.scene_id
            && source.status == super::script_assets::SourceStatus::Ready
            && source.current_source == Some(fault.source.source.as_str())
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn verify_agent_script_fault(&self, fault: &crate::console::ScriptFault) -> bool {
        self.agent_script_fault_current(fault)
            && self
                .assets
                .as_ref()
                .is_some_and(|assets| assets.verify_script(&fault.source.asset_id).is_ok())
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn draft_from_console_fault(&mut self, fault: crate::console::ScriptFault) {
        if self.authored_edit_pending() {
            return;
        }
        if !self.agent_script_fault_current(&fault) {
            self.error = Some(Text::AgentFaultChanged.plain().into());
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        self.observe_agent_conversation();
        if !self.agent_panel.attach_script_fault(fault) {
            self.error = Some(Text::AgentPanelAlreadyRunning.plain().into());
            return;
        }
        self.show_pane(component_dock::Pane::Agent, true);
    }

    #[cfg(any(target_os = "linux", windows))]
    fn agent_pane(&mut self, ui: &mut egui::Ui, env: component_dock::PaneEnv, listening: bool) {
        let enabled = !env.blocked && !env.asset_dialog && self.project_settings.is_none();
        if ui
            .add_enabled_ui(enabled, |ui| {
                self.show_agent_script_review_entry(ui);
                self.show_agent_play_check_refresh_request(ui);
                self.show_agent_build_review_entry(ui);
                self.show_agent_scene_request(ui) || self.show_agent_handoff(ui)
            })
            .inner
        {
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        self.observe_agent_conversation();
        #[cfg(target_os = "linux")]
        use super::agent_panel::AssetReference;
        use super::agent_panel::{
            Document, MaterialAttachmentCatalog, SendAvailability, SetupRoute,
        };
        let document = || {
            let scene = self
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&self.session.scene().id);
            Document::Scene(scene)
        };
        let document = self
            .prefab_stage
            .as_ref()
            .map_or_else(document, |stage| Document::Prefab(stage.name()));
        use super::agent_panel::selection::{self, Selection};
        let objects = &self.session.scene().objects;
        let selected = &self.selection;
        let parents = &self.parents;
        let view_flags = &self.view_flags;
        let hidden = |index: usize| view_flags.get(index).is_some_and(|flags| flags.hidden);
        let resolve = || selection::group(objects, selected, parents, &hidden);
        let selection = match selected.len() {
            0 => None,
            1 => self
                .selected_index
                .and_then(|index| selection::object(objects, parents, &hidden, index))
                .map(Selection::Single),
            count => Some(Selection::Group {
                count,
                resolve: &resolve,
            }),
        };
        let availability = if !enabled || env.transform_active {
            SendAvailability::Blocked
        } else if !self.ai_listening_allowed() {
            SendAvailability::Setup(SetupRoute::Preferences)
        } else if !listening {
            SendAvailability::Setup(SetupRoute::Connection)
        } else if self
            .agent_panel
            .attached_script_fault()
            .is_some_and(|fault| !self.agent_script_fault_current(fault))
        {
            SendAvailability::StaleFault
        } else {
            SendAvailability::Ready
        };
        #[cfg(any(target_os = "linux", windows))]
        let can_save_conversation = self.can_manage_saved_conversation();
        #[cfg(target_os = "linux")]
        let asset = self.agent_panel.attached_asset_key().and_then(|key| {
            AssetReference::find_attachment(
                self.assets.as_ref(),
                &self.prefab_files,
                Some(MaterialAttachmentCatalog {
                    files: &self.material_files,
                    resolved: &self.material_resolved,
                }),
                Some(&self.animation_clip_files),
                key,
            )
        });
        #[cfg(windows)]
        let asset = self.agent_panel.attached_asset_key().and_then(|key| {
            self.asset_browser.agent_asset_reference(
                self.assets.as_ref(),
                &self.prefab_files,
                MaterialAttachmentCatalog {
                    files: &self.material_files,
                    resolved: &self.material_resolved,
                },
                &self.animation_clip_files,
                &key.id,
                key.category,
            )
        });
        let setup = ui
            .add_enabled_ui(enabled, |ui| {
                self.agent_panel.show(
                    ui,
                    document,
                    selection,
                    asset,
                    availability,
                    #[cfg(any(target_os = "linux", windows))]
                    can_save_conversation,
                )
            })
            .inner;
        if let Some(setup) = setup {
            match setup {
                SetupRoute::Preferences => self.workspace.open_settings(SettingsPage::Ai),
                SetupRoute::Connection => {
                    self.command(Action::AiConnection);
                }
            }
            ui.ctx().request_repaint();
        }
    }

    // Called when a document connects to the editor, before it can start
    // GPU work. A transferred cache already shares this same owner.
    pub(super) fn attach_gpu_workers(&mut self, workers: &rot_render::GpuWorkers) {
        self.gpu_workers = workers.clone();
        self.screen_color = rot_render::ScreenColorCache::with_workers(workers.clone());
    }

    pub(super) fn adopt_screen_color_cache(&mut self, previous: &mut Self) {
        self.screen_color = std::mem::take(&mut previous.screen_color);
        self.screen_color_context = previous.screen_color_context.take();
    }

    pub(super) fn set_screen_color_context(&mut self, ctx: &egui::Context) {
        self.screen_color_context.get_or_insert_with(|| ctx.clone());
    }

    pub(super) fn set_screen_color_renderer(
        &mut self,
        renderer: Option<eframe::egui_wgpu::RenderState>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        if self
            .screen_color_renderer
            .as_ref()
            .map(|state| &state.device)
            != renderer.as_ref().map(|state| &state.device)
        {
            self.retire_probe_worker();
        }
        self.screen_color_renderer = renderer;
    }

    pub(super) fn set_metrics(&mut self, metrics: Option<rot_render::MetricsHandle>) {
        self.view.navigation.metrics = metrics;
    }

    pub(super) fn live_views(&self) -> &[rot_render::ViewKey] {
        &self.live_views
    }

    pub(super) fn set_game_metrics(&mut self, metrics: Option<rot_render::MetricsHandle>) {
        self.game_view.navigation.metrics = metrics;
    }

    pub(super) fn begin_profile_frame(&mut self, id: u64, seconds: Option<f32>) {
        let receipt = self.profiler.begin_frame(id, seconds);
        self.capture_profile_exception();
        for (_, navigation) in self.open_navigations() {
            navigation.profiler = None;
        }
        if self.game_view_active() {
            self.game_view.navigation.profiler = receipt;
        } else {
            self.view.navigation.profiler = receipt;
            self.game_view.navigation.profiler = None;
        }
    }

    pub(super) fn set_frame_cpu_seconds(&mut self, seconds: Option<f32>) {
        for (_, navigation) in self.open_navigations() {
            navigation.frame_cpu_seconds = seconds;
        }
        self.game_view.navigation.frame_cpu_seconds = seconds;
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn track_goal_revision(&mut self, owned: bool) {
        let revision = super::agent_panel::goal::Revision {
            epoch: self.document_epoch,
            scene: self.session.revision(),
            assets: self
                .runtime_asset_revision
                .or_else(|| self.assets.as_ref().map(rot_assets::AssetStore::revision)),
        };
        self.agent_panel.goal.update_revision(revision, owned);
    }

    /// The file the goal is kept with, while it can be read or written. It is
    /// read first also when the scene only has newer prefab copies: Save then
    /// gives the file another digest, and the goal goes with it.
    #[cfg(any(target_os = "linux", windows))]
    fn goal_pin(&self) -> Option<rot_scene::component_scene::SavedComponentPin> {
        if self.prefab_stage.is_some() {
            return None;
        }
        if self.agent_panel.goal.observed {
            self.session.saved_pin()
        } else {
            self.session.file_pin()
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn sync_goal(&mut self) {
        self.track_goal_revision(false);
        let unsaved =
            self.prefab_stage.is_some() || self.session.is_dirty() || self.session.path().is_none();
        let tracker = &mut self.agent_panel.goal;
        if tracker.unsaved && !unsaved && tracker.status().is_some() {
            tracker.dirty = true;
        }
        tracker.unsaved = unsaved;
        if tracker.storage_error || (tracker.observed && !tracker.dirty) || self.assets_loading() {
            return;
        }
        let Some(saved) = self.goal_pin() else {
            return;
        };
        let Some(key) = super::agent_panel::SavedSceneKey::from_pin(&saved) else {
            return;
        };
        let Ok(project) = &self.startup_project else {
            self.agent_panel.goal.storage_error = true;
            return;
        };
        let result = project
            .verify_saved_scene_for_read(&saved, Text::GoalChanged.plain())
            .and_then(|_pin| self.agent_panel.goal.sync_record(project, &key));
        self.agent_panel.goal.storage_error = result.is_err();
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn verify_goal_dispatch(&self) -> Result<(), String> {
        if self.ai_transition_pending()
            || self.authored_edit_pending()
            || self.assets_loading()
            || !self.agent_panel_visible()
        {
            return Err(Text::GoalUnavailable.plain().into());
        }
        if let Some(saved) = self
            .session
            .saved_pin()
            .filter(|_| self.prefab_stage.is_none())
        {
            self.startup_project
                .as_ref()
                .map_err(|_| Text::GoalChanged.plain())?
                .verify_saved_scene_for_read(&saved, Text::GoalChanged.plain())?;
        } else if self.prefab_stage.is_none() {
            self.session
                .verify_saved_base()
                .map_err(|_| Text::GoalChanged.plain())?;
        }
        Ok(())
    }

    fn observe_runtime(&mut self) {
        self.runtime.observe_component(
            RUNTIME_GENERATION,
            self.session.revision(),
            self.runtime_asset_revision
                .or_else(|| self.assets.as_ref().map(rot_assets::AssetStore::revision)),
            self.session.scene(),
        );
    }

    pub(super) fn play_check_workspace(
        &self,
    ) -> (&ComponentSession, Option<&rot_assets::AssetStore>) {
        (&self.session, self.assets.as_ref())
    }

    pub(super) fn play_check_project(
        &self,
    ) -> Result<super::project_startup::ProjectDirectory, String> {
        self.startup_project.clone()
    }

    pub(super) fn play_check_blocked(&self) -> bool {
        let blocked = self.clear_play_save_data_pending
            || self.prefab_stage.is_some()
            || self.close_pending
            || self.close_approved
            || self.project_switch.is_some()
            || self.open_path.is_some()
            || self.scene_picker.is_some()
            || self.new_scene.is_some();
        #[cfg(any(target_os = "linux", windows))]
        let blocked = blocked || self.asset_worker_busy() || self.ai_asset_write.is_some();
        #[cfg(any(target_os = "linux", windows))]
        let blocked = blocked
            || self.asset_publish_pending()
            || self.build.is_open()
            || self.build_after_save.is_some();
        blocked
    }

    pub(super) fn assets_loading(&self) -> bool {
        self.assets.is_none() && self.asset_error.is_none()
    }

    pub(super) fn play_recording_workspace(
        &self,
    ) -> Option<(&ComponentSession, Option<&rot_assets::AssetStore>)> {
        self.prefab_stage
            .is_none()
            .then_some((&self.session, self.assets.as_ref()))
    }

    pub(super) fn play_recording_controls(&self) -> (bool, bool) {
        (
            self.prefab_stage.is_none()
                && !self.runtime.in_play_mode()
                && !self.runtime.play_transition_pending(),
            self.runtime.recording_armed(),
        )
    }

    pub(super) fn play_recording_runtime(&mut self) -> &mut RuntimeUi {
        &mut self.runtime
    }

    pub(super) fn poll_runtime(&mut self, ctx: &egui::Context) {
        self.play_checks.poll();
        #[cfg(any(target_os = "linux", windows))]
        self.poll_play_check_refresh_request(ctx);
        for entry in self.play_checks.suite.take_console_entries() {
            self.console.push_entry(entry);
        }
        #[cfg(any(target_os = "linux", windows))]
        self.poll_assets(ctx);
        self.sprite_atlas_frame(ctx);
        self.poll_version_control(ctx);
        self.reconcile_materials();
        self.update_sound_audition();
        self.observe_runtime();
        self.runtime.poll(ctx);
        self.poll_play_recording();
        self.poll_music_composer(ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.poll_render_sequence(ctx);
        if self.runtime.in_play_mode() {
            self.particle_preview.clear();
            self.sprite_preview.clear();
        }
        self.poll_debugger();
        self.runtime.reload_scripts(ctx, self.assets.as_ref());
    }

    #[cfg(any(target_os = "linux", windows))]
    fn adopt_assets(&mut self, mut snapshot: super::project_assets::Snapshot) {
        self.keep_own_files(&mut snapshot);
        #[cfg(windows)]
        {
            self.asset_browser.folder_ids = snapshot.folder_ids;
        }
        self.adopt_prefabs(&mut snapshot.prefabs, &mut snapshot.issues);
        self.adopt_material_files(&mut snapshot.materials, &mut snapshot.issues);
        self.adopt_animation_clips(&mut snapshot.clips, &mut snapshot.issues);
        self.asset_browser.set_clips(&snapshot.clips);
        self.asset_browser.set_labels(snapshot.labels);
        for problem in self.asset_browser.set_addresses(snapshot.addresses) {
            self.console
                .push(crate::console::Level::Error, "Assets", problem);
        }
        self.asset_browser.refresh(
            &snapshot.store,
            snapshot.folders,
            &snapshot.issues,
            &snapshot.prefabs,
            &snapshot.materials,
        );
        self.version_control.request();
        self.meshes = snapshot.store.mesh_snapshots();
        self.ground_preview();
        self.textures = snapshot.store.texture_snapshots();
        self.shown_textures = Default::default();
        if self.runtime_asset_revision.is_none()
            || self.assets.as_ref().is_none_or(|previous| {
                previous.revision() != snapshot.store.revision()
                    && !snapshot.store.same_non_script_catalog(previous)
            })
        {
            self.runtime_asset_revision = Some(snapshot.store.revision());
        }
        self.assets = Some(snapshot.store);
        self.validate_animation_preview();
        self.asset_error = snapshot.warning;
    }

    #[cfg(any(target_os = "linux", windows))]
    fn poll_assets(&mut self, ctx: &egui::Context) {
        if self.asset_watcher.is_none() && self.asset_error.is_none() {
            match super::project_assets::ProjectAssets::start_with(
                project_directory(&self.path).to_path_buf(),
                ctx,
                &self.allowed_import_scripts(),
            ) {
                Ok(watcher) => self.asset_watcher = Some(watcher),
                Err(error) => self.asset_error = Some(error.to_string()),
            }
        }
        self.update_import_scripts();
        if let Some(update) = self
            .asset_watcher
            .as_ref()
            .and_then(|watcher| watcher.take_update())
        {
            match update {
                Ok(snapshot) => self.adopt_assets(snapshot),
                Err(error) => self.asset_error = Some(error),
            }
        }
        self.ask_for_own_files();
        #[cfg(any(target_os = "linux", windows))]
        self.terrain_preview_frame();
        self.reconcile_prefabs();
        self.look_at_open_scenes(ctx);
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn asset_import_frame(
        &mut self,
        ctx: &egui::Context,
        blocked: bool,
    ) {
        use std::sync::mpsc::TryRecvError;

        if let Some(import) = &self.asset_import {
            match import.try_recv() {
                Ok(super::project_assets::ImportResult {
                    errors,
                    cancelled,
                    #[cfg(target_os = "linux")]
                    created_script,
                    #[cfg(target_os = "linux")]
                    created_material,
                    created_terrain,
                    terrain_stroke,
                    unchanged,
                }) => {
                    self.asset_import = None;
                    #[cfg(target_os = "linux")]
                    self.finish_native_visual_script_save(&errors);
                    self.settle_terrain_stroke(&errors);
                    self.settle_terrain_shape(&errors);
                    self.settle_terrain_settings(&errors, unchanged);
                    if let Some(stroke) = terrain_stroke {
                        self.record_terrain_stroke(stroke);
                    }
                    if self.terrain_reply.is_some() {
                        if errors.is_empty() {
                            self.poll_assets(ctx);
                        }
                        self.finish_terrain_create(&errors, created_terrain, unchanged.is_none());
                    } else if self.terrain_placement.is_some() {
                        if errors.is_empty() {
                            self.poll_assets(ctx);
                        }
                        self.place_created_terrain(created_terrain);
                    }
                    if self.asset_import_cancel.take().is_some() {
                        self.poll_assets(ctx);
                        if errors.is_empty() {
                            self.console.push(
                                crate::console::Level::Info,
                                "Assets",
                                if cancelled {
                                    Text::StatusImportCancelled
                                } else {
                                    Text::StatusImportFinished
                                }
                                .plain(),
                            );
                        }
                    }
                    let moved = self.asset_move.take();
                    self.asset_import_error = match errors.as_slice() {
                        [] => None,
                        [first] => Some(first.clone()),
                        [first, rest @ ..] => {
                            Some(format!("{first} ({} more import errors)", rest.len()))
                        }
                    };
                    #[cfg(windows)]
                    if errors.is_empty() {
                        if let Some((id, destination)) = moved {
                            self.poll_assets(ctx);
                            self.select_moved_asset(id, &destination);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    if !self.finish_script_create(ctx, &errors, created_script.as_ref())
                        && errors.is_empty()
                    {
                        if let Some((id, destination)) = created_material {
                            self.poll_assets(ctx);
                            self.select_created_material(id, &destination);
                        } else if let Some((id, destination)) = moved {
                            self.poll_assets(ctx);
                            self.select_moved_asset(id, &destination);
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.asset_import = None;
                    self.asset_import_cancel = None;
                    self.asset_import_error = Some("The project asset worker stopped.".into());
                    self.asset_move = None;
                    #[cfg(target_os = "linux")]
                    {
                        self.finish_native_visual_script_save(&[
                            "The project asset worker stopped.".into(),
                        ]);
                        self.finish_script_create(
                            ctx,
                            &["The project asset worker stopped.".into()],
                            None,
                        );
                    }
                    self.finish_terrain_create(
                        &["The project asset worker stopped.".into()],
                        None,
                        false,
                    );
                    self.terrain_placement = None;
                    self.terrain_beside = None;
                    self.settle_terrain_stroke(&["The project asset worker stopped.".into()]);
                    self.settle_terrain_shape(&["The project asset worker stopped.".into()]);
                    self.settle_terrain_settings(
                        &["The project asset worker stopped.".into()],
                        None,
                    );
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if blocked {
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some(job) = &self.package_job {
            match job.try_recv() {
                Ok(result) => {
                    self.package_job = None;
                    self.finish_package(result);
                }
                Err(TryRecvError::Disconnected) => self.package_job = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.asset_import_controls_blocked() {
            return;
        }
        if let Some((folder, picked)) = &self.asset_picker {
            match picked.try_recv() {
                Ok(files) => {
                    let folder = folder.clone();
                    self.asset_picker = None;
                    self.queue_asset_import(folder, files);
                }
                Err(TryRecvError::Disconnected) => self.asset_picker = None,
                Err(TryRecvError::Empty) => {}
            }
        }

        if self.asset_picker.is_some() {
            return;
        }
        let dropped: Vec<_> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        self.queue_asset_import(self.asset_browser.import_folder(), dropped);
        #[cfg(feature = "inspection")]
        if self.asset_watcher.is_some() && !self.inspection_asset_drop {
            if let Some(paths) = std::env::var_os("ROT_INSPECTION_DROP") {
                self.inspection_asset_drop = true;
                self.queue_asset_import(
                    self.asset_browser.import_folder(),
                    std::env::split_paths(&paths).collect(),
                );
            }
        }
    }

    /// Ask where, then write or unpack a package off the UI thread.
    #[cfg(target_os = "linux")]
    fn start_package(&mut self, ctx: &egui::Context, export: bool) {
        use super::asset_packages;
        if self.asset_picker.is_some() || self.asset_import_busy() {
            self.asset_import_error = Some(Text::PackageBusy.plain().into());
            return;
        }
        let project = project_directory(&self.path).to_path_buf();
        let folder = self.asset_browser.import_folder();
        let ctx = ctx.clone();
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let report = |text: Text, done: asset_packages::Summary| {
                text.plain()
                    .replace("{files}", &done.files.to_string())
                    .replace("{folder}", &done.folder.display().to_string())
            };
            let result = if export {
                let name = folder
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Assets");
                crate::platform::dialogs::save_file(
                    Text::LabelExportPackage.plain(),
                    &project,
                    &format!("{name}.{}", asset_packages::EXTENSION),
                )
                .map(|destination| {
                    asset_packages::export(&project, &folder, &destination)
                        .map(|done| report(Text::PackageExported, done))
                })
            } else {
                crate::platform::dialogs::pick_file(
                    Text::LabelImportPackage.plain(),
                    Text::PackageFiles.plain(),
                    &[asset_packages::EXTENSION],
                )
                .map(|archive| {
                    asset_packages::import(&project, &archive)
                        .map(|done| report(Text::PackageImported, done))
                })
            };
            if let Some(result) = result {
                let _ = send.send(result);
            }
            ctx.request_repaint();
        });
        self.package_job = Some(receive);
    }

    /// Report a finished package and show what it brought into Assets.
    #[cfg(target_os = "linux")]
    fn finish_package(&mut self, result: Result<String, String>) {
        match result {
            Ok(message) => {
                self.asset_import_error = None;
                self.asset_browser.open = true;
                if let Some(watcher) = &self.asset_watcher {
                    if let Err(error) = watcher.refresh() {
                        self.asset_import_error = Some(error);
                    }
                }
                self.console.push(
                    crate::console::Level::Info,
                    Text::ComponentAssetsMenu.plain(),
                    message,
                );
            }
            Err(error) => {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::ComponentAssetsMenu.plain(),
                    error.clone(),
                );
                self.asset_import_error = Some(error);
            }
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn asset_import_controls_blocked(&self) -> bool {
        self.asset_browser.file_dialog_open()
            || self.authored_edit_pending()
            || self.project_settings.is_some()
            || !self.prefab_stage_allows(Action::ImportAsset)
    }

    #[cfg(any(target_os = "linux", windows))]
    fn asset_import_busy(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.package_job.is_some() {
            return true;
        }
        self.asset_worker_busy() || self.ai_asset_write.is_some() || self.asset_publish_pending()
    }

    #[cfg(any(target_os = "linux", windows))]
    fn can_pick_asset_files(&self) -> bool {
        !self.asset_import_controls_blocked()
            && !self.asset_import_busy()
            && self.asset_picker.is_none()
    }

    #[cfg(any(target_os = "linux", windows))]
    fn queue_asset_import(&mut self, folder: PathBuf, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.asset_browser.open = true;
        if self.asset_import_busy() {
            self.asset_import_error = Some(Text::AssetOperationBusy.plain().into());
            return;
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        match self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| "The project asset worker is unavailable.".into())
            .and_then(|watcher| watcher.import_files(folder, files, cancel.clone()))
        {
            Ok(reply) => {
                self.asset_import = Some(reply);
                self.asset_import_cancel = Some(cancel);
                self.asset_import_error = None;
            }
            Err(error) => self.asset_import_error = Some(error),
        }
    }

    pub(super) fn ai_document(&self) -> (&std::path::Path, &str, u64) {
        (
            &self.path,
            &self.host_session().scene().id,
            self.session.revision(),
        )
    }

    pub(super) fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    #[cfg(any(unix, windows))]
    pub(super) fn ai_workspace(&mut self) -> &mut Workspace {
        &mut self.workspace
    }

    #[cfg(any(unix, windows))]
    pub(super) fn ai_listening_allowed(&self) -> bool {
        self.workspace.prefs.allow_ai_connections
    }

    // Native camera authoring and the approved bridge share these transition guards.
    pub(super) fn ai_transition_pending(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if self.build.is_open() || self.build_after_save.is_some() {
            return true;
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.asset_publish_pending() {
            return true;
        }
        self.native_close == Some(NativeClose::Ready)
            || self.version_control_holds_the_project()
            || self.close_pending
            || self.close_approved
            || self.project_switch.is_some()
            || self.open_path.is_some()
            || self.scene_picker.is_some()
            || self.new_scene.is_some()
            || self.prefab_stage_exit_pending()
            || self.asset_browser.file_dialog_open()
    }

    /// Local input may still paint before a native close decision. Remote
    /// preparation must not take that opportunity to start publishing.
    pub(super) fn remote_publication_blocked(&self) -> bool {
        self.waiting_to_close() || self.ai_transition_pending()
    }

    pub(super) fn adopt_workspace(&mut self, mut workspace: Workspace) {
        // The layout file sits beside the adopted preferences file.
        self.dock = None;
        self.other_dock = None;
        self.dock_requests.clear();
        workspace.remember(&self.path);
        workspace.flush();
        match workspace.scene_view(&self.path) {
            Ok(state) => {
                let flagged = !state.hidden.is_empty()
                    || !state.locked.is_empty()
                    || !state.hidden_folders.is_empty()
                    || !state.locked_folders.is_empty();
                self.restore_view_camera(&state);
                self.scene_view = state;
                if flagged {
                    self.refresh_view();
                }
            }
            Err(error) => self.error = Some(error),
        }
        self.workspace = workspace;
        self.editor_scripts.answer_away = false;
        self.refresh_disclosure();
        if self.open_scenes.is_empty() {
            self.restore_open_scenes();
        } else {
            self.remember_open_scenes();
            self.refresh_view();
        }
        self.start_tutorial_of_new_project();
    }

    /// The scene is closing: its Scene view camera is remembered first.
    pub(super) fn take_workspace(&mut self) -> Workspace {
        self.remember_view_cameras();
        self.editor_scripts.answer_away = true;
        std::mem::replace(&mut self.workspace, Workspace::detached())
    }

    pub(super) fn report_scene_open_error(&mut self, error: String) {
        self.error = Some(error);
    }

    fn open_document(&mut self, path: &std::path::Path, save: bool) -> Option<OpenedScene> {
        if let Some(error) = self.commit_in_the_way() {
            self.error = Some(error);
            return None;
        }
        if save && !self.save_open_scenes() {
            return None;
        }
        match OpenedScene::open(path) {
            Ok(document) => Some(document),
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    fn select_from_panel(&mut self, ctx: &egui::Context, selection: DeferredSelection) {
        // A field in a popped-out window commits in that window's pass,
        // which follows the main window's.
        let popped_field =
            ctx.viewport_id() == egui::ViewportId::ROOT && self.popped.input.owns_input;
        // Another scene takes over between frames, never while this one is
        // being drawn.
        let another = matches!(selection, DeferredSelection::OtherScene(..));
        if component_field::owns_input(ctx) || popped_field || another {
            ctx.request_repaint();
            self.selection_after_property = Some(selection);
        } else {
            self.apply_panel_selection(ctx, selection);
        }
    }

    fn apply_panel_selection(&mut self, ctx: &egui::Context, selection: DeferredSelection) {
        match selection {
            DeferredSelection::Row {
                row,
                modifiers,
                focus,
            } => {
                self.select_row(row, modifiers);
                self.hierarchy_focus = focus;
            }
            DeferredSelection::Objects(ids) => {
                self.current_folder = None;
                self.leave_assets();
                self.selection = ids.into_iter().collect();
                self.selection_anchor = None;
                self.rebuild_draft();
            }
            DeferredSelection::Object(id) => self.select(id),
            DeferredSelection::Folder(id, additive) => self.select_folder(id, additive),
            DeferredSelection::OtherScene(number, id) => {
                if let Err(error) = self.activate_scene(number, id) {
                    self.error = Some(error);
                }
            }
            DeferredSelection::Frame(index) => self.select_and_frame_hierarchy_name(index),
        }
        ctx.request_repaint();
    }

    fn select(&mut self, id: Option<String>) {
        self.current_folder = None;
        self.leave_assets();
        self.selection.clear();
        self.selection.extend(id.iter().cloned());
        self.selection_anchor = id;
        self.rebuild_draft();
    }

    fn rebuild_draft(&mut self) {
        self.check_folder();
        self.rejected_camera_output_revision = None;
        self.transform_tool.cancel_surface();
        self.inspector_error = None;
        self.clear_animation_preview();
        self.inspector_scrub = None;
        // Another selection or scene: what was dragged is no longer shown.
        self.value_drag_ended |= self.value_preview.take().is_some();
        self.transform_tool.invalidate_target();
        #[cfg(any(unix, windows))]
        {
            self.capture.epoch += 1;
        }
        let objects = &self.session.scene().objects;
        let single = |ids: &HashSet<String>| {
            if ids.len() == 1 {
                objects.iter().position(|object| ids.contains(&object.id))
            } else {
                None
            }
        };
        self.selected_index = single(&self.selection);
        let inspected = self.inspector_lock.as_ref().unwrap_or(&self.selection);
        self.inspected_index = single(inspected);
        self.animator_draft_revisions.clear();
        let target = self.inspected_index.map(|index| &objects[index]);
        let components = target.map_or(&[][..], |object| object.components.as_slice());
        self.card_generations.resize(components.len(), 0);
        for (index, component) in components.iter().enumerate() {
            let prior = self
                .draft
                .as_ref()
                .and_then(|old| old.components.get(index));
            if prior != Some(component) || self.card_generations[index] == 0 {
                self.card_generations[index] =
                    super::GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        self.draft = target.cloned();
        self.multi_draft = if inspected.len() > 1 {
            let selected: Vec<&ObjectNode> = objects
                .iter()
                .filter(|object| inspected.contains(&object.id))
                .collect();
            MultiInspector::new(selected.iter().copied())
                .map(|draft| draft.with_scene(objects, &selected))
        } else {
            None
        };
    }

    fn select_row(&mut self, row: usize, modifiers: egui::Modifiers) {
        self.current_folder = None;
        self.leave_assets();
        let objects = &self.session.scene().objects;
        let id = objects[self.row_at(row).0].id.clone();
        let additive = modifiers.command || modifiers.ctrl;
        if modifiers.shift {
            let anchor = self.selection_anchor.as_deref().and_then(|id| {
                (0..self.visible_row_count()).find(|&row| objects[self.row_at(row).0].id == id)
            });
            if anchor.is_none() {
                self.selection_anchor = Some(id);
            }
            let anchor = anchor.unwrap_or(row);
            if !additive {
                self.selection.clear();
            }
            let rows = &self.rows;
            let visible = &self.visible_rows;
            self.selection
                .extend((anchor.min(row)..=anchor.max(row)).map(|row| {
                    let full = visible.as_ref().map_or(row, |visible| visible[row]);
                    objects[rows[full].0].id.clone()
                }));
        } else if additive {
            if !self.selection.remove(&id) {
                self.selection.insert(id.clone());
            }
            self.selection_anchor = Some(id);
        } else {
            self.select(Some(id));
            return;
        }
        self.rebuild_draft();
    }

    fn row_at(&self, row: usize) -> (usize, usize) {
        self.rows[self.full_row_at(row)]
    }

    fn full_row_at(&self, row: usize) -> usize {
        self.visible_rows
            .as_ref()
            .map_or(row, |visible| visible[row])
    }

    fn visible_row_count(&self) -> usize {
        self.visible_rows.as_ref().map_or(self.rows.len(), Vec::len)
    }

    fn visible_row_of(&self, index: usize) -> Option<usize> {
        (0..self.visible_row_count()).find(|&row| self.row_at(row).0 == index)
    }

    /// Whether the Hierarchy lists siblings by name.
    pub(super) fn hierarchy_by_name(&self) -> bool {
        self.workspace.prefs.hierarchy_by_name
    }

    /// Rebuild the Name order if the choice or the scene changed since it
    /// was built; true if the displayed rows changed. Quiet frames compare a
    /// flag and a revision.
    fn sync_hierarchy_order(&mut self) -> bool {
        let wanted = self.hierarchy_by_name().then(|| self.session.revision());
        if self
            .hierarchy_name_order
            .as_ref()
            .map(|order| order.revision)
            == wanted
        {
            return false;
        }
        self.refresh_disclosure();
        true
    }

    fn refresh_disclosure(&mut self) {
        self.hierarchy_layout += 1;
        self.hierarchy_name_order = self.hierarchy_by_name().then(|| {
            let revision = self.session.revision();
            match self.hierarchy_name_order.take() {
                Some(order) if order.revision == revision => order,
                _ => component_hierarchy_sort::NameOrder::build(
                    revision,
                    &self.session.scene().objects,
                    &self.rows,
                    &self.parents,
                ),
            }
        });
        let order = self.hierarchy_name_order.as_ref().map(|order| &order.rows);
        let scene = self.session.scene();
        if !scene.folders.list.is_empty() {
            let listed = component_hierarchy_folders::arrange(
                &scene.folders,
                &self.scene_view.closed_folders,
                &scene.objects,
                &self.rows,
                order.map(Vec::as_slice),
                &self.collapsed_objects,
                order.is_some(),
            );
            self.visible_rows = Some(listed.visible);
            self.arranged = component_hierarchy_folders::Arranged {
                visible: Vec::new(),
                ..listed
            };
            return;
        }
        self.arranged = Default::default();
        if self.collapsed_objects.is_empty() {
            self.visible_rows = order.cloned();
            return;
        }
        let mut hidden_below = None;
        let visible = self.visible_rows.get_or_insert_default();
        visible.clear();
        let objects = &self.session.scene().objects;
        let display: Box<dyn Iterator<Item = usize> + '_> = match order {
            Some(order) => Box::new(order.iter().copied()),
            None => Box::new(0..self.rows.len()),
        };
        for row in display {
            let (index, depth) = self.rows[row];
            if hidden_below.is_some_and(|parent_depth| depth > parent_depth) {
                continue;
            }
            visible.push(row);
            hidden_below = self
                .collapsed_objects
                .contains(&objects[index].id)
                .then_some(depth);
        }
    }

    /// Scene Order or Name, in the Hierarchy's header.
    pub(super) fn hierarchy_sort_control(&mut self, ui: &mut egui::Ui) {
        let by_name = self.hierarchy_by_name();
        let shown = if by_name {
            Text::HierarchySortName
        } else {
            Text::HierarchySortSceneOrder
        }
        .plain();
        let focus = super::combo_focus::ComboFocus::capture(ui, "hierarchy_sort");
        let mut chosen = None;
        let combo = egui::ComboBox::from_id_salt("hierarchy_sort")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (value, text) in [
                    (false, Text::HierarchySortSceneOrder),
                    (true, Text::HierarchySortName),
                ] {
                    if ui
                        .selectable_label(by_name == value, text.plain())
                        .clicked()
                    {
                        chosen = Some(value);
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, chosen.is_some());
        crate::ui_kit::name_control(
            &combo.response,
            egui::Role::ComboBox,
            Text::HierarchySort.plain(),
            Some(shown),
        );
        combo.response.on_hover_text(Text::HierarchySortTip.plain());
        if let Some(by_name) = chosen {
            self.set_hierarchy_by_name(by_name);
        }
    }

    /// Remember the Hierarchy's order in the editor's settings. The scene
    /// is not touched.
    pub(super) fn set_hierarchy_by_name(&mut self, by_name: bool) {
        if self.workspace.prefs.hierarchy_by_name == by_name {
            return;
        }
        self.workspace.prefs.hierarchy_by_name = by_name;
        self.workspace.changed();
        self.workspace.flush();
        self.hierarchy_rename = None;
        self.refresh_disclosure();
    }

    fn toggle_disclosure(&mut self, index: usize) {
        let id = &self.session.scene().objects[index].id;
        if !self.collapsed_objects.remove(id) {
            self.collapsed_objects.insert(id.clone());
        }
        self.refresh_disclosure();
    }

    fn reveal_hierarchy_ancestors(&mut self, index: usize) {
        let id = self.session.scene().objects[index].id.clone();
        self.reveal_folder_of(&id);
        let objects = &self.session.scene().objects;
        let mut parent = self.parents[index];
        let mut changed = false;
        while let Some(index) = parent {
            changed |= self.collapsed_objects.remove(&objects[index].id);
            parent = self.parents[index];
        }
        if changed {
            self.refresh_disclosure();
        }
    }

    fn hierarchy_rename_available(&self) -> bool {
        !self.runtime.in_play_mode()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
    }

    fn begin_hierarchy_rename(&mut self, index: usize, scroll: bool) {
        if !self.hierarchy_rename_available() {
            return;
        }
        let object = &self.session.scene().objects[index];
        self.hierarchy_rename = Some(HierarchyRename {
            index,
            folder: false,
            id: object.id.clone(),
            revision: self.session.revision(),
            name: object.name.clone(),
            focus: true,
            field_id: None,
            error: None,
        });
        if scroll {
            self.hierarchy_focus = Some((index, true));
        }
        self.hierarchy_name_click = None;
    }

    pub(super) fn rename_object(
        &mut self,
        revision: u64,
        id: &str,
        name: String,
    ) -> Result<u64, SceneError> {
        let mut renamed = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == id)
            .cloned()
            .ok_or_else(|| SceneError::ObjectNotFound(id.to_owned()))?;
        renamed.name = name;
        self.session.put_object(revision, renamed)
    }

    pub(super) fn delete_subtrees(
        &mut self,
        revision: u64,
        ids: &[&str],
    ) -> Result<u64, SceneError> {
        let along = self.session.added_children_deleted_with(ids);
        let next = self.session.remove_subtrees(revision, ids)?;
        self.warn_deleted_children(&along);
        Ok(next)
    }

    pub(super) fn history_step(
        &mut self,
        revision: u64,
        undo: bool,
    ) -> Result<u64, HistoryStepError> {
        if self.prefab_stage.is_some() {
            return if undo {
                self.session.undo(revision)
            } else {
                self.session.redo(revision)
            }
            .map_err(HistoryStepError::Scene);
        }
        if self.runtime.in_play_mode()
            && component_input_actions::InputActionsProfile::written_by(
                self.session.pending_project_file(undo),
            )
        {
            return Err(HistoryStepError::PlayActive);
        }
        self.prefab_history(revision, undo)
            .map_err(HistoryStepError::Scene)
    }

    fn commit_hierarchy_rename(&mut self, draft: &HierarchyRename) -> Result<(), SceneError> {
        if !self.hierarchy_rename_available() || self.session.revision() != draft.revision {
            return Err(SceneError::Invalid(
                Text::HierarchyRenameStale.plain().into(),
            ));
        }
        if draft.folder {
            self.session
                .rename_folder(draft.revision, &draft.id, &draft.name)?;
            self.session
                .label_edit(draft.revision, Text::AssetRename.plain());
            self.refresh();
            return Ok(());
        }
        let object = self
            .session
            .scene()
            .objects
            .get(draft.index)
            .filter(|object| object.id == draft.id)
            .ok_or_else(|| SceneError::Invalid(Text::HierarchyRenameStale.plain().into()))?;
        if object.name == draft.name {
            return Ok(());
        }
        self.rename_object(draft.revision, &draft.id, draft.name.clone())?;
        self.session
            .label_edit(draft.revision, Text::AssetRename.plain());
        self.refresh();
        Ok(())
    }

    fn target_ids(&self, hit: Option<&str>) -> Vec<String> {
        if let Some(id) = hit.filter(|id| !self.selection.contains(*id)) {
            return vec![id.to_owned()];
        }
        if self.selection.len() <= 1 {
            return self.selection.iter().cloned().collect();
        }
        let objects = &self.session.scene().objects;
        self.rows
            .iter()
            .map(|&(index, _)| &objects[index].id)
            .filter(|id| self.selection.contains(*id))
            .cloned()
            .collect()
    }

    /// The objects the Inspector shows, in Hierarchy order.
    fn inspected_ids(&self) -> Vec<String> {
        let inspected = self.inspected();
        let objects = &self.session.scene().objects;
        self.rows
            .iter()
            .map(|&(index, _)| &objects[index].id)
            .filter(|id| inspected.contains(*id))
            .cloned()
            .collect()
    }

    fn inspector_changed(&self) -> bool {
        self.inspected_index
            .is_some_and(|index| self.draft.as_ref() != self.session.scene().objects.get(index))
            || self.multi_draft.as_ref().is_some_and(MultiInspector::dirty)
    }

    pub(super) fn surface_edit_pending(&self) -> bool {
        self.material_draft.is_some()
            || self.game_hud.is_some()
            || self.script_property.is_some()
            || self.editor_script_dialog_open()
            || self.sound_cue.is_some()
            || self.sensor_binding.is_some()
            || self.display_draft.is_some()
            || self.input_actions.pending()
            || self.camera_authoring.pending()
            || self.light_aim.is_some()
            || self.collider_fit.is_some()
            || self.unpack_prefab_draft.is_some()
            || self.prefab_change.is_some()
            || self.create_pieces_pending()
            || self.prefab_overrides.apply_all.is_some()
    }

    fn viewport_edit_active(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        let sculpting = self.terrain_tool.stroking();
        #[cfg(not(any(target_os = "linux", windows)))]
        let sculpting = false;
        self.transform_tool.active()
            || self.collider_tool.active()
            || self.script_handles.active()
            || self.area_light_tool.active()
            || self.tile_tool.stroking()
            || sculpting
    }

    fn authored_edit_pending(&self) -> bool {
        self.value_preview.is_some() || self.edit_pending_beside_value()
    }

    /// An unfinished edit other than a component number being dragged.
    fn edit_pending_beside_value(&self) -> bool {
        self.viewport_edit_active() || self.inspector_scrub.is_some() || self.surface_edit_pending()
    }

    fn refresh(&mut self) {
        self.collider_tool.invalidate_outlines();
        if !self.selection.is_empty()
            || self.selection_anchor.is_some()
            || self.inspector_lock.is_some()
        {
            let present: HashSet<_> = self
                .session
                .scene()
                .objects
                .iter()
                .map(|object| &object.id)
                .collect();
            self.selection.retain(|id| present.contains(id));
            if let Some(lock) = &mut self.inspector_lock {
                lock.retain(|id| present.contains(id));
                if lock.is_empty() {
                    self.inspector_lock = None;
                }
            }
            if self
                .selection_anchor
                .as_ref()
                .is_some_and(|id| !present.contains(id))
            {
                self.selection_anchor = None;
            }
        }
        self.rebuild_draft();
        (self.rows, self.parents) = hierarchy_rows(&self.session.scene().objects);
        // The rows changed: a Name order built from the old rows is stale.
        self.hierarchy_name_order = None;
        self.prefab_marks.invalidate();
        self.hierarchy_focus = None;
        self.folder_focus = None;
        self.hierarchy_rename = None;
        self.refresh_disclosure();
        self.refresh_view();
        self.observe_runtime();
    }

    fn refresh_view(&mut self) {
        self.clear_animation_preview();
        self.inspector_scrub = None;
        self.value_preview = None;
        self.transform_tool.cancel();
        self.collider_tool.cancel();
        self.script_handles.cancel();
        self.area_light_tool.cancel();
        self.transform_tool.invalidate_target();
        #[cfg(any(unix, windows))]
        {
            self.capture.epoch += 1;
        }
        let scene = self.session.scene();
        self.view_flags.clear();
        self.component_markers = component_markers::guides(scene, &self.rows, &self.parents);
        let isolated_out = self.isolated_out();
        let scene = self.session.scene();
        let mut hidden = BTreeSet::new();
        let mut locked = BTreeSet::new();
        let mut lights_only = BTreeSet::new();
        self.folder_flags =
            component_hierarchy_folders::folder_flags(&scene.folders, &self.scene_view);
        let from_folder =
            component_hierarchy_folders::from_folder(&scene.folders, &self.folder_flags);
        if !self.scene_view.hidden.is_empty()
            || !self.scene_view.locked.is_empty()
            || !isolated_out.is_empty()
            || !from_folder.is_empty()
        {
            self.view_flags
                .resize(scene.objects.len(), ViewFlags::default());
            for &(index, _) in &self.rows {
                let id = &scene.objects[index].id;
                let parent = self.parents[index].map_or_else(
                    || from_folder.get(id).copied().unwrap_or_default(),
                    |parent| self.view_flags[parent],
                );
                // Hide in Viewport passes to children; isolation does not,
                // so an isolated child of a left-out parent stays shown.
                let eye = parent.eye || self.scene_view.hidden.contains(id);
                let flags = ViewFlags {
                    hidden: eye || isolated_out.contains(id),
                    locked: parent.locked || self.scene_view.locked.contains(id),
                    eye,
                };
                if eye {
                    hidden.insert(id.clone());
                } else if flags.hidden {
                    lights_only.insert(id.clone());
                }
                if flags.locked {
                    locked.insert(id.clone());
                }
                self.view_flags[index] = flags;
            }
        }
        let projected = self.project_open_scenes(&hidden, &lights_only, locked.clone());
        self.view_filter = component_value_preview::ViewFilter {
            hidden,
            lights_only,
            locked,
        };
        match projected {
            Ok((preview, world)) => {
                self.preview = Ok(preview);
                self.preview_world = world;
            }
            Err(error) => {
                self.preview = Err(error);
                self.preview_world.clear();
            }
        }
    }

    fn set_view_flag(&mut self, flag: Flag, set: bool, ids: Vec<String>) {
        let mutate = |state: &mut SceneViewState| {
            let flags = match flag {
                Flag::Hidden => &mut state.hidden,
                Flag::Locked => &mut state.locked,
            };
            if set {
                flags.extend(ids);
            } else {
                for id in ids {
                    flags.remove(&id);
                }
            }
        };
        let change = if self.prefab_stage.is_some() {
            mutate(&mut self.scene_view);
            Ok(())
        } else {
            self.workspace
                .change_scene_view(&self.path, &mut self.scene_view, mutate)
        };
        match change {
            Ok(()) => {
                self.error = None;
                self.refresh_view();
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui) {
        if self.selection.is_empty() {
            return;
        }
        ui.separator();
        for flag in [Flag::Hidden, Flag::Locked] {
            let existing = match flag {
                Flag::Hidden => &self.scene_view.hidden,
                Flag::Locked => &self.scene_view.locked,
            };
            let set = !self.selection.iter().all(|id| existing.contains(id));
            if ui.button(flag.action(set).plain()).clicked() {
                self.set_view_flag(flag, set, self.target_ids(None));
                ui.close();
            }
        }
    }

    fn apply(&mut self) -> bool {
        if self.viewport_edit_active() || self.surface_edit_pending() {
            return false;
        }
        if self.rejected_camera_output_revision.is_some() {
            return true;
        }
        if !self.inspector_changed() {
            self.inspector_error = None;
            return true;
        }
        let revision = self.session.revision();
        let result = self.draft_objects().and_then(|mut objects| {
            self.record_keys(&mut objects);
            self.commit_inspector_objects(objects)
        });
        match result {
            Ok(_) => {
                self.finish_record(revision);
                self.refresh();
                true
            }
            Err(error) => {
                self.inspector_error = Some(error.to_string());
                false
            }
        }
    }

    fn commit_inspector_objects(&mut self, objects: Vec<ObjectNode>) -> Result<u64, SceneError> {
        let imported = self.imported_material_assets_for(&objects)?;
        if imported.is_empty() {
            return Self::put_draft(&mut self.session, objects);
        }
        let revision = self.session.revision();
        let next = self
            .session
            .put_objects_with_materials(revision, objects, imported.clone())?;
        self.mark_materials_applied(imported.keys());
        Ok(next)
    }

    fn commit_inspector(&mut self, ui: &egui::Ui, label: Option<Text>) {
        if !self.inspector_changed() {
            return;
        }
        let revision = self.session.revision();
        let label = label
            .or_else(|| component_field::take_label(ui))
            .or_else(|| self.inspector_change_label())
            .unwrap_or(Text::ComponentProperties);
        self.rejected_camera_output_revision = None;
        if self.apply() {
            self.session.label_edit(revision, label.plain());
        } else {
            let warning = self.inspector_error.take();
            let rejected = self.draft.take();
            self.rebuild_draft();
            if let (Some(rejected), Some(draft)) = (
                rejected.filter(|object| self.inspected().contains(&object.id)),
                &mut self.draft,
            ) {
                for candidate in rejected.components {
                    let Component::Camera { output, .. } = candidate.kind else {
                        continue;
                    };
                    if let Some(Component::Camera {
                        output: committed, ..
                    }) = draft
                        .components
                        .iter_mut()
                        .find(|component| component.id == candidate.id)
                        .map(|component| &mut component.kind)
                    {
                        if *committed != output {
                            *committed = output;
                            self.rejected_camera_output_revision = Some(revision);
                        }
                    }
                }
            }
            self.inspector_error = warning;
        }
        ui.ctx().request_repaint();
    }

    fn inspector_change_label(&self) -> Option<Text> {
        use super::component_history_label;
        let objects = &self.session.scene().objects;
        if let (Some(index), Some(staged)) = (self.inspected_index, &self.draft) {
            return component_history_label::object(&objects[index], staged);
        }
        let staged = self.multi_draft.as_ref()?;
        objects
            .iter()
            .filter(|object| self.inspected().contains(&object.id))
            .find_map(|object| {
                let edited = staged.edit(object).ok()?;
                component_history_label::object(object, &edited)
            })
    }

    fn draft_objects(&self) -> Result<Vec<ObjectNode>, SceneError> {
        if let Some(draft) = self.draft.clone() {
            let prior = &self.session.scene().objects[self
                .inspected_index
                .expect("draft requires an inspected object")];
            let check_animation = || {
                for changed in super::component_animation::changed_bindings(prior, &draft) {
                    if self.assets_loading()
                        || self.animator_draft_revisions.get(changed.id).copied()
                            != Some(self.material_asset_revision())
                    {
                        return Err(SceneError::Invalid(
                            Text::AnimatorAssetsChanged.plain().into(),
                        ));
                    }
                    super::component_animation::validate_binding(
                        self.assets.as_ref(),
                        changed.prior,
                        changed.binding,
                        changed.state_machine,
                    )
                    .map_err(|(_, message)| SceneError::Invalid(message))?;
                }
                Ok(())
            };
            check_animation()?;
            for panorama in super::component_reflection_probe::changed_panoramas(prior, &draft) {
                if self
                    .assets
                    .as_ref()
                    .and_then(|assets| {
                        super::component_reflection_probe::ready_panorama(assets, panorama)
                    })
                    .is_none()
                {
                    return Err(SceneError::Invalid(
                        Text::ReflectionProbeMissingPanorama.plain().into(),
                    ));
                }
            }
            self.validate_material_bindings(prior, &draft)?;
            Ok(vec![draft])
        } else if let Some(draft) = &self.multi_draft {
            self.session
                .scene()
                .objects
                .iter()
                .filter(|object| self.inspected().contains(&object.id))
                .map(|object| {
                    let next = draft.edit(object)?;
                    self.validate_material_bindings(object, &next)?;
                    Ok(next)
                })
                .collect()
        } else {
            Ok(Vec::new())
        }
    }

    fn put_draft(
        session: &mut ComponentSession,
        mut objects: Vec<ObjectNode>,
    ) -> Result<u64, SceneError> {
        let revision = session.revision();
        match objects.len() {
            0 => Ok(revision),
            1 => session.put_object(revision, objects.pop().expect("single draft")),
            _ => session.put_objects(revision, objects),
        }
    }

    /// Committed revision, save generation, dirty, and a key for unfinished
    /// work kept beside the committed scene (0 when there is none).
    pub(super) fn recovery_status(&self, ctx: &egui::Context) -> (u64, u64, bool, u64) {
        use std::hash::{Hash, Hasher};
        let session = self.host_session();
        let field = self.unfinished_field(ctx);
        let prefab = self.prefab_draft_revision();
        let key = if field.is_none() && prefab.is_none() {
            0
        } else {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            if let Some(field) = &field {
                (
                    &field.target_id,
                    &field.component,
                    &field.field,
                    &field.text,
                )
                    .hash(&mut hasher);
            }
            prefab.hash(&mut hasher);
            hasher.finish().max(1)
        };
        (
            session.revision(),
            session.save_generation(),
            session.is_dirty(),
            key,
        )
    }

    /// The open prefab's working revision while it has unsaved changes.
    fn prefab_draft_revision(&self) -> Option<u64> {
        (self.prefab_stage.is_some() && self.session.is_dirty()).then(|| self.session.revision())
    }

    // A scene and a prefab made from it can have identical object and
    // component IDs. Keep buffered input local to this Inspector target.
    fn inspector_owner(&self) -> egui::Id {
        egui::Id::unique((
            "inspector",
            self.workspace_incarnation,
            self.document_epoch,
            self.draft.as_ref().map(|object| object.id.as_str()),
        ))
    }

    /// The Inspector field being edited: in `ctx`'s window, or from the
    /// main window, in a popped-out Inspector as of its last pass.
    fn unfinished_field(&self, ctx: &egui::Context) -> Option<crate::recovery::FieldDraft> {
        self.unfinished_field_in(ctx).or_else(|| {
            (ctx.viewport_id() == egui::ViewportId::ROOT)
                .then(|| self.popped.input.field.clone())
                .flatten()
        })
    }

    fn unfinished_field_in(&self, ctx: &egui::Context) -> Option<crate::recovery::FieldDraft> {
        let field = component_field::unfinished(ctx, self.inspector_owner())?;
        let target = self.draft.as_ref()?;
        if target.id != field.target_id
            || field
                .card_generation
                .is_some_and(|generation| !self.card_generations.contains(&generation))
        {
            return None;
        }
        let (document_id, prefab) = match &self.prefab_stage {
            Some(stage) => (stage.file.id.clone(), true),
            None => (self.session.scene().id.clone(), false),
        };
        let draft = crate::recovery::FieldDraft {
            document_id,
            prefab,
            target_id: field.target_id,
            target_name: field.target_name,
            component: field.component,
            field: field.field,
            text: field.text,
            original: field.original,
            check: match field.valid {
                Some(true) => crate::recovery::DraftCheck::Valid,
                Some(false) => crate::recovery::DraftCheck::Invalid,
                None => crate::recovery::DraftCheck::Unchecked,
            },
        };
        // Text over the documented bound is not recoverable.
        draft.fits().then_some(draft)
    }

    pub(super) fn recovery_capture(
        &self,
        ctx: &egui::Context,
    ) -> Option<crate::recovery_worker::Capture> {
        let project = self.startup_project.as_ref().ok()?.clone();
        let session = self.host_session();
        let (path, digest, scene) = session.recovery_snapshot()?;
        let revision = session.revision();
        let field = self.unfinished_field(ctx);
        let prefab = self
            .prefab_stage
            .as_ref()
            .filter(|_| self.prefab_draft_revision().is_some())
            .map(|stage| {
                (
                    stage.file.id.clone(),
                    stage.file.source.clone(),
                    stage.file.hash.clone(),
                    self.session.shared_scene(),
                )
            });
        Some(Box::new(move || {
            if !project.direct_sibling(&path) {
                return Err(
                    "The scene must be in the original project folder for recovery.".into(),
                );
            }
            let prefab = prefab
                .map(|(asset, source, hash, draft)| {
                    crate::recovery::PrefabDraft::capture(asset, source, hash, &draft)
                })
                .transpose()?;
            crate::recovery::Snapshot::capture_component(&scene, path, digest, revision)?
                .with_drafts(field, prefab)
        }))
    }

    pub(super) fn can_recover_scene(&self) -> bool {
        self.prefab_stage.is_none()
            && !self.any_unsaved_scene()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && !self.runtime.in_play_mode()
    }

    pub(super) fn take_hub_request(&mut self) -> bool {
        std::mem::take(&mut self.hub_requested)
    }

    pub(super) fn take_recovery_close(&mut self) -> bool {
        std::mem::take(&mut self.close_approved)
    }

    fn save(&mut self) -> bool {
        if self.authored_edit_pending() {
            return false;
        }
        if self.prefab_stage.is_some() {
            let result = self.save_prefab_stage();
            let saved = result.is_ok();
            self.report_prefab_result(Text::PrefabSave, result);
            return saved;
        }
        #[cfg(unix)]
        let sequence = match self.next_save_sequence() {
            Ok(sequence) => sequence,
            Err((_, message)) => {
                self.error = Some(message);
                return false;
            }
        };
        match self.session.save_recorded(&self.path) {
            Ok(_saved) => {
                #[cfg(unix)]
                self.record_save(sequence, _saved);
                self.error = None;
                if !self.open_scenes.is_empty() {
                    self.warn_unsaved_moves();
                }
                true
            }
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }

    fn create(&mut self, action: Action, parent: Option<String>) {
        use component_inspector::AddComponent;
        let light = match action {
            Action::CreateLight => Some((AddComponent::Light, rot_scene::Light::point(None))),
            Action::CreateSpotLight => {
                Some((AddComponent::SpotLight, rot_scene::Light::spot(None)))
            }
            Action::CreateAreaLight => {
                Some((AddComponent::AreaLight, rot_scene::Light::area(None)))
            }
            Action::CreateDirectionalLight => Some((
                AddComponent::DirectionalLight,
                rot_scene::Light::directional(None),
            )),
            _ => None,
        };
        if let Some((kind, light)) = light {
            let transform = self.at_view_focus(parent.as_deref(), light.transform, [0.0; 3]);
            let result = self
                .fresh_object_ids(None, "light")
                .and_then(|(id, component_id)| {
                    self.insert_object(ObjectNode {
                        tags: Vec::new(),
                        layer: 0,
                        layer_generation: 0,
                        id,
                        name: action.label().into(),
                        enabled: true,
                        parent,
                        transform,
                        components: vec![kind.instance(component_id)],
                    })
                });
            self.error = result.err().map(|error| error.to_string());
            return;
        }
        if let Some(result) = self.create_decal(action, parent.clone()) {
            self.error = result.err().map(|error| error.to_string());
            return;
        }
        if let Some(result) = self.create_water(action, parent.clone()) {
            self.error = result.err().map(|error| error.to_string());
            return;
        }
        if action == Action::CreateRoad {
            self.error = self
                .create_road(parent)
                .err()
                .map(|error| error.to_string());
            return;
        }
        if let Some(result) = self.create_two_d(action, parent.clone()) {
            self.error = result.err().map(|error| error.to_string());
            return;
        }
        let geometry = match action {
            Action::CreateCube => Some(Geometry::Cube),
            Action::CreateSphere => Some(Geometry::Primitive {
                shape: Primitive::Sphere,
            }),
            Action::CreateCapsule => Some(Geometry::Primitive {
                shape: Primitive::Capsule,
            }),
            Action::CreateTriangularPrism => Some(Geometry::Primitive {
                shape: Primitive::TriangularPrism,
            }),
            Action::CreateCylinder => Some(Geometry::Primitive {
                shape: Primitive::Cylinder,
            }),
            Action::CreatePlane => Some(Geometry::Primitive {
                shape: Primitive::Plane,
            }),
            _ => None,
        };
        let name = if geometry.is_some() {
            action.label()
        } else {
            Text::ComponentEmptyObject.plain()
        };
        let transform = self.at_view_focus(parent.as_deref(), Transform::default(), [0.0; 3]);
        match self.create_object(None, name, geometry, parent, transform) {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn create_object(
        &mut self,
        requested_id: Option<&str>,
        name: &str,
        geometry: Option<Geometry>,
        parent: Option<String>,
        transform: Transform,
    ) -> Result<String, rot_scene::SceneError> {
        let (id, mesh_id) = self.fresh_object_ids(requested_id, "mesh")?;
        let components = geometry
            .map(|geometry| ComponentInstance {
                id: mesh_id,
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry,
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            })
            .into_iter()
            .collect();
        self.insert_object(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id,
            name: name.into(),
            enabled: true,
            parent,
            transform,
            components,
        })
    }

    fn insert_object(&mut self, mut node: ObjectNode) -> Result<String, SceneError> {
        if node.parent.is_none() {
            node.parent = self.session.prefab_root().map(str::to_owned);
        }
        let id = node.id.clone();
        let revision = self.session.revision();
        self.session.put_object(revision, node)?;
        self.session
            .label_edit(revision, Text::HistoryCreateObject.plain());
        self.select(Some(id.clone()));
        self.refresh();
        Ok(id)
    }

    fn fresh_object_ids(
        &self,
        requested_id: Option<&str>,
        component_suffix: &str,
    ) -> Result<(String, String), SceneError> {
        let used: HashSet<_> = self
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| {
                std::iter::once(object.id.as_str()).chain(
                    object
                        .components
                        .iter()
                        .map(|component| component.id.as_str()),
                )
            })
            .collect();
        if let Some(id) = requested_id.filter(|id| used.contains(id)) {
            return Err(rot_scene::SceneError::Invalid(format!(
                "Object or component ID {id} already exists."
            )));
        }
        let revision = self.session.revision();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let (generated_id, mesh_id) = (revision..)
            .map(|suffix| {
                let id = format!("object-{stamp:x}-{suffix:x}");
                let component = format!("{id}-{component_suffix}");
                (id, component)
            })
            .find(|(object, mesh)| {
                !used.contains(object.as_str())
                    && !used.contains(mesh.as_str())
                    && requested_id != Some(mesh.as_str())
            })
            .expect("finite scene IDs");
        Ok((requested_id.map_or(generated_id, str::to_owned), mesh_id))
    }

    fn duplicate_selection(
        &mut self,
        revision: u64,
        ids: &[&str],
    ) -> Result<DuplicatedObjects, (&'static str, String)> {
        if self.runtime.in_play_mode() {
            return Err((
                "play_active",
                "Stop Play before duplicating objects.".into(),
            ));
        }
        if self.authored_edit_pending() {
            return Err((
                "drafts_pending",
                "Apply or cancel the pending edit before duplicating objects.".into(),
            ));
        }
        let copies = self
            .session
            .duplicate_selection(revision, ids)
            .map_err(|error| {
                let code = match error {
                    SceneError::ObjectNotFound(_) => "object_not_found",
                    SceneError::StaleRevision { .. } => "stale_revision",
                    _ => "invalid_arguments",
                };
                (code, error.to_string())
            })?;
        self.leave_assets();
        self.selection = copies.root_ids.iter().cloned().collect();
        self.selection_anchor = copies.root_ids.first().cloned();
        self.refresh();
        Ok(copies)
    }

    fn duplicate_from_ui(&mut self, hit: Option<&str>) {
        let targets = self.target_ids(hit);
        if !targets.is_empty() {
            let ids: Vec<_> = targets.iter().map(String::as_str).collect();
            self.error = self
                .duplicate_selection(self.session.revision(), &ids)
                .err()
                .map(|(_, message)| message);
        }
    }

    fn group_selection(
        &mut self,
        expected: u64,
        requested_id: Option<&str>,
        name: &str,
        ids: &[&str],
    ) -> Result<String, (&'static str, String)> {
        if !self.scene_view.locked.is_empty() || self.folder_flags.iter().any(|flags| flags.locked)
        {
            let selected: HashSet<_> = ids.iter().copied().collect();
            let objects = &self.session.scene().objects;
            let mut root_depth = None;
            for &(index, depth) in &self.rows {
                if root_depth.is_some_and(|root| depth <= root) {
                    root_depth = None;
                }
                if root_depth.is_none() && selected.contains(objects[index].id.as_str()) {
                    root_depth = Some(depth);
                }
                // Empty when nothing listed is hidden or locked.
                if root_depth.is_some()
                    && self.view_flags.get(index).is_some_and(|flags| flags.locked)
                {
                    return Err(("objects_locked", Text::GroupSelectionLocked.plain().into()));
                }
            }
        }
        let (id, _) = self
            .fresh_object_ids(requested_id, "mesh")
            .map_err(|error| ("invalid_arguments", error.to_string()))?;
        self.session
            .group_selection(expected, &id, name, ids)
            .map_err(|error| match error {
                SceneError::ObjectNotFound(_) => ("object_not_found", error.to_string()),
                SceneError::StaleRevision { .. } => ("stale_revision", error.to_string()),
                SceneError::CannotPreserveWorldTransform => (
                    "world_transform_unrepresentable",
                    Text::GroupSelectionWorldTransform.plain().into(),
                ),
                SceneError::Invalid(reason) => ("invalid_arguments", reason),
                _ => ("group_selection_failed", error.to_string()),
            })?;
        self.session
            .label_edit(expected, Text::LabelGroupSelection.plain());
        self.select(Some(id.clone()));
        self.refresh();
        Ok(id)
    }

    fn group_selection_from_ui(&mut self, hit: Option<&str>) {
        let targets = self.target_ids(hit);
        if targets.is_empty() {
            return;
        }
        let ids: Vec<_> = targets.iter().map(String::as_str).collect();
        self.error = self
            .group_selection(
                self.session.revision(),
                None,
                Text::GroupSelectionName.plain(),
                &ids,
            )
            .err()
            .map(|(code, message)| match code {
                "drafts_pending" | "objects_locked" | "world_transform_unrepresentable" => message,
                _ => format!("{} {message}", Text::GroupSelectionFailed.plain()),
            });
    }

    fn delete(&mut self, hit: Option<&str>) {
        let ids = self.target_ids(hit);
        let ids: Vec<_> = ids.iter().map(String::as_str).collect();
        let revision = self.session.revision();
        match self.delete_subtrees(revision, &ids) {
            Ok(_) => {
                self.session
                    .label_edit(revision, Text::MaterialDelete.plain());
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn move_in_hierarchy(&mut self, hit: Option<&str>, destination: HierarchyDestination) {
        let ids = self.target_ids(hit);
        self.move_objects_in_hierarchy(&ids, destination);
    }

    fn move_objects_in_hierarchy(&mut self, ids: &[String], destination: HierarchyDestination) {
        let ids: Vec<_> = ids.iter().map(String::as_str).collect();
        let revision = self.session.revision();
        match destination.place(&mut self.session, revision, &ids) {
            Ok(_) => {
                self.session
                    .label_edit(revision, Text::HistoryReparent.plain());
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn parent_ui(&mut self, ui: &mut egui::Ui) {
        let scene = self.session.scene();
        let inspected = self.inspected();
        if scene.objects.len() < 2 || inspected.is_empty() {
            return;
        }
        let (first, common) = if let Some(index) = self.inspected_index {
            (self.parents[index], true)
        } else {
            let mut parents = scene
                .objects
                .iter()
                .enumerate()
                .filter(|(_, object)| inspected.contains(&object.id))
                .map(|(index, _)| self.parents[index]);
            let first = parents.next().expect("a nonempty selection");
            (first, parents.all(|parent| parent == first))
        };
        let label = ui.label(Text::ComponentParent.plain());
        let parent_name = if common {
            first.map_or(Text::ComponentSceneRoot.plain(), |index| {
                &scene.objects[index].name
            })
        } else {
            Text::ComponentMixed.plain()
        };
        let mut change = None;
        egui::ComboBox::from_id_salt("component_parent")
            .width(ui.available_width())
            .truncate()
            .selected_text(parent_name)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(common && first.is_none(), Text::ComponentSceneRoot.plain())
                    .clicked()
                {
                    change = Some(None);
                    ui.close();
                }
                egui::ScrollArea::vertical().show_rows(
                    ui,
                    ROW_HEIGHT,
                    self.rows.len(),
                    |ui, range| {
                        for &(index, depth) in &self.rows[range] {
                            let candidate = &scene.objects[index];
                            ui.horizontal(|ui| {
                                ui.add_space(SPACE_XS * depth.min(12) as f32);
                                if ui
                                    .add_enabled(
                                        !inspected.contains(&candidate.id),
                                        egui::Button::selectable(
                                            common && first == Some(index),
                                            &candidate.name,
                                        ),
                                    )
                                    .clicked()
                                {
                                    change = Some(Some(candidate.id.clone()));
                                    ui.close();
                                }
                            });
                        }
                    },
                );
            })
            .response
            .labelled_by(label.id)
            .on_hover_text(Text::ComponentParentTip.plain());
        if let Some(parent) = change {
            // The Parent row reparents what the Inspector shows.
            let ids = self.inspected_ids();
            self.move_objects_in_hierarchy(&ids, HierarchyDestination::Parent(parent));
        }
    }

    #[cfg(test)]
    fn active_preview(&self) -> Option<&rot_render::component_preview::ComponentPreview> {
        self.transform_tool
            .preview()
            .or_else(|| self.inspector_scrub.as_ref().map(|scrub| scrub.preview()))
            .or_else(|| self.value_preview.as_ref()?.projection())
            .or_else(|| {
                self.animation_preview
                    .as_ref()
                    .map(|preview| &preview.projection)
            })
            .or(self.preview.as_ref().ok())
    }

    fn multi_inspector(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
        scrub_suppressed: bool,
        focused: bool,
        escape_pressed: bool,
        panel: egui::Rect,
    ) {
        self.settle_value_preview(ui, escape_pressed || !focused || blocked);
        let (locked, count) = (self.inspector_lock.is_some(), self.inspected().len());
        let lock_clicked = ui
            .horizontal(|ui| {
                let clicked = inspector_lock::lock_button(ui, locked, !blocked);
                ui.label(format!(
                    "{count} {}",
                    Text::ComponentObjectsSelected.plain()
                ));
                let width = inspector_search::InspectorSearch::width(ui.available_width());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.inspector_search.show(ui, panel, width);
                });
                clicked
            })
            .inner;
        self.inspector_search.note(ui);
        self.inspector_lock_clicked |= lock_clicked;
        let layer_changed = self.show_multi_object_layer(ui, blocked);
        let edit = self
            .multi_draft
            .as_mut()
            .map(|draft| draft.header(ui))
            .unwrap_or_default();
        let mut submit = layer_changed || edit.submit;
        if scrub_suppressed {
            if edit.dragging || edit.released {
                if let Some(draft) = &mut self.multi_draft {
                    let objects = &self.session.scene().objects;
                    let inspected = self.inspector_lock.as_ref().unwrap_or(&self.selection);
                    draft.reset_transforms(
                        objects
                            .iter()
                            .filter(|object| inspected.contains(&object.id)),
                    );
                }
            }
        } else if self.inspector_scrub.is_some()
            && (escape_pressed
                || !focused
                || blocked
                || self
                    .inspector_scrub
                    .as_ref()
                    .is_some_and(|scrub| scrub.revision() != self.session.revision()))
        {
            let originals = self
                .inspector_scrub
                .take()
                .map(|scrub| scrub.originals().to_vec());
            self.inspector_scrub_release = viewport_transform::PointerRelease::Pending;
            if let Some(draft) = &mut self.multi_draft {
                let objects = &self.session.scene().objects;
                let inspected = self.inspector_lock.as_ref().unwrap_or(&self.selection);
                draft.reset_transforms(
                    objects
                        .iter()
                        .filter(|object| inspected.contains(&object.id)),
                );
            }
            if let Some(originals) = originals {
                self.submit_live_transforms(originals);
            }
            if escape_pressed {
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
            ui.ctx().request_repaint();
        } else if edit.dragging {
            if self.inspector_scrub.is_none() {
                self.inspector_scrub = self.begin_inspector_scrub(
                    self.rows
                        .iter()
                        .map(|&(index, _)| index)
                        .filter(|&index| {
                            self.inspected()
                                .contains(&self.session.scene().objects[index].id)
                        })
                        .collect(),
                );
            }
            let staged = if let (Some(scrub), Some(draft)) =
                (&mut self.inspector_scrub, &self.multi_draft)
            {
                let objects = &self.session.scene().objects;
                if let Ok(candidates) = scrub
                    .originals()
                    .iter()
                    .map(|&(index, _)| draft.preview_transform(&objects[index]))
                    .collect::<Result<Vec<_>, _>>()
                {
                    if scrub.stage(&candidates) {
                        Some(
                            scrub
                                .originals()
                                .iter()
                                .map(|&(index, _)| index)
                                .zip(candidates)
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(pairs) = staged {
                self.submit_live_transforms(pairs);
            }
            ui.ctx().request_repaint();
        } else if edit.released {
            self.inspector_scrub = None;
            submit = true;
            ui.ctx().request_repaint();
        } else if self.inspector_scrub.is_some() {
            self.inspector_scrub = None;
            ui.ctx().request_repaint();
        }
        self.local_transform_menu(ui);
        self.parent_ui(ui);
        self.prefab_change_row(ui, blocked);
        ui.separator();
        let scripts = self.multi_script_metadata();
        let kept = self
            .begin_value_drag(ui, blocked || scrub_suppressed)
            .then(|| self.multi_draft.clone());
        let references = component_declared_properties::References {
            revision: self.session.revision(),
            audio: &self.audio_settings,
            objects: &self.session.scene().objects,
            assets: self.assets.as_ref(),
            prefabs: &self.prefab_files,
            materials: &self.material_files,
            scenes: self.scene_files.files(),
        };
        let (fields, menu) = self
            .multi_draft
            .as_mut()
            .map_or_else(Default::default, |draft| {
                draft.components(
                    ui,
                    &super::component_multi::ComponentAssets {
                        meshes: &self.meshes,
                        browser: &self.asset_browser,
                        texture_store: self.assets.as_ref(),
                        materials: &self.session.scene().materials,
                        material_files: &self.material_files,
                        sorting_layers: self.physics_settings.sorting_layers(),
                        scripts: &scripts,
                        references: Some(&references),
                    },
                    self.workspace.component_clipboard.as_ref(),
                    &self.audio_settings,
                )
            });
        let live = kept.is_some() && component_field::end_live(ui);
        if kept.is_some() && (live || fields.dragging) {
            let started = std::time::Instant::now();
            // A draft that cannot be written leaves the last good picture.
            if let Ok(objects) = self.multi_draft_objects() {
                self.stage_value_preview(ui.ctx(), objects, started);
            }
        } else {
            self.finish_value_preview(ui.ctx());
        }
        if let Some(kept) = kept.filter(|_| live) {
            self.multi_draft = kept;
        }
        submit |= (fields.submit && !live) || fields.released;
        if !blocked
            && !edit.dragging
            && !fields.dragging
            && !live
            && !scrub_suppressed
            && (submit || self.inspector_changed())
        {
            self.inspector_scrub = None;
            self.commit_inspector(ui, None);
        }
        if !blocked {
            if let Some(menu) = menu {
                self.multi_component_menu(menu);
                ui.ctx().request_repaint();
            }
        }
        if let Some(error) = &self.inspector_error {
            crate::ui_kit::status_warning(ui, error);
        }
    }

    /// The selected objects as the shared draft would write them, by row.
    fn multi_draft_objects(&self) -> Result<Vec<(usize, ObjectNode)>, SceneError> {
        let Some(draft) = &self.multi_draft else {
            return Ok(Vec::new());
        };
        (self.session.scene().objects.iter().enumerate())
            .filter(|(_, object)| self.inspected().contains(&object.id))
            .map(|(row, object)| Ok((row, draft.edit(object)?)))
            .collect()
    }

    fn multi_component_menu(&mut self, menu: super::component_multi::ComponentMenu) {
        let objects = self
            .session
            .scene()
            .objects
            .iter()
            .filter(|object| self.inspected().contains(&object.id))
            .filter_map(|object| menu.index(object).map(|index| (object, index)));
        if menu.action == component_menu::Action::OpenHelp {
            if let Some(anchor) = objects.into_iter().next().map(|(object, index)| {
                crate::scene_editor::component_help::anchor(&object.components[index].kind)
            }) {
                self.documentation.open_at(
                    crate::scene_editor::component_help::REFERENCE_PATH,
                    Some(&anchor),
                );
            }
            return;
        }
        if menu.action == component_menu::Action::Copy {
            self.workspace.component_clipboard = objects
                .into_iter()
                .next()
                .map(|(object, index)| object.components[index].clone());
            return;
        }
        let mut clipboard = self.workspace.component_clipboard.clone();
        let edit = objects
            .map(|(object, index)| {
                let mut updated = object.clone();
                component_menu::apply(menu.action, &mut updated, index, &mut clipboard);
                self.validate_material_bindings(object, &updated)?;
                for changed in super::component_animation::changed_bindings(object, &updated) {
                    super::component_animation::validate_binding(
                        self.assets.as_ref(),
                        changed.prior,
                        changed.binding,
                        changed.state_machine,
                    )
                    .map_err(|(_, message)| SceneError::Invalid(message))?;
                }
                Ok(updated)
            })
            .collect::<Result<Vec<_>, SceneError>>();
        let revision = self.session.revision();
        let result = edit.and_then(|mut objects| {
            self.record_keys(&mut objects);
            self.commit_inspector_objects(objects)
        });
        match result {
            Ok(next) if next != revision => {
                self.session
                    .label_edit(revision, menu.action.label().plain());
                self.finish_record(revision);
                self.refresh();
            }
            Ok(_) => {}
            Err(error) => self.inspector_error = Some(error.to_string()),
        }
    }

    fn live_inspector_frame(&self) -> Option<&crate::behavior_worker::Frame> {
        self.runtime.displayed_frame().filter(|frame| {
            self.runtime
                .frame_is_current(frame, self.session.revision())
        })
    }

    fn submit_live_transforms(&mut self, pairs: impl IntoIterator<Item = (usize, Transform)>) {
        if !self.runtime.in_play_mode() {
            return;
        }
        let objects = &self.session.scene().objects;
        let mut patch = rot_behavior::LiveComponentPatch::default();
        for (index, transform) in pairs {
            if let Some(object) = objects.get(index) {
                patch.transforms.insert(object.id.clone(), transform);
            }
        }
        self.runtime.submit_live_patch(patch);
    }

    fn light_budget_exceeded(&self) -> bool {
        self.preview
            .as_ref()
            .is_ok_and(|preview| preview.light_budget_exceeded())
    }

    fn create_menu(&mut self, ui: &mut egui::Ui) {
        self.menu_action(ui, Action::CreateEmpty);
        self.folder_menu(ui);
        ui.menu_button(Text::Component3dObject.plain(), |ui| {
            for action in [
                Action::CreateCube,
                Action::CreateSphere,
                Action::CreateCapsule,
                Action::CreateTriangularPrism,
                Action::CreateCylinder,
                Action::CreatePlane,
                Action::CreateWater,
                Action::CreateTerrain,
                Action::CreateDecal,
                Action::CreateRoad,
            ] {
                self.menu_action(ui, action);
            }
        });
        ui.menu_button(Text::Component2dObject.plain(), |ui| {
            for action in [
                Action::CreateSprite,
                Action::CreatePhysicsSprite,
                Action::Create2dCamera,
                Action::CreateTilemap,
                Action::CreateLight2d,
            ] {
                self.menu_action(ui, action);
            }
        });
        ui.menu_button(Text::ComponentLight.plain(), |ui| {
            self.menu_action(ui, Action::CreateDirectionalLight);
            self.menu_action(ui, Action::CreateLight);
            self.menu_action(ui, Action::CreateSpotLight);
            self.menu_action(ui, Action::CreateAreaLight);
        });
        self.menu_action(ui, Action::GameCamera);
        ui.menu_button(Text::UiMenu.plain(), |ui| {
            for action in [
                Action::CreateCanvas,
                Action::CreateWorldCanvas,
                Action::CreateUiText,
                Action::CreateUiImage,
                Action::CreateUiButton,
                Action::CreateUiSlider,
                Action::CreateUiToggle,
                Action::CreateUiInputField,
                Action::CreateUiDropdown,
                Action::CreateOnScreenStick,
                Action::CreateOnScreenButton,
            ] {
                self.menu_action(ui, action);
            }
        });
    }

    fn add_component(&mut self, kind: component_inspector::AddComponent) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let used: HashSet<_> = self
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|node| node.components.iter().map(|item| item.id.as_str()))
            .chain(draft.components.iter().map(|item| item.id.as_str()))
            .collect();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let revision = self.session.revision();
        let mut ids = (revision..)
            .map(|suffix| format!("component-{stamp:x}-{suffix:x}"))
            .filter(|id| !used.contains(id.as_str()));
        let adding_controller = matches!(
            kind,
            component_inspector::AddComponent::AiController
                | component_inspector::AddComponent::BehaviorTree
        );
        let needs_agent = adding_controller
            && !draft
                .components
                .iter()
                .any(|part| matches!(part.kind, Component::NavAgent(_)));
        let companion_id = needs_agent.then(|| ids.next().expect("finite component IDs"));
        let id = ids.next().expect("finite component IDs");
        if let Some(companion_id) = companion_id {
            draft
                .components
                .push(component_inspector::AddComponent::NavAgent.instance(companion_id));
        }
        let label = kind.label();
        draft.components.push(kind.instance(id));
        if self.apply() && adding_controller {
            self.session.label_edit(revision, label.plain());
        }
    }

    fn command_from_ui(&mut self, ctx: &egui::Context, action: Action) {
        if self.authored_edit_pending() {
            return;
        }
        if matches!(action, Action::NextPanel | Action::PreviousPanel) {
            self.cycle_panel(ctx, action == Action::NextPanel);
            return;
        }
        if action == Action::MaximizePanel {
            self.toggle_maximize(Some(ctx));
            return;
        }
        if action == Action::PopOutPanel {
            self.pop_out_in_use(Some(ctx));
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        if action == Action::FindUses {
            if !self.asset_browser.file_dialog_open() && self.scene_picker.is_none() {
                if let Some((id, source)) = self.selected_uses_asset() {
                    self.begin_project_uses(ctx, id, source, true);
                } else {
                    self.error = Some(Text::ProjectUsesSelectAsset.plain().into());
                }
            }
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        if action == Action::ImportAsset {
            if self.can_pick_asset_files() {
                self.asset_picker = Some((
                    self.asset_browser.import_folder(),
                    super::assets_browser::pick_asset_files(ctx.clone()),
                ));
            }
            return;
        }
        #[cfg(target_os = "linux")]
        if matches!(action, Action::ExportPackage | Action::ImportPackage) {
            self.start_package(ctx, action == Action::ExportPackage);
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        if action == Action::BakeLightProbes {
            self.bake_all_light_probes(ctx);
            return;
        }
        #[cfg(any(target_os = "linux", windows))]
        if action == Action::BakeLighting {
            self.bake_lighting(ctx);
            return;
        }
        self.command(action);
        if self.asset_browser.file_command_queued() {
            // The main window runs it, also when Assets has its own window.
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        if action == Action::OpenProject && self.project_switch.is_some() {
            self.runtime.release_input(ctx);
            ctx.request_repaint();
        }
    }

    /// Whether Sculpt Terrain can be turned on, or is on and can be turned off.
    fn shape_terrain_available(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.can_shape_terrain();
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    fn sculpt_terrain_available(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.terrain_tool.active() || self.can_sculpt_terrain();
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    fn can_snap_to_surface(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.scene_view_active()
            && !self.selection.is_empty()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && self.current_animation_preview().is_none()
            && self.preview.is_ok()
    }

    fn command(&mut self, action: Action) -> Handled {
        #[cfg(any(target_os = "linux", windows))]
        if self.asset_browser.file_dialog_open() || self.asset_publish_pending() {
            return Handled::Done;
        }
        if self.authored_edit_pending() {
            return Handled::Done;
        }
        if !self.prefab_stage_allows(action) {
            return Handled::Done;
        }
        if self.command_for_asset(action) || self.refuse_runtime_edit(action) {
            return Handled::Done;
        }
        // Objects stay selected in the Hierarchy while assets are selected.
        // With several assets highlighted these must not act on the objects.
        if self.asset_browser.has_several()
            && matches!(
                action,
                Action::Delete | Action::Duplicate | Action::Cut | Action::Rename
            )
        {
            self.error = Some(Text::AssetsSelectedNoCommand.plain().into());
            return Handled::Done;
        }
        match action {
            Action::ClearPlaySaveData => {
                if self.can_clear_play_save_data() {
                    self.clear_play_save_data_pending = true;
                }
                return Handled::Done;
            }
            Action::MusicComposer => {
                self.open_music_composer();
                return Handled::Done;
            }
            Action::RenderSequence => {
                #[cfg(any(target_os = "linux", windows))]
                self.open_render_sequence();
                return Handled::Done;
            }
            Action::PlayChecks | Action::RunAllPlayChecks => {
                self.play_checks
                    .open(self.session.path().map(std::path::Path::to_owned));
                self.play_checks.run_all_requested = action == Action::RunAllPlayChecks;
                return Handled::Done;
            }
            Action::ProjectSettings | Action::InputActions => {
                self.project_settings = Some(if action == Action::InputActions {
                    ProjectPage::InputActions
                } else {
                    ProjectPage::Project
                });
                return Handled::Done;
            }

            Action::CreateFoliage => {
                self.create_foliage();
                return Handled::Done;
            }
            Action::PaintFoliage => {
                self.measure.exit();
                self.tile_tool.exit();
                self.toggle_foliage_tool();
                return Handled::Done;
            }
            Action::PaintTiles | Action::EraseTiles => {
                self.measure.exit();
                self.toggle_tile_tool(action == Action::EraseTiles);
                return Handled::Done;
            }
            Action::SculptTerrain => {
                self.measure.exit();
                self.tile_tool.exit();
                self.foliage_tool.exit();
                #[cfg(any(target_os = "linux", windows))]
                self.toggle_terrain_tool();
                return Handled::Done;
            }
            Action::ShapeTerrain => {
                self.foliage_tool.exit();
                #[cfg(any(target_os = "linux", windows))]
                self.toggle_terrain_shape();
                return Handled::Done;
            }
            Action::TerrainSettings => {
                self.foliage_tool.exit();
                #[cfg(any(target_os = "linux", windows))]
                self.toggle_terrain_settings();
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::CreateTerrain => {
                self.create_terrain(None);
                return Handled::Done;
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::CreateTerrain => return Handled::Package("not available on this platform"),
            Action::SelectTool => {
                self.measure.exit();
                self.tile_tool.exit();
                self.foliage_tool.exit();
                #[cfg(any(target_os = "linux", windows))]
                self.terrain_tool.exit();
                self.transform_tool.cancel_surface();
                self.collider_tool.exit();
                self.transform_tool.enabled = false;
                if self.error.as_deref() == Some(Text::ComponentTransformHidden.plain()) {
                    self.error = None;
                }
                return Handled::Done;
            }
            Action::Move | Action::Rotate | Action::Scale => {
                self.measure.exit();
                self.tile_tool.exit();
                self.foliage_tool.exit();
                #[cfg(any(target_os = "linux", windows))]
                self.terrain_tool.exit();
                self.transform_tool.cancel_surface();
                self.collider_tool.exit();
                self.transform_tool.enabled = true;
                self.transform_tool.tool = match action {
                    Action::Rotate => Tool::Rotate,
                    Action::Scale => Tool::Scale,
                    _ => Tool::Translate,
                };
                return Handled::Done;
            }
            Action::SnapSelectionToSurface => {
                self.measure.exit();
                if self.transform_tool.surface_armed {
                    self.transform_tool.cancel_surface();
                } else if self.can_snap_to_surface() {
                    self.transform_tool.cancel_surface();
                    self.tile_tool.exit();
                    self.foliage_tool.exit();
                    #[cfg(any(target_os = "linux", windows))]
                    self.terrain_tool.exit();
                    self.collider_tool.exit();
                    self.transform_tool.enabled = true;
                    self.transform_tool.tool = Tool::Translate;
                    self.transform_tool.surface_armed = true;
                }
                return Handled::Done;
            }
            Action::SnapVertexToVertex => {
                // While measuring, the vertex snap key snaps the points.
                if self.measure.active() {
                    self.measure.toggle_vertex();
                    return Handled::Done;
                }
                if self.transform_tool.vertex_armed {
                    self.transform_tool.cancel_surface();
                } else if self.can_snap_to_surface() {
                    self.transform_tool.cancel_surface();
                    self.tile_tool.exit();
                    self.foliage_tool.exit();
                    #[cfg(any(target_os = "linux", windows))]
                    self.terrain_tool.exit();
                    self.collider_tool.exit();
                    self.transform_tool.enabled = true;
                    self.transform_tool.tool = Tool::Translate;
                    self.transform_tool.vertex_armed = true;
                }
                return Handled::Done;
            }
            Action::New => {
                self.begin_new_scene();
                return Handled::Done;
            }
            Action::SaveAs => {
                self.begin_save_scene_as();
                return Handled::Done;
            }
            Action::Open => {
                self.scene_picker = Some(ScenesPicker::new(
                    ScenePickerPurpose::Open,
                    self.startup_project.clone(),
                    &self.path,
                ));
                self.open_focused = false;
                self.error = None;
                return Handled::Done;
            }
            Action::SaveAllScenes => {
                self.save_open_scenes();
                return Handled::Done;
            }
            Action::OpenBeside => {
                self.scene_picker = Some(ScenesPicker::new(
                    ScenePickerPurpose::Beside,
                    self.startup_project.clone(),
                    &self.path,
                ));
                self.error = None;
                return Handled::Done;
            }
            Action::Simulate if self.runtime.in_play_mode() && !self.runtime.simulating() => {
                self.error = Some(Text::SimulateStopPlay.plain().into());
                return Handled::Done;
            }
            Action::Play | Action::Simulate | Action::Pause | Action::Step => {
                self.clear_animation_preview();
                self.runtime.queue_shortcut(match action {
                    Action::Play => PlayShortcut::Play,
                    Action::Simulate => PlayShortcut::Simulate,
                    Action::Pause => PlayShortcut::Pause,
                    _ => PlayShortcut::Step,
                });
                return Handled::Done;
            }
            Action::MuteGameAudio => {
                self.toggle_mute_game_audio();
                return Handled::Done;
            }
            Action::ApplyPlayValues => {
                self.apply_selected_play_values();
                return Handled::Done;
            }
            Action::PlayFromSceneView => {
                self.play_from_scene_view();
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::Export | Action::BuildAndRun => {
                if self.any_unsaved_scene() {
                    self.build_after_save = Some(action);
                    self.error = None;
                } else {
                    self.open_build(action);
                }
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::RefreshAssets => {
                if let Some(watcher) = &self.asset_watcher {
                    if let Err(error) = watcher.refresh() {
                        self.asset_error = Some(error);
                    }
                }
                return Handled::Done;
            }
            Action::ToggleScene => {
                self.toggle_pane(Pane::Scene);
                return Handled::Done;
            }
            Action::ToggleGame => {
                self.toggle_pane(Pane::Game);
                return Handled::Done;
            }
            Action::SplitSceneAndGame => {
                self.split_scene_and_game();
                return Handled::Done;
            }
            Action::AddSceneView => {
                self.add_scene_view();
                return Handled::Done;
            }
            Action::FourViews => {
                self.toggle_four_views();
                return Handled::Done;
            }
            Action::ToggleHierarchy => {
                self.toggle_pane(Pane::Hierarchy);
                return Handled::Done;
            }
            Action::ToggleInspector => {
                self.toggle_pane(Pane::Inspector);
                return Handled::Done;
            }
            Action::ToggleAssets => {
                self.toggle_pane(Pane::Assets);
                return Handled::Done;
            }
            Action::ToggleUndoHistory => {
                self.toggle_pane(Pane::UndoHistory);
                return Handled::Done;
            }
            Action::ToggleTimeline => {
                self.toggle_pane(Pane::Timeline);
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::ToggleAgent => {
                self.toggle_pane(Pane::Agent);
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::AttachAssetToAgent => {
                let key = self
                    .asset_browser
                    .selected_agent_asset()
                    .map(|(id, category)| {
                        super::agent_panel::AssetAttachmentKey::asset(id.to_owned(), category)
                    });
                self.attach_asset_to_agent(key);
                return Handled::Done;
            }
            Action::ToggleScriptPanels => {
                self.toggle_pane(Pane::ScriptPanels);
                return Handled::Done;
            }
            Action::ToggleAudioMixer => {
                self.toggle_pane(Pane::AudioMixer);
                return Handled::Done;
            }
            Action::ToggleAnimator => {
                self.toggle_pane(Pane::Animator);
                return Handled::Done;
            }
            Action::ToggleBehaviorTree => {
                self.toggle_pane(Pane::BehaviorTree);
                return Handled::Done;
            }
            Action::ToggleVersionControl => {
                self.toggle_pane(Pane::VersionControl);
                return Handled::Done;
            }
            Action::Tutorials => {
                self.show_pane(Pane::Tutorials, true);
                return Handled::Done;
            }
            Action::ToggleFrameDebugger => {
                self.toggle_pane(Pane::FrameDebugger);
                return Handled::Done;
            }
            Action::ToggleProfiler => {
                self.toggle_pane(Pane::Profiler);
                return Handled::Done;
            }
            Action::ToggleConsole => {
                self.toggle_pane(Pane::Console);
                return Handled::Done;
            }
            Action::LayoutDefault => {
                self.switch_layout(LayoutKind::Default);
                return Handled::Done;
            }
            Action::LayoutSideBySide => {
                self.switch_layout(LayoutKind::SideBySide);
                return Handled::Done;
            }
            Action::ResetLayout => {
                self.reset_layout();
                return Handled::Done;
            }
            Action::SaveLayoutAs => {
                self.begin_save_layout();
                return Handled::Done;
            }
            Action::MaximizePanel => {
                self.toggle_maximize(None);
                return Handled::Done;
            }
            Action::PopOutPanel => {
                self.pop_out_in_use(None);
                return Handled::Done;
            }
            Action::FindContent => {
                self.show_pane(Pane::Assets, false);
                self.asset_browser.focus_search = true;
                return Handled::Done;
            }
            Action::ReloadEditorScripts => {
                self.reload_editor_scripts();
                return Handled::Done;
            }
            Action::RecoveryCheckpoints => {
                match self.commit_in_the_way() {
                    Some(error) => self.error = Some(error),
                    None => self.recovery_requested = true,
                }
                return Handled::Done;
            }
            Action::Save => {
                self.save();
                return Handled::Done;
            }
            Action::Preferences => {
                self.workspace.open_settings(SettingsPage::General);
                return Handled::Done;
            }
            Action::KeyboardShortcuts => {
                self.workspace.open_settings(SettingsPage::Shortcuts);
                return Handled::Done;
            }
            Action::CommandPalette => {
                self.palette = Some(Default::default());
                return Handled::Done;
            }
            Action::FindObjects => {
                self.hierarchy_search.focus_requested = true;
                return Handled::Done;
            }
            Action::FindProperties => {
                self.show_pane(Pane::Inspector, false);
                self.inspector_search.focus_requested = true;
                return Handled::Done;
            }
            Action::PlaceSelectionOnGround => {
                self.ground_from_ui(None);
                return Handled::Done;
            }
            Action::SaveAsPrefab => {
                self.save_selection_as_prefab();
                return Handled::Done;
            }
            Action::CreateRagdoll => {
                self.create_ragdoll_from_ui();
                return Handled::Done;
            }
            Action::CreatePieces => {
                self.open_create_pieces();
                return Handled::Done;
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::FlattenAlongPath => {
                self.flatten_along_path();
                return Handled::Done;
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::FlattenAlongPath => return Handled::Package("not available on this platform"),
            Action::GroupSelection => {
                self.group_selection_from_ui(None);
                return Handled::Done;
            }
            Action::NewFolder => {
                self.new_folder_from_ui();
                return Handled::Done;
            }
            Action::FolderFromSelection => {
                self.folder_from_selection(None);
                return Handled::Done;
            }
            Action::SetGameCameraFromView => {
                self.begin_camera_capture();
                return Handled::Done;
            }
            Action::Rename => {
                if let Some(folder) = self.current_folder.clone() {
                    self.reveal_folder(&folder);
                    self.begin_folder_rename(&folder, true);
                } else if let Some(index) = self
                    .selected_index
                    .filter(|&index| self.visible_row_of(index).is_some())
                {
                    self.begin_hierarchy_rename(index, true);
                }
                return Handled::Done;
            }
            Action::Frame => {
                self.error = self.frame_objects(None, None).err().map(str::to_owned);
                return Handled::Done;
            }
            Action::IsolateSelection => {
                self.isolate_selection();
                return Handled::Done;
            }
            Action::ExitIsolation => {
                self.exit_isolation();
                return Handled::Done;
            }
            Action::ExpandAll | Action::CollapseAll => {
                self.set_tree_collapsed(action == Action::CollapseAll);
                return Handled::Done;
            }
            Action::MoveToView | Action::AlignWithView => {
                self.move_selection_to_view(action);
                return Handled::Done;
            }
            Action::SaveView => {
                self.begin_save_view();
                return Handled::Done;
            }
            Action::Measure => {
                if self.measure.active() {
                    self.measure.exit();
                } else {
                    self.tile_tool.exit();
                    self.foliage_tool.exit();
                    #[cfg(any(target_os = "linux", windows))]
                    self.terrain_tool.exit();
                    self.transform_tool.cancel_surface();
                    self.collider_tool.exit();
                    self.measure.enter();
                }
                return Handled::Done;
            }
            Action::GoToView1 | Action::GoToView2 | Action::GoToView3 | Action::GoToView4 => {
                if let Err(error) = self.go_to_view(go_to_view_index(action)) {
                    self.error = Some(error);
                }
                return Handled::Done;
            }
            Action::ShadingLit => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Lit;
                return Handled::Done;
            }
            Action::ShadingUnlit => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Unlit;
                return Handled::Done;
            }
            Action::ShadingWireframe => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Wireframe;
                return Handled::Done;
            }
            Action::ShadingNormals => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Normals;
                return Handled::Done;
            }
            Action::ShadingRoughness => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Roughness;
                return Handled::Done;
            }
            Action::ShadingMetallic => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Metallic;
                return Handled::Done;
            }
            Action::ShadingAlbedo => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Albedo;
                return Handled::Done;
            }
            Action::ShadingAo => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Ao;
                return Handled::Done;
            }
            Action::ShadingDepth => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Depth;
                return Handled::Done;
            }
            Action::ShadingClusters => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Clusters;
                return Handled::Done;
            }
            Action::ShadingCascades => {
                self.view.navigation.shading_mode = rot_render::ShadingMode::Cascades;
                return Handled::Done;
            }
            Action::ShadingCycle => {
                self.view.navigation.shading_mode = self.view.navigation.shading_mode.next();
                return Handled::Done;
            }
            Action::CreateCanvas
            | Action::CreateWorldCanvas
            | Action::CreateUiText
            | Action::CreateUiImage
            | Action::CreateUiButton
            | Action::CreateUiSlider
            | Action::CreateUiToggle
            | Action::CreateUiInputField
            | Action::CreateUiDropdown
            | Action::CreateOnScreenStick
            | Action::CreateOnScreenButton => {
                self.create_game_ui(action);
                return Handled::Done;
            }
            Action::CreateEmpty
            | Action::CreateCube
            | Action::CreateSphere
            | Action::CreateCapsule
            | Action::CreateTriangularPrism
            | Action::CreateCylinder
            | Action::CreatePlane
            | Action::CreateSprite
            | Action::CreateWater
            | Action::CreateDecal
            | Action::CreateRoad
            | Action::CreatePhysicsSprite
            | Action::Create2dCamera
            | Action::CreateTilemap
            | Action::CreateLight2d
            | Action::CreateLight
            | Action::CreateDirectionalLight
            | Action::CreateSpotLight
            | Action::CreateAreaLight => {
                self.create(action, None);
                return Handled::Done;
            }
            Action::Duplicate => {
                self.duplicate_from_ui(None);
                return Handled::Done;
            }
            Action::Delete => {
                match self.current_folder.clone() {
                    Some(folder) => self.delete_folder(&folder),
                    None => self.delete(None),
                }
                return Handled::Done;
            }
            Action::Undo | Action::Redo => {
                let (cursor, _) = self.session.history_position();
                let target = if action == Action::Undo {
                    cursor.saturating_sub(1)
                } else {
                    cursor + 1
                };
                self.navigate_history(target);
            }
            Action::Copy => {
                self.copy_selection();
                return Handled::Done;
            }
            Action::Cut => {
                self.cut_selection();
                return Handled::Done;
            }
            Action::Paste => {
                self.paste_clip();
                return Handled::Done;
            }
            Action::SelectAll => {
                self.select_all();
                return Handled::Done;
            }
            Action::Projection => {
                self.view.navigation.toggle_projection = true;
                return Handled::Done;
            }
            Action::Front
            | Action::Back
            | Action::Left
            | Action::Right
            | Action::Top
            | Action::Bottom
            | Action::Isometric
            | Action::FreeView => {
                self.view.navigation.view_preset = component_commands::view_preset(action);
                return Handled::Done;
            }
            Action::Quit => {
                self.request_exit(false);
                return Handled::Done;
            }
            Action::NewProject => {
                self.request_exit(true);
                return Handled::Done;
            }
            Action::OpenProject => {
                self.project_switch = Some(ProjectSwitch::new());
                self.error = None;
                return Handled::Done;
            }
            Action::FocusRuntime => {
                self.focus_game_controls();
                return Handled::Done;
            }
            Action::GameCamera => {
                self.create_camera_object();
                return Handled::Done;
            }
            Action::GameUi => {
                self.open_game_hud();
                return Handled::Done;
            }
            Action::Documentation => {
                self.documentation.open();
                return Handled::Done;
            }
            Action::AuthoringGuides => {
                self.authoring_guides = Some(component_authoring_guides::Dialog::default());
                return Handled::Done;
            }
            Action::About => {
                self.about_requested = true;
                return Handled::Done;
            }
            Action::AiConnection => {
                #[cfg(any(unix, windows))]
                {
                    self.request_connection = true;
                }
                return Handled::Done;
            }
            // Panel cycling and Import need the egui context: `command_from_ui`.
            Action::NextPanel | Action::PreviousPanel => return Handled::NeedsContext,
            #[cfg(any(target_os = "linux", windows))]
            Action::BakeLightProbes | Action::BakeLighting => return Handled::NeedsContext,
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::BakeLightProbes | Action::BakeLighting => {
                return Handled::Package("not available on this platform")
            }
            #[cfg(any(target_os = "linux", windows))]
            Action::FindUses | Action::ImportAsset => return Handled::NeedsContext,
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::ImportAsset => return Handled::Package("not available on this platform"),
            #[cfg(target_os = "linux")]
            Action::ExportPackage | Action::ImportPackage => return Handled::NeedsContext,
            #[cfg(not(target_os = "linux"))]
            Action::ExportPackage | Action::ImportPackage => {
                return Handled::Package("not available on this platform")
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::Export | Action::BuildAndRun => {
                return Handled::Package("not available on this platform")
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            Action::RefreshAssets => return Handled::Package("not available on this platform"),
            Action::ScriptDebugger => {
                self.show_pane(Pane::ScriptDebugger, true);
                return Handled::Done;
            }
            Action::DebugContinue
            | Action::DebugStep
            | Action::DebugStepInto
            | Action::DebugStepOut
            | Action::DebugStop => {
                self.debugger_command(action);
                return Handled::Done;
            }
        }
        Handled::Done
    }

    fn menu_action(&mut self, ui: &mut egui::Ui, action: Action) {
        let clicked = if matches!(action, Action::Undo | Action::Redo) {
            if let Some(label) = self.session.history_label(action == Action::Undo) {
                let title = format!("{} {label}", action.label());
                let response = ui.add(
                    egui::Button::new(title).shortcut_text(self.workspace.shortcut_hint(action)),
                );
                if response.clicked() {
                    ui.close();
                }
                response.clicked()
            } else {
                action_menu_item(ui, &self.workspace, action, true)
            }
        } else {
            action_menu_item(
                ui,
                &self.workspace,
                action,
                self.prefab_stage_allows(action),
            )
        };
        if clicked {
            self.command_from_ui(ui.ctx(), action);
        }
    }
}

/// The saved view Go to View 1–4 opens.
fn go_to_view_index(action: Action) -> usize {
    match action {
        Action::GoToView1 => 0,
        Action::GoToView2 => 1,
        Action::GoToView3 => 2,
        _ => 3,
    }
}

/// Commands at the end of View Presets, each disabled with its reason.
fn view_command_items(
    ui: &mut egui::Ui,
    workspace: &Workspace,
    items: &[(Action, Option<Option<Text>>)],
    chosen: &mut Option<Action>,
) {
    for (index, &(action, refusal)) in items.iter().enumerate() {
        if index == 0 {
            ui.separator();
        }
        let response = ui.add_enabled(
            refusal.is_none(),
            egui::Button::new(action.label()).shortcut_text(workspace.shortcut_hint(action)),
        );
        if let Some(Some(reason)) = refusal {
            response.clone().on_disabled_hover_text(reason.plain());
        }
        if response.clicked() {
            *chosen = Some(action);
            ui.close();
        }
    }
}

/// View Presets -> Scene Icons: one tick per kind of icon, Show All and Hide All.
fn scene_icons_menu(ui: &mut egui::Ui, icons: &mut crate::workspace::SceneIcons) {
    use crate::workspace::{SceneIcon, SceneIcons};
    ui.menu_button(Text::SceneIcons.plain(), |ui| {
        if ui
            .add_enabled(
                *icons != SceneIcons::ALL,
                egui::Button::new(Text::SceneIconsShowAll.plain()),
            )
            .clicked()
        {
            *icons = SceneIcons::ALL;
        }
        if ui
            .add_enabled(
                icons.any(),
                egui::Button::new(Text::SceneIconsHideAll.plain()),
            )
            .clicked()
        {
            *icons = SceneIcons::NONE;
        }
        ui.separator();
        for kind in SceneIcon::ALL {
            let mut shown = icons.shows(kind);
            if ui.checkbox(&mut shown, kind.label().plain()).changed() {
                icons.set(kind, shown);
            }
        }
    });
}

fn action_menu_item(
    ui: &mut egui::Ui,
    workspace: &Workspace,
    action: Action,
    enabled: bool,
) -> bool {
    let item = ui.add_enabled(
        enabled,
        egui::Button::new(action.label()).shortcut_text(workspace.shortcut_hint(action)),
    );
    tutorial::mark(ui, action.label(), &item);
    let clicked = item.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn hierarchy_disclosure(ui: &mut egui::Ui, name: &str, collapsed: bool) -> egui::Response {
    let size = crate::ui_kit::tokens::CONTROL_HEIGHT;
    let label = if collapsed {
        Text::HierarchyExpand
    } else {
        Text::HierarchyCollapse
    }
    .plain()
    .replace("{name}", name);
    let response = ui.add_sized([size, ROW_HEIGHT], egui::Button::new("").frame(false));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    crate::ui_kit::disclosure_chevron(ui, &response, response.rect.center(), !collapsed);
    crate::editor_theme::paint_focus_ring(ui, &response);
    response.on_hover_text(label)
}

fn hierarchy_key(ui: &egui::Ui, id: egui::Id) -> Option<(egui::Key, egui::Modifiers)> {
    let key = ui.input_mut(|input| {
        if input.key_pressed(egui::Key::Tab) || input.key_pressed(egui::Key::Escape) {
            return None;
        }
        for key in [
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
        ] {
            // Before the plain arrows: egui matches a plain arrow with Alt held.
            if matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight)
                && input.consume_key(egui::Modifiers::ALT, key)
            {
                return Some((key, egui::Modifiers::ALT));
            }
            if matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown)
                && input.consume_key(egui::Modifiers::SHIFT, key)
            {
                return Some((key, egui::Modifiers::SHIFT));
            }
            if input.consume_key(egui::Modifiers::NONE, key) {
                return Some((key, egui::Modifiers::NONE));
            }
        }
        None
    });
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
        if key.is_some() {
            // A newly focused row can still have queued egui arrow navigation.
            memory.move_focus(egui::FocusDirection::None);
        }
    });
    key
}

fn hierarchy_rows(objects: &[ObjectNode]) -> (Vec<(usize, usize)>, Vec<Option<usize>>) {
    let hierarchy = ObjectHierarchy::build(objects).expect("validated component session");
    let mut children = vec![Vec::new(); objects.len()];
    let mut rows = Vec::with_capacity(objects.len());
    let mut stack = Vec::new();
    for (index, parent) in hierarchy.parents.iter().copied().enumerate().rev() {
        if let Some(parent) = parent {
            children[parent].push(index);
        } else {
            stack.push((index, 0));
        }
    }
    while let Some((index, depth)) = stack.pop() {
        rows.push((index, depth));
        stack.extend(children[index].iter().map(|&child| (child, depth + 1)));
    }
    (rows, hierarchy.parents)
}

impl ComponentWorkspace {
    fn select_and_frame_hierarchy_name(&mut self, index: usize) {
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return;
        }
        let id = self.session.scene().objects[index].id.clone();
        self.select(Some(id));
        self.error = self.frame_objects(None, None).err().map(str::to_owned);
    }

    fn frame_objects(
        &mut self,
        target: Option<&str>,
        direction: Option<rot_render::ViewPreset>,
    ) -> Result<rot_render::CameraState, &'static str> {
        // In Play, Frame Selected fits the running scene as this frame
        // draws it; framing from a preset direction still needs Stop.
        let running = self.runtime.in_play_mode();
        if running && direction.is_some() {
            return Err("Stop Play to frame scene objects.");
        }
        let aspect = self.view.aspect.ok_or("Open the Scene view first.")?;
        let scene = self.session.scene();
        let mut ids = HashSet::new();
        let mut lights = Vec::new();
        let mut root_depth = None;
        for &(index, depth) in &self.rows {
            let object = &scene.objects[index];
            let id = object.id.as_str();
            if root_depth.is_some_and(|root| depth <= root) {
                root_depth = None;
            }
            if root_depth.is_none()
                && target.map_or_else(|| self.selection.contains(id), |target| target == id)
            {
                root_depth = Some(depth);
            }
            if root_depth.is_some() {
                ids.insert(id);
                lights.extend(object.components.iter().filter_map(|component| {
                    (component.enabled && matches!(component.kind, Component::Light { .. }))
                        .then_some(component.id.as_str())
                }));
            }
        }
        // Objects the game created frame from their running pose.
        let runtime_ids = if running && target.is_none() {
            self.selected_runtime_branches()
        } else {
            HashSet::new()
        };
        ids.extend(runtime_ids.iter().map(String::as_str));
        if let Some(target) = target.filter(|id| running && self.runtime_rows.is_runtime(id)) {
            ids.insert(target);
        }
        if ids.is_empty() {
            return Err("Choose an object to frame.");
        }
        if running {
            let frame = self
                .runtime
                .displayed_frame()
                .and_then(|frame| frame.draw_frame.as_ref())
                .ok_or("Wait for the first running frame to frame scene objects.")?;
            let camera = rot_render::component_preview::framed_camera_in_frame(
                frame,
                &ids,
                lights.into_iter(),
                &self.meshes,
                aspect,
                self.view.navigation.camera,
            )
            .or_else(|| self.framed_world_parts(&ids, aspect, None))
            .ok_or("The selected objects are not in the running scene.")?;
            self.view.navigation.camera = Some(camera);
            self.view.navigation.clear_fit_error = true;
            return Ok(camera);
        }
        let camera = self
            .current_animation_preview()
            .map(|preview| &preview.projection)
            .or_else(|| self.preview.as_ref().ok())
            .and_then(|preview| {
                preview.framed_camera_with_lights(
                    &ids,
                    lights.into_iter(),
                    &self.meshes,
                    aspect,
                    self.view.navigation.camera,
                    direction,
                )
            })
            .or_else(|| self.framed_world_parts(&ids, aspect, direction))
            .ok_or("The selected hierarchy has no visible geometry or lights to frame.")?;
        self.view.navigation.camera = Some(camera);
        self.view.navigation.clear_fit_error = true;
        Ok(camera)
    }

    fn viewport(&mut self, ui: &mut egui::Ui, blocked: bool) -> Option<PaintedViewport> {
        let ctx = ui.ctx().clone();
        let frame = self.runtime.displayed_frame().cloned();
        if let Some(fonts) = self.world_canvas_fonts() {
            self.scene_canvases.set_fonts(fonts);
        }
        let scene = if let Some(frame) = &frame {
            frame.scene.as_ref()
        } else {
            match &self.preview {
                Ok(preview) => preview.scene(),
                Err(error) => {
                    ui.colored_label(editor_theme::colors(ui).error, error.to_string());
                    return None;
                }
            }
        };
        let selection: Vec<_> = self.selection.iter().map(String::as_str).collect();
        let in_play = self.runtime.in_play_mode();
        let editing = frame.is_none() && !in_play;
        let physics_frame = frame.as_ref().filter(|frame| {
            in_play
                && self
                    .runtime
                    .frame_is_current(frame, self.session.revision())
        });
        self.view.navigation.collider_overlay_available = true;
        self.view.navigation.capture_camera_label = (!self.runtime.in_play_mode()
            && self.prefab_stage.is_none())
        .then_some(Text::SetGameCameraFromView.plain());
        self.view.navigation.enabled = !blocked && !self.viewport_edit_active();
        let mut tool = None;
        let mut scene_icons = self.workspace.prefs.scene_icons;
        let mut script_gizmos = self.workspace.prefs.script_gizmos;
        // The first view keeps its 2D switch with the settings.
        let first_view = self.views.current() == 0;
        if first_view {
            self.view.navigation.flat_view = self.workspace.prefs.scene_2d;
        }
        let mut animate_materials = self.view.animate_materials.is_some();
        // Material shaders and film grain see this view's own clock while
        // editing with the box ticked, and the game clock in Play. Repaint only when there is
        // a shader to animate, so an idle editor stays idle.
        self.view.navigation.shader_time = self
            .view
            .animate_materials
            .filter(|_| editing)
            .map(|since| since.elapsed().as_secs_f32());
        // Film grain moves with the same clock.
        let grain = scene
            .post_process
            .as_ref()
            .is_some_and(|post| post.film_grain.strength > 0.0);
        // Foliage sways with the same clock.
        let swaying = scene.wind.is_some_and(|wind| !wind.is_calm())
            && self
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .any(|component| {
                    matches!(&component.kind,
                        rot_scene::component_scene::Component::Foliage(foliage)
                            if foliage.wind_response > 0.0)
                });
        // A screen color shader that takes time moves with it too.
        let timed_screen = self
            .view
            .navigation
            .screen_color
            .as_ref()
            .is_some_and(rot_render::PreparedScreenColor::uses_time);
        if self.view.navigation.shader_time.is_some()
            && (grain
                || swaying
                || timed_screen
                || scene
                    .materials
                    .values()
                    .any(|material| material.surface_shader.is_some()))
        {
            ui.ctx().request_repaint();
        }
        let tools_enabled = !blocked && !self.runtime.in_play_mode();
        let surface_tool_enabled = tools_enabled && self.can_snap_to_surface();
        let sculpt_tool_enabled = tools_enabled && self.sculpt_terrain_available();
        let tiles_tool_enabled = tools_enabled && self.can_paint_tiles();
        let mut view_items = self.view_move_commands();
        view_items.extend(self.view_preset_commands());
        let mut view_action = None;
        let saved_views = component_chrome::SavedViewsMenu {
            names: self.saved_view_names(),
            refusal: self.views_refusal(),
            save_refusal: self.save_view_refusal(),
        };
        let mut view_request = None;
        let mut surface = rot_render::allocate_viewport_with_menus(
            ui,
            scene,
            selection.as_slice(),
            &mut self.view.navigation,
            Some(rot_render::ViewportMenus {
                shortcut: &|command| component_chrome::viewport_shortcut(&self.workspace, command),
                extra: &mut |ui| {
                    component_chrome::viewport_tool_menu(
                        ui,
                        &self.workspace,
                        &mut tool,
                        component_chrome::ToolMenuEnabled {
                            tools: tools_enabled,
                            surface: surface_tool_enabled,
                            sculpt: sculpt_tool_enabled,
                            tiles: tiles_tool_enabled,
                            measure: !blocked,
                        },
                    );
                },
                diagnostics: &mut |ui| {
                    if editing {
                        scene_icons_menu(ui, &mut scene_icons);
                        ui.checkbox(&mut script_gizmos, Text::ScriptGizmos.plain())
                            .on_hover_text(Text::ScriptGizmosHint.plain());
                        ui.checkbox(&mut animate_materials, Text::AnimateMaterials.plain())
                            .on_hover_text(Text::AnimateMaterialsHelp.plain());
                    }
                    self.physics_debug
                        .menu(ui, &self.physics_settings, physics_frame, in_play);
                },
                view_commands: &mut |ui| {
                    view_command_items(ui, &self.workspace, &view_items, &mut view_action);
                    saved_views.show(ui, &self.workspace, &mut view_request);
                },
                projection_label: Action::Projection.label(),
                cycle_shading_label: Action::ShadingCycle.label(),
            }),
        );
        tool = tool.or(view_action);
        if animate_materials != self.view.animate_materials.is_some() {
            self.view.animate_materials = animate_materials.then(std::time::Instant::now);
        }
        if first_view && self.view.navigation.flat_view != self.workspace.prefs.scene_2d {
            self.workspace.prefs.scene_2d = self.view.navigation.flat_view;
            self.workspace.changed();
            self.workspace.flush();
        }
        if scene_icons != self.workspace.prefs.scene_icons
            || script_gizmos != self.workspace.prefs.script_gizmos
        {
            self.workspace.prefs.scene_icons = scene_icons;
            self.workspace.prefs.script_gizmos = script_gizmos;
            self.workspace.changed();
            self.workspace.flush();
        }
        self.runtime
            .configure_physics_debug(self.physics_debug.epoch());
        let rect = surface.rect;
        if !blocked
            && surface.response.contains_pointer()
            && ui.input(|input| input.pointer.any_pressed())
        {
            self.scene_clipboard_focus = true;
        }
        self.view.aspect = rect.is_positive().then(|| rect.width() / rect.height());
        // Measure owns a plain primary press, so it starts no box selection.
        surface.input_owned = self.viewport_edit_active()
            || (self.transform_tool.surface_armed
                || self.transform_tool.vertex_owns_press()
                || self.measure.active())
                && ui.input(|input| {
                    input.pointer.primary_down()
                        && viewport_transform::surface_primary_is_plain(input)
                });
        let collider_key = (self.session.revision(), self.material_asset_revision());
        let authored = self.session.scene();
        // An object is previewed while it and its parents are enabled.
        let parents = &self.parents;
        let active = |index: usize| {
            std::iter::successors(Some(index), |&index| parents.get(index).copied().flatten()).all(
                |index| {
                    authored
                        .objects
                        .get(index)
                        .is_some_and(|object| object.enabled)
                },
            )
        };
        let particle_selection = self
            .selected_index
            .filter(|&index| editing && index < self.preview_world.len() && active(index));
        // The previews' controls are in the view in use; the others show the
        // same particles and sprite.
        let (particles, sprite) = if self.views.drawing_used() {
            let particles = self.particle_preview.draw(
                ui,
                &mut surface,
                authored,
                collider_key,
                &self.meshes,
                particle_selection,
                &self.preview_world,
                active,
                authored.gravity,
                blocked,
            );
            let sprite = self.sprite_preview.draw(
                ui,
                &mut surface,
                authored,
                particle_selection,
                self.physics_settings.sorting_layers(),
                blocked,
            );
            if self.views.several() {
                let shown = &mut self.views.previews;
                if shown.0.is_some() != particles.is_some() || shown.1.is_some() != sprite.is_some()
                {
                    ui.ctx().request_repaint();
                }
                *shown = (particles.clone(), sprite.clone());
            }
            (particles, sprite)
        } else {
            self.views.previews.clone()
        };
        surface.set_preview_sprite(sprite);
        // Line Renderers show while editing, where a drag or a scrub puts them.
        let lines = if editing {
            let moved = self.transient_worlds(&self.preview_world);
            let (parents, worlds) = (&self.parents, &self.preview_world);
            let shown_stamp = self.shown_stamp();
            self.line_preview.frame(
                shown_stamp,
                component_value_preview::ValuePreview::scene_or(&self.value_preview, &self.session),
                |index| {
                    std::iter::successors(Some(index), |&index| parents[index])
                        .all(|index| authored.objects[index].enabled)
                },
                |index| {
                    moved
                        .get(&index)
                        .or_else(|| worlds.get(index))
                        .copied()
                        .unwrap_or_default()
                },
            )
        } else {
            None
        };
        surface.set_preview_shader_values(self.shader_values.shown());
        surface.set_preview_shape(super::component_shapes::held(ui.ctx()));
        surface.set_preview_particles(component_ribbons::with_lines(particles, lines));
        let preview = if frame.is_some() {
            None
        } else {
            self.transform_tool
                .preview()
                .or_else(|| self.inspector_scrub.as_ref().map(|scrub| scrub.preview()))
                .or_else(|| self.value_preview.as_ref()?.projection())
                .or_else(|| {
                    self.animation_preview
                        .as_ref()
                        .map(|preview| &preview.projection)
                })
                .or(self.preview.as_ref().ok())
        };
        let displayed_scene = preview
            .map(|preview| preview.scene())
            .or_else(|| {
                frame
                    .as_ref()
                    .and_then(|frame| frame.draw_frame.as_ref())
                    .map(|draw| draw.scene())
            })
            .unwrap_or(scene);
        self.view.navigation.screen_color = self.screen_color.for_view(
            self.screen_color_renderer.as_ref(),
            ui.ctx(),
            displayed_scene.screen_color.as_ref(),
            |error| {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::ScreenColorShader.plain(),
                    error,
                )
            },
        );
        // Post Process Volumes' shaders reach the Scene view; cameras' do not.
        let sources = match preview {
            Some(preview) => preview.screen_colors(),
            None => frame
                .as_ref()
                .and_then(|frame| frame.draw_frame.as_ref())
                .map(rot_render::frame_screen_colors)
                .unwrap_or_default(),
        };
        self.view.navigation.screen_colors = self.screen_color.for_sources(
            self.screen_color_renderer.as_ref(),
            ui.ctx(),
            sources,
            |error| {
                self.console.push(
                    crate::console::Level::Warning,
                    Text::ScreenColorShader.plain(),
                    error,
                )
            },
        );
        let canvases = match preview {
            Some(preview) => preview.ui_world(),
            None => frame
                .as_ref()
                .and_then(|frame| frame.draw_frame.as_ref())
                .and_then(rot_scene::SceneDrawFrame::ui_world),
        }
        .cloned();
        self.view.navigation.world_ui =
            self.scene_canvases
                .painter(ui.ctx(), canvases.as_ref(), &self.textures);
        self.view.navigation.atlases = self.sprite_atlases.map();
        let interaction = if let Some(preview) = preview {
            preview.render(
                ui,
                selection.as_slice(),
                &self.meshes,
                &self.textures,
                &mut self.view.navigation,
                surface,
            )
        } else if let Some(draw) = frame.as_ref().and_then(|frame| frame.draw_frame.as_ref()) {
            let draw = component_markers::ai_overlay::with_agents(
                std::borrow::Cow::Borrowed(draw),
                frame.as_ref(),
                &self.selection,
                crate::editor_theme::colors(ui),
            );
            rot_render::render_viewport_draw_frame(
                ui,
                &draw,
                selection.as_slice(),
                &self.meshes,
                self.shown_textures.for_frame(&self.textures, &draw),
                &mut self.view.navigation,
                surface,
            )
        } else {
            rot_render::render_viewport_with_materials(
                ui,
                scene,
                selection.as_slice(),
                &self.meshes,
                &self.textures,
                &mut self.view.navigation,
                surface,
            )
        };
        if frame.is_none() {
            if let Some((index, object)) = self.selected_index.and_then(|index| {
                self.shown_scene()
                    .objects
                    .get(index)
                    .map(|object| (index, object))
            }) {
                if let Some(preview) = preview {
                    for component in &object.components {
                        let sphere = match &component.kind {
                            Component::ReflectionProbe(probe) => {
                                Some((probe.radius, probe.blend_distance))
                            }
                            Component::LightProbe(probe) => {
                                Some((probe.radius, probe.blend_distance))
                            }
                            _ => None,
                        };
                        if let (Some(sphere), Some(world)) = (sphere, self.preview_world.get(index))
                        {
                            super::component_reflection_probe::guide(
                                ui,
                                &interaction,
                                world.w_axis.truncate().to_array(),
                                sphere,
                            );
                        }
                        if matches!(&component.kind, Component::Light { kind, .. } if kind.is_turned())
                        {
                            if let Some(light) = preview.scene().lighting.light(&component.id) {
                                super::lighting_viewport::spot_guide(ui, &interaction, light);
                                component_collider::area_light::guide(
                                    ui,
                                    &interaction,
                                    light,
                                    self.area_light_tool.dragged(&component.id),
                                );
                            }
                        }
                    }
                }
            }
        }
        if editing {
            self.draw_selected_link_guides(ui, &interaction);
        }
        if let Some(canvases) = canvases.as_deref().filter(|_| editing) {
            component_world_canvas::draw_outlines(ui, &interaction, canvases, |id| {
                self.selection.contains(id)
            });
        }
        #[cfg(any(target_os = "linux", windows))]
        if editing && self.views.drawing_used() {
            self.lighting_overlay(ui, interaction.rect, blocked);
        }
        #[cfg(unix)]
        let save_pending = self.pending_save.is_some();
        #[cfg(not(unix))]
        let save_pending = false;
        let edit_blocked = blocked
            || save_pending
            || self.palette.is_some()
            || self.runtime.in_play_mode()
            || self.current_animation_preview().is_some();
        // Measure only reads: handles, gizmos and icons take no click.
        let measuring = self.measure.active();
        let marker = editing
            .then(|| {
                self.draw_component_markers(
                    ui,
                    &interaction,
                    !edit_blocked && !measuring && !self.authored_edit_pending(),
                )
            })
            .flatten();
        self.walkable_ground_frame(&ctx, editing);
        let authored_areas = if editing && self.physics_debug.nav_paths {
            rot_behavior::nav_preview::area_outlines(
                self.session.scene(),
                self.preview_world.as_slice(),
            )
        } else {
            Vec::new()
        };
        self.physics_debug.draw(
            ui,
            &interaction,
            physics_frame,
            &self.physics_settings,
            &self.selection,
            &authored_areas,
        );
        let gizmos_shown = self.script_gizmos_frame();
        if gizmos_shown {
            component_collider::script_gizmos_paint::paint(
                ui,
                &interaction,
                self.script_gizmo_shapes(),
            );
        }
        self.draw_collider_outlines(ui, &interaction, frame.as_ref());
        if frame.is_none() {
            self.draw_decal_outlines(ui, &interaction);
        }
        let tools = self.views.drawing_tools();
        let (moving, collider_hovered, handle_hovered) = if tools {
            self.scene_pointer_tools(
                ui,
                &interaction,
                edit_blocked || measuring,
                gizmos_shown,
                editing,
                frame.as_ref(),
            )
        } else {
            self.show_transform_handles(ui, &interaction, frame.as_ref());
            self.show_measure(ui, &interaction);
            (false, false, false)
        };
        #[cfg(any(target_os = "linux", windows))]
        let sculpting = tools && !moving && self.draw_terrain_tool(ui, &interaction, edit_blocked);
        #[cfg(not(any(target_os = "linux", windows)))]
        let sculpting = false;
        let sculpting = sculpting
            || (tools && !moving && self.draw_foliage_tool(ui, &interaction, edit_blocked));
        let sculpting =
            sculpting || (tools && !moving && self.draw_tile_tool(ui, &interaction, edit_blocked));
        let sculpting = sculpting
            || (tools && !moving && self.draw_measure(ui, &interaction, blocked, frame.as_ref()));
        let marker_owner = marker
            .filter(|_| {
                !moving
                    && !collider_hovered
                    && !handle_hovered
                    && !self.transform_tool.handle_hovered()
            })
            .and_then(|marker| {
                let owner = self.show_marker_hover(ui, &interaction, marker);
                interaction.response.clicked().then(|| owner.to_owned())
            });
        if editing && !moving && !ctx.will_discard() && self.views.drawing_used() {
            self.camera_authoring
                .submit_scene_view(self.view.navigation.camera, &interaction);
        }
        self.settle_view_camera(&ctx);
        if std::mem::take(&mut self.view.navigation.capture_camera_requested) {
            self.begin_camera_capture();
        }
        #[cfg(any(unix, windows))]
        let painted = (!moving).then(|| {
            self.capture_viewport(
                ui,
                frame.as_ref(),
                &interaction,
                capture::CaptureCamera::Scene(self.view.navigation.camera),
            )
        });
        #[cfg(not(any(unix, windows)))]
        let painted = (!moving).then_some(());
        if !blocked && !moving {
            // A drop held for a popped-out Scene view lands where the
            // pointer comes into it.
            let dropped = AssetDrag::released(ui, &interaction.response)
                .or_else(|| self.take_held_asset_drop(ui, &interaction.response));
            if let Some(asset) = dropped.filter(|_| frame.is_none()) {
                let (pointer, ctrl) = ui.input(|input| {
                    (
                        input.pointer.interact_pos().or(input.pointer.hover_pos()),
                        input.modifiers.ctrl,
                    )
                });
                if let Some(pointer) = pointer {
                    let view = scene_drop::ViewDrop {
                        matrices: (interaction.view, interaction.projection),
                        rect: interaction.rect,
                        pointer,
                        pivot: self.view.navigation.camera.map(|camera| camera.target),
                        snap: self.transform_tool.snap || ctrl,
                    };
                    self.place_asset_in_view(&asset, view);
                } else {
                    self.place_asset(&asset, None);
                }
            } else if sculpting {
                // The brush owns clicks and drags in the view.
            } else if let Some(mut ids) = interaction.box_selection {
                // A box selects in the active scene.
                ids.retain(|id| self.other_scene_object(id).is_none());
                self.select_from_panel(&ctx, DeferredSelection::Objects(ids));
            } else if interaction.response.clicked() {
                let hit = marker_owner.or(interaction.picked);
                let other = hit.as_deref().and_then(|id| self.other_scene_object(id));
                let selection = match other {
                    Some((number, id)) => DeferredSelection::OtherScene(number, Some(id)),
                    None => DeferredSelection::Object(hit),
                };
                self.select_from_panel(&ctx, selection);
            }
        }
        self.runtime.paint_play_border(ui, rect);
        self.draw_isolation_notice(ui, rect);
        if let Some(action) = tool {
            self.command_from_ui(&ctx, action);
        }
        if let Some(request) = view_request {
            self.apply_view_request(request);
        }
        painted
    }

    fn transform_options(&mut self, ui: &mut egui::Ui) {
        let (local, pivot) = (self.transform_tool.local, self.transform_tool.pivot);
        let space = if self.transform_tool.local {
            Text::Local.plain()
        } else {
            Text::World.plain()
        };
        let space_combo = egui::ComboBox::from_id_salt("component_move_space")
            .width(56.0)
            .selected_text(space)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.transform_tool.local, false, Text::World.plain());
                ui.selectable_value(&mut self.transform_tool.local, true, Text::Local.plain());
            })
            .response;
        crate::ui_kit::name_control(
            &space_combo,
            egui::Role::ComboBox,
            Text::HandleOrientation.plain(),
            Some(space),
        );
        space_combo.on_hover_text(Text::SceneEditorHandleOrientationWorldOr.plain());
        let pivot_label = |pivot| match pivot {
            Pivot::Center => Text::ComponentCenter.plain(),
            Pivot::Active => Text::Active.plain(),
            Pivot::Individual => Text::ComponentIndividual.plain(),
        };
        let pivot_combo = egui::ComboBox::from_id_salt("component_transform_pivot")
            .width(64.0)
            .selected_text(pivot_label(self.transform_tool.pivot))
            .show_ui(ui, |ui| {
                for pivot in [Pivot::Center, Pivot::Active, Pivot::Individual] {
                    ui.selectable_value(&mut self.transform_tool.pivot, pivot, pivot_label(pivot));
                }
            })
            .response;
        crate::ui_kit::name_control(
            &pivot_combo,
            egui::Role::ComboBox,
            Text::Pivot.plain(),
            Some(pivot_label(self.transform_tool.pivot)),
        );
        pivot_combo.on_hover_text(Text::ComponentTransformPivotHint.plain());
        let mut snap_surface = None;
        let can_snap = self.can_snap_to_surface();
        let snap_text = if self.transform_tool.snap {
            Text::SnapOn.plain()
        } else {
            Text::Snap.plain()
        };
        let snap_combo = egui::ComboBox::from_id_salt("component_move_snap")
            .width(64.0)
            .selected_text(snap_text)
            .show_ui(ui, |ui| {
                ui.checkbox(
                    &mut self.transform_tool.snap,
                    Text::SnapWhileDragging.plain(),
                );
                for (label, value, range, speed, suffix) in [
                    (
                        Text::ComponentMoveSnapDistance,
                        &mut self.transform_tool.snap_distance,
                        0.001..=1000.,
                        0.1,
                        "",
                    ),
                    (
                        Text::ComponentRotateSnapAngle,
                        &mut self.transform_tool.snap_degrees,
                        0.1..=180.,
                        1.,
                        "°",
                    ),
                    (
                        Text::ComponentScaleSnapIncrement,
                        &mut self.transform_tool.snap_scale,
                        0.001..=10.,
                        0.05,
                        "",
                    ),
                ] {
                    crate::ui_kit::property_row(ui, label.plain(), |ui| {
                        ui.add(
                            egui::DragValue::new(value)
                                .speed(speed)
                                .range(range)
                                .suffix(suffix),
                        );
                    });
                }
                ui.separator();
                for action in [Action::SnapSelectionToSurface, Action::SnapVertexToVertex] {
                    if action_menu_item(ui, &self.workspace, action, can_snap) {
                        snap_surface = Some(action);
                    }
                }
            })
            .response;
        crate::ui_kit::name_control(
            &snap_combo,
            egui::Role::ComboBox,
            Text::Snap.plain(),
            Some(snap_text),
        );
        snap_combo.on_hover_text(Text::SnapTip.plain());
        if let Some(action) = snap_surface {
            self.command_from_ui(&ui.ctx().clone(), action);
        }
        if (local, pivot) != (self.transform_tool.local, self.transform_tool.pivot) {
            self.transform_tool.invalidate_target();
        }
    }

    pub(super) fn poll_gamepad(&mut self, ctx: &egui::Context) {
        let capture = self.input_actions.capturing();
        if capture {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let frame = ctx.cumulative_frame_nr();
        if self.gamepad_poll_frame == Some(frame) {
            return;
        }
        self.gamepad_poll_frame = Some(frame);
        let gamepad = self.gamepads.poll();
        if capture {
            self.input_actions.observe_gamepad(&gamepad);
        }
        self.runtime.observe_gamepad(gamepad);
    }

    pub(super) fn attach_input_window(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        self.runtime.attach_input_window(frame, ctx);
    }

    pub(super) fn input_raw_focus(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.runtime.input_raw_focus(ctx, raw);
    }

    #[cfg(any(unix, windows))]
    pub(super) fn release_input(&mut self, ctx: &egui::Context) {
        self.runtime.release_input(ctx);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        ai: &super::ai_indicator::AiStatus,
        close_already_handled: bool,
    ) -> Option<OpenedScene> {
        self.show_workspace_with_ai(ui, true, Some(ai), close_already_handled)
    }

    #[cfg(any(target_os = "linux", windows))]
    fn open_build(&mut self, action: Action) {
        let startup = self
            .startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(super::project_startup::ProjectDirectory::observe_chosen);
        self.build
            .open(&self.path, &self.session.scene().id, startup);
        self.build.prefer_run(action == Action::BuildAndRun);
    }

    #[cfg(any(target_os = "linux", windows))]
    fn show_build_save_prompt(&mut self, ctx: &egui::Context) {
        let Some(action) = self.build_after_save else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("component_save_before_build"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(Text::ComponentUnsaved.plain());
                ui.label(Text::ComponentSaveBeforeBuild.plain());
                self.unsaved_scenes_ui(ui);
                if let Some(error) = self.error.as_ref().filter(|_| self.open_scenes.is_empty()) {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                ui.horizontal(|ui| {
                    cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                    save =
                        editor_theme::primary_button(ui, Text::ComponentSaveContinueBuild.plain())
                            .clicked()
                            || ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                });
            });
        if cancel || modal.should_close() {
            self.build_after_save = None;
        } else if save && self.save_open_scenes() {
            self.build_after_save = None;
            self.open_build(action);
            ctx.request_repaint();
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn poll_build(&mut self) {
        self.build.poll();
        for line in self.build.take_script_lines() {
            self.console.push(
                crate::console::Level::Info,
                Text::EditorScriptSource.plain(),
                line,
            );
        }
        #[cfg(any(target_os = "linux", windows))]
        self.poll_build_review();
    }

    fn input_action_editable(&self) -> bool {
        !self.runtime.in_play_mode()
            && !self.runtime.command_draft_pending()
            && !self.ai_transition_pending()
            && self.material_draft.is_none()
            && self.display_draft.is_none()
            && !self.camera_authoring.pending()
            && !self.viewport_edit_active()
    }

    fn observe_startup(&self) -> Result<super::project_startup::Observation, String> {
        self.startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(super::project_startup::ProjectDirectory::validated)
    }

    fn show_startup_settings(&mut self, ui: &mut egui::Ui) {
        use super::project_startup::Observation;
        project_settings::project_identity(ui, Some(&self.path));
        let can_set = !self.authored_edit_pending()
            && !self.session.is_dirty()
            && !self.runtime.in_play_mode()
            && !self.ai_transition_pending();
        if self.startup_settings.is_none() {
            let observed = self.observe_startup();
            let route = observed
                .as_ref()
                .ok()
                .and_then(Observation::transition_value);
            self.start_action_choice = route.map_or_else(String::new, |(id, _, _)| id.to_owned());
            self.start_target = observed
                .as_ref()
                .ok()
                .and_then(Observation::pinned_destination);
            self.previous_game_name = observed
                .as_ref()
                .ok()
                .and_then(|snapshot| snapshot.project_root().file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.startup_settings = Some(observed);
        }
        let observation = self
            .startup_settings
            .as_ref()
            .expect("observed Startup Scene");
        let game_id = observation
            .as_ref()
            .ok()
            .filter(|current| current.player_settings_editable())
            .and_then(|current| {
                component_game_identity::show(ui, current, &mut self.previous_game_name, can_set)
            });
        let selection = observation
            .as_ref()
            .map_err(String::as_str)
            .and_then(Observation::choice);
        crate::ui_kit::property_row(ui, Text::StartupScene.plain(), |ui| match selection {
            Ok(Some((file, _))) => {
                ui.add(egui::Label::new(file).truncate())
                    .on_hover_text(file);
            }
            Ok(None) => {
                ui.label(Text::StartupDefault.plain());
            }
            Err(reason) => {
                ui.colored_label(editor_theme::colors(ui).error, Text::StartupInvalid.plain())
                    .on_hover_text(reason);
            }
        });
        let mut choose = false;
        let mut reset = false;
        ui.horizontal_wrapped(|ui| {
            choose = ui
                .add_enabled(
                    can_set && observation.is_ok(),
                    egui::Button::new(Text::StartupUseSaved.plain()),
                )
                .on_hover_text(Text::StartupBehaviorHint.plain())
                .on_disabled_hover_text(Text::StartupSaveFirst.plain())
                .clicked();
            reset = ui
                .add_enabled(
                    !self.runtime.in_play_mode()
                        && observation.as_ref().is_ok_and(Observation::exists),
                    egui::Button::new(Text::StartupReset.plain()),
                )
                .clicked();
        });
        let mut set_transition = false;
        let mut choose_destination = false;
        let mut clear_transition = false;
        if let Ok(observation) = observation {
            if selection.is_ok_and(|choice| choice.is_some()) || observation.has_transition() {
                ui.separator();
                ui.heading(Text::StartupTransition.plain());
                if let Some((action, file, reason)) = observation.transition_value() {
                    ui.label(format!("{action} → {file}"));
                    if let Some(reason) = reason {
                        ui.colored_label(editor_theme::colors(ui).error, reason);
                    }
                }
                let ready = !self.runtime.in_play_mode() && !self.authored_edit_pending();
                let buttons = observation.buttons();
                if !buttons.is_empty() {
                    let current = buttons
                        .iter()
                        .find(|(id, _)| id == &self.start_action_choice)
                        .map_or(Text::StartupChooseButton.plain(), |(_, label)| label);
                    crate::ui_kit::property_row_with_label(
                        ui,
                        Text::StartupStartButton.plain(),
                        |ui, label| {
                            egui::ComboBox::from_id_salt("startup_transition_button")
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for (id, name) in buttons {
                                        ui.selectable_value(
                                            &mut self.start_action_choice,
                                            id.clone(),
                                            format!("{name} · {id}"),
                                        );
                                    }
                                })
                                .response
                                .labelled_by(label);
                        },
                    );
                } else {
                    ui.weak(Text::StartupNoButtons.plain());
                }
                crate::ui_kit::property_row_with_label(
                    ui,
                    Text::StartupDestination.plain(),
                    |ui, label| {
                        if let Some((pin, _)) = &self.start_target {
                            ui.add(egui::Label::new(pin.filename()).truncate())
                                .on_hover_text(pin.filename());
                        }
                        choose_destination = ui
                            .add_enabled(ready, egui::Button::new("Choose Scene…"))
                            .labelled_by(label)
                            .clicked();
                    },
                );
                let can_set = ready
                    && self.start_target.is_some()
                    && buttons
                        .iter()
                        .any(|(id, _)| id == &self.start_action_choice);
                ui.horizontal_wrapped(|ui| {
                    set_transition = ui
                        .add_enabled(
                            can_set,
                            egui::Button::new(Text::StartupSetTransition.plain()),
                        )
                        .clicked();
                    clear_transition = ui
                        .add_enabled(
                            ready && observation.has_transition(),
                            egui::Button::new(Text::StartupClearTransition.plain()),
                        )
                        .clicked();
                });
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(editor_theme::colors(ui).error, error);
        }
        if let Ok(observation) = observation {
            let result = if let Some(id) = game_id {
                Some(id.and_then(|value| observation.set_game_identity(value)))
            } else if choose {
                Some(observation.use_saved(&self.path, &self.session))
            } else if reset {
                Some(observation.reset())
            } else if set_transition {
                self.start_target.as_ref().map(|(pin, id)| {
                    observation.set_picked_transition(&self.start_action_choice, pin, id)
                })
            } else if clear_transition {
                Some(observation.clear_transition())
            } else {
                None
            };
            match result {
                Some(Ok(())) => {
                    self.startup_settings = None;
                    self.error = None;
                }
                Some(Err(error)) => self.error = Some(error),
                None => {}
            }
        }
        if choose_destination {
            self.scene_picker = Some(ScenesPicker::new(
                ScenePickerPurpose::Destination,
                self.startup_project.clone(),
                &self.path,
            ));
        }
    }

    fn show_project_settings(&mut self, ctx: &egui::Context) {
        let Some(mut page) = self.project_settings else {
            return;
        };
        self.runtime.release_input(ctx);
        let pending = self.input_actions.pending();
        if !matches!(
            page,
            ProjectPage::Build
                | ProjectPage::Player
                | ProjectPage::Audio
                | ProjectPage::GameVariables
                | ProjectPage::ShaderValues
                | ProjectPage::Physics
                | ProjectPage::Localization
        ) && !pending
            && self.scene_picker.is_none()
            && !self.input_actions.capturing()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.project_settings = None;
            self.startup_settings = None;
            self.player_settings = None;
            self.build_scenes_settings = None;
            return;
        }
        let editable = self.input_action_editable();
        let physics_editable = self.physics_settings_editable();
        if (matches!(
            page,
            ProjectPage::Build
                | ProjectPage::Player
                | ProjectPage::Audio
                | ProjectPage::GameVariables
                | ProjectPage::ShaderValues
                | ProjectPage::Localization
        ) && editable)
            || (page == ProjectPage::Physics && physics_editable && self.physics_removal.is_none())
        {
            if let Some(action) = self.workspace.history_shortcut(ctx) {
                self.command_from_ui(ctx, action);
            }
        }
        let mut edit = None;
        let mut open = true;
        let mut show_me = false;
        let in_tutorial = self.tutorial_uses_settings();
        #[cfg(target_os = "linux")]
        let mut build = false;
        project_settings::settings_window(
            ctx,
            &mut page,
            &mut open,
            pending || self.physics_removal.is_some(),
            true,
            in_tutorial.then_some(&mut show_me),
            |ui, page| match page {
                ProjectPage::Project => self.show_startup_settings(ui),
                ProjectPage::Player => {
                    ui.add_enabled_ui(editable, |ui| self.show_player_settings(ui));
                }
                ProjectPage::InputActions => {
                    self.show_input_settings(ui, editable && !self.input_actions.pending());
                    if !editable {
                        ui.weak(Text::InputActionsStopPlay.plain());
                    }
                    if self.project_settings != Some(ProjectPage::InputActions) {
                        self.refresh_input_actions();
                    }
                    if self.input_actions_available() {
                        ui.weak(Text::InputActionsProjectWide.plain());
                        let document = component_input_actions::ProjectActions {
                            scene_id: &self.session.scene().id,
                            revision: self.session.revision(),
                            map: &self.input_action_map,
                        };
                        edit = self.input_actions.show(ui, &document, editable);
                    } else {
                        ui.weak(Text::InputActionsNeedProject.plain());
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(editor_theme::colors(ui).error, error);
                    }
                }
                ProjectPage::Audio => {
                    if self.project_settings != Some(ProjectPage::Audio) {
                        self.refresh_audio_settings();
                    }
                    self.show_audio_settings(ui, editable);
                }
                ProjectPage::GameVariables => {
                    if self.project_settings != Some(ProjectPage::GameVariables) {
                        self.refresh_game_variables();
                    }
                    self.show_game_variables(ui, editable);
                }
                ProjectPage::ShaderValues => {
                    if self.project_settings != Some(ProjectPage::ShaderValues) {
                        self.refresh_shader_values();
                    }
                    self.show_shader_values(ui, editable);
                }
                ProjectPage::Localization => self.show_localization_settings(ui, editable),
                ProjectPage::Physics => {
                    if self.project_settings != Some(ProjectPage::Physics) {
                        self.physics_error = self
                            .refresh_physics_settings()
                            .err()
                            .map(|error| error.to_string());
                    }
                    self.show_physics_settings(ui, physics_editable);
                    self.show_sorting_layers(ui, physics_editable);
                }
                ProjectPage::Build => {
                    self.show_build_scenes(ui, editable);
                    ui.separator();
                    ui.add_enabled_ui(editable, |ui| self.show_player_settings(ui));
                    if let Some(error) = &self.error {
                        ui.colored_label(editor_theme::colors(ui).error, error);
                    }
                    ui.separator();
                    ui.label(Text::LinuxX8664.plain());
                    #[cfg(target_os = "linux")]
                    {
                        build = editor_theme::primary_button(ui, Action::Export.label()).clicked();
                    }
                }
            },
        );
        if show_me {
            self.show_tutorial_step();
        }
        if let Some(edit) = edit {
            use crate::input_ui::Edit;
            let result = match edit {
                Edit::Set {
                    revision,
                    id,
                    definition,
                } => self.set_input_action(revision, &id, Some(definition)),
                Edit::Remove { revision, id } => self.set_input_action(revision, &id, None),
            };
            match result {
                Ok(_) => {
                    self.input_actions.clear();
                    self.refresh();
                    self.error = None;
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if !open && self.input_actions.pending() {
            self.input_actions.cancel_capture();
            self.error = Some(Text::InputActionsCloseDraft.plain().into());
        }
        let removing_layer = self.physics_removal.is_some();
        if open && page == ProjectPage::Physics {
            self.show_layer_removal(ctx);
        } else {
            self.physics_removal = None;
        }
        if matches!(
            page,
            ProjectPage::Build
                | ProjectPage::Player
                | ProjectPage::Audio
                | ProjectPage::Physics
                | ProjectPage::Localization
        ) && !removing_layer
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            open = false;
        }
        self.project_settings = (open || self.input_actions.pending()).then_some(page);
        if !matches!(
            self.project_settings,
            Some(ProjectPage::Player | ProjectPage::Build)
        ) {
            self.player_settings = None;
        }
        if self.project_settings != Some(ProjectPage::Build) {
            self.build_scenes_settings = None;
            self.build_configuration_rename = None;
        }
        if self.project_settings != Some(ProjectPage::InputActions) {
            self.input_settings_observation = None;
        }
        if self.project_settings != Some(ProjectPage::Localization) {
            self.localization_settings = None;
        }
        if self.project_settings != Some(ProjectPage::Project) {
            self.startup_settings = None;
        }
        #[cfg(target_os = "linux")]
        if build {
            self.project_settings = None;
            self.command(Action::Export);
        }
    }

    fn object_clipboard_shortcuts(&self, ctx: &egui::Context, blocked: bool) -> bool {
        if blocked
            || self.workspace.settings_open
            || self.runtime.in_play_mode()
            || self.authored_edit_pending()
            || self.ai_transition_pending()
            || self.hierarchy_rename.is_some()
            || self.dock_dragging
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(egui::Memory::top_modal_layer).is_some()
            || ctx.text_edit_focused()
        {
            return false;
        }
        let focused = ctx.memory(egui::Memory::focused);
        let hierarchy = focused.is_some() && focused == self.hierarchy_clipboard_focus;
        let scene = (focused.is_none() || focused == self.scene_clipboard_anchor)
            && self.scene_clipboard_focus
            && self.scene_view_active()
            && !self.game_view_active();
        hierarchy || scene
    }

    #[cfg(test)]
    fn show_workspace(&mut self, ui: &mut egui::Ui, draw_viewport: bool) -> Option<OpenedScene> {
        self.show_workspace_with_ai(ui, draw_viewport, None, false)
    }

    fn focused_panel_history(&self, ctx: &egui::Context, blocked: bool) -> Option<Action> {
        if !blocked && (self.game_view.canvas_has_focus(ctx) || self.sequencer.sheet_has_focus(ctx))
        {
            self.workspace.history_shortcut(ctx)
        } else {
            None
        }
    }

    pub(super) fn show_workspace_with_ai(
        &mut self,
        ui: &mut egui::Ui,
        draw_viewport: bool,
        ai: Option<&super::ai_indicator::AiStatus>,
        close_already_handled: bool,
    ) -> Option<OpenedScene> {
        self.begin_tutorial_marks(ui.ctx());
        let opened = self.draw_workspace(ui, draw_viewport, ai, close_already_handled);
        self.finish_tutorial_marks(ui);
        self.follow_hidden_tutorial();
        opened
    }

    fn draw_workspace(
        &mut self,
        ui: &mut egui::Ui,
        draw_viewport: bool,
        ai: Option<&super::ai_indicator::AiStatus>,
        close_already_handled: bool,
    ) -> Option<OpenedScene> {
        let ctx = ui.ctx().clone();
        rot_app::rot_set_clipboard_key_routing(&ctx, false);
        // A popped-out Scene view keeps it while its window has focus.
        let scene_window_focused = Pane::SCENES
            .iter()
            .any(|pane| self.popped.window_focused(*pane));
        if ctx.input(|input| !input.focused && !scene_window_focused || input.pointer.any_pressed())
        {
            self.scene_clipboard_focus = false;
        }
        self.warn_missing_sky_panorama();
        self.warn_unusable_lookup_table();
        // Mute Audio as saved, also when the Game view is not drawn.
        self.runtime
            .set_game_audio_muted(self.workspace.prefs.mute_game_audio);
        self.run_queued_editor_script();
        self.reload_saved_editor_scripts(&ctx);
        self.ask_about_project_scripts(&ctx);
        self.sync_runtime_rows();
        crate::focus::track_focus(&ctx);
        let raw_close =
            !close_already_handled && ctx.input(|input| input.viewport().close_requested());
        if raw_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.queue_native_close();
        }
        let native_close_requested = self.native_close == Some(NativeClose::Ready);
        if self
            .project_switch
            .as_ref()
            .is_some_and(ProjectSwitch::choosing)
            && !native_close_requested
        {
            self.runtime.input_escape(&ctx);
            #[cfg(any(target_os = "linux", windows))]
            self.agent_panel.show_model_dialog(&ctx, false);
            #[cfg(any(target_os = "linux", windows))]
            self.show_agent_play_check_refresh_dialog(&ctx, false);
            #[cfg(any(target_os = "linux", windows))]
            self.agent_panel.finish_dock_pass();
            return self.show_project_switch(ui);
        }
        let guides_open = self.show_authoring_guides(&ctx);
        // Before the workspace's own keys, so Escape in the window closes it.
        if let Some(url) = self.documentation.show(&ctx) {
            self.url_request = Some(url);
        }
        #[cfg(any(target_os = "linux", windows))]
        let agent_modal_open = {
            let capture_requested = self.agent_panel.capture_dialog_open();
            let displayed = (capture_requested || self.agent_panel.model_dialog_open())
                && self.agent_dock_displayed();
            let capture_available = capture_requested && displayed;
            let capture_open = self
                .agent_panel
                .show_capture_dialog(&ctx, capture_available);
            let model_open = self
                .agent_panel
                .show_model_dialog(&ctx, displayed && !guides_open && !capture_open);
            let refresh_open = self.show_agent_play_check_refresh_dialog(
                &ctx,
                !guides_open && !capture_open && !model_open,
            );
            capture_open || model_open || refresh_open
        };
        #[cfg(not(any(target_os = "linux", windows)))]
        let agent_modal_open = false;
        #[cfg(any(target_os = "linux", windows))]
        let build_report_open = self.build.report_open();
        #[cfg(not(any(target_os = "linux", windows)))]
        let build_report_open = false;
        let workspace_modal_open = guides_open || agent_modal_open || build_report_open;
        if !workspace_modal_open {
            self.runtime.input_escape(&ctx);
        }
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        if !workspace_modal_open
            && self.hierarchy_rename.as_ref().is_some_and(|draft| {
                draft.focus
                    || draft.field_id.is_some_and(|id| {
                        ctx.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id))
                    })
            })
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            let draft = self
                .hierarchy_rename
                .take()
                .expect("active Hierarchy rename");
            self.focus_renamed(&draft);
        }
        #[cfg(any(target_os = "linux", windows))]
        let build_open = self.build.is_open() || self.build_after_save.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        let build_open = false;
        #[cfg(any(target_os = "linux", windows))]
        let publishing = self.asset_publish_pending();
        #[cfg(not(any(target_os = "linux", windows)))]
        let publishing = false;
        if publishing || self.project_settings.is_some() {
            ui.disable();
        }
        if self.native_close_can_resolve() {
            #[cfg(any(target_os = "linux", windows))]
            self.build.close_report_for_exit();
            self.resolve_native_close_in_ui(&ctx);
        }
        self.poll_runtime(&ctx);
        self.update_sequencer(&ctx);
        self.validate_animation_preview();
        if !workspace_modal_open
            && self.current_animation_preview().is_some()
            && !self.play_checks.open
            && !self.hierarchy_search.is_active()
            && !self.close_pending
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && self.project_settings.is_none()
            && self.palette.is_none()
            && self.project_switch.is_none()
            && !self.clear_play_save_data_pending
            && !egui::Popup::is_any_open(&ctx)
            && !component_timeline::sheet_drag_active(&ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.clear_animation_preview();
        }
        let blocked = workspace_modal_open
            || self.visual_script.is_some()
            || self.clear_play_save_data_pending
            || self.close_pending
            || self.open_scenes.closing.is_some()
            || self.open_scenes.moving.is_some()
            || self.prefab_stage_exit_pending()
            || self.project_switch.is_some()
            || self.open_path.is_some()
            || self.scene_picker.is_some()
            || self.new_scene.is_some()
            || self.save_layout_open()
            || self.view_dialog_open()
            || build_open
            || publishing
            || self.surface_edit_pending()
            || self.music_composer.is_open()
            || self.asset_uses_dialog.is_some()
            || self.play_checks.open
            || self.version_control_asks()
            || self.project_scripts_question_open()
            || crate::branding::is_about_open(&ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.asset_import_frame(&ctx, blocked);
        let asset_dialog = self.asset_browser.file_dialog_open();
        let unfocused = ctx.input(|input| !input.focused);
        // A drag in a popped-out Scene view goes on while its window has focus.
        let interrupted =
            blocked || asset_dialog || native_close_requested || unfocused && !scene_window_focused;
        // A scrub in a popped-out Inspector goes on while its window has focus.
        let scrub_interrupted = blocked
            || asset_dialog
            || native_close_requested
            || unfocused && !self.popped.input.focused;
        let escape_pressed = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if interrupted || self.runtime.in_play_mode() || escape_pressed {
            self.transform_tool.cancel();
        }
        if blocked || asset_dialog || self.runtime.in_play_mode() || escape_pressed {
            self.transform_tool.cancel_surface();
        }
        if scrub_interrupted || (self.runtime.in_play_mode() && !self.edit_scene_during_play) {
            if let Some(scrub) = self.inspector_scrub.take() {
                self.rebuild_draft();
                self.inspector_scrub_release = viewport_transform::PointerRelease::Pending;
                self.submit_live_transforms(scrub.originals().iter().cloned());
            }
        }
        self.check_value_preview(scrub_interrupted || self.runtime.in_play_mode());
        if self.runtime.in_play_mode() {
            self.collider_tool.exit();
        } else if interrupted {
            self.collider_tool.cancel();
        }
        let transform_active = self.viewport_edit_active();
        // A Game view in its own window takes its input, focus and cursor
        // grab there, in that window's pass.
        let game_window = self.game_in_own_window(&ctx);
        if !game_window {
            self.runtime.set_input_window(&ctx, false);
        }
        if blocked
            || asset_dialog
            || self.project_settings.is_some()
            || ctx.input(|input| {
                !game_window
                    && (!input.focused
                        || input
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::WindowFocused(false))))
                    || input.key_pressed(egui::Key::Escape)
            })
        {
            self.runtime.cancel_native_hud_activation();
        }
        if !game_window {
            self.runtime.input_begin(
                &ctx,
                blocked || asset_dialog || self.project_settings.is_some(),
            );
        }
        if !blocked && !asset_dialog && self.active_console() {
            self.console.search_shortcut(&ctx);
        }
        if !blocked && !asset_dialog {
            self.frame_debugger.handle_keys(&ctx);
        }
        let shortcuts_blocked = blocked
            || asset_dialog
            || self.project_settings.is_some()
            || transform_active
            || self.runtime.input_owned()
            || self.palette.is_some();
        self.note_edit_target(&ctx, None);
        let object_clipboard = self.object_clipboard_shortcuts(&ctx, shortcuts_blocked);
        let asset_keys = self.asset_keys(&ctx);
        let panel_history = self.focused_panel_history(&ctx, shortcuts_blocked);
        if let Some(action) = panel_history.or_else(|| {
            self.workspace.component_shortcuts(
                &ctx,
                shortcuts_blocked,
                object_clipboard,
                asset_keys,
            )
        }) {
            self.use_view_under_pointer();
            self.command_from_ui(&ctx, action);
        }
        self.editor_script_shortcuts(&ctx, shortcuts_blocked);
        #[cfg(any(target_os = "linux", windows))]
        self.start_queued_creation_dialog(blocked || transform_active);
        self.menu_bar(ui, blocked, transform_active);
        self.main_toolbar(ui, blocked, transform_active, ai);
        #[cfg(target_os = "linux")]
        if let Some((asset_id, expected_hash, line)) = self.runtime.open_project_error.take() {
            self.open_project_error_source(asset_id, expected_hash, line);
        }
        let status_rect = Self::reserve_status_bar(ui);
        self.workspace.settings_ui(&ctx);
        if let Some(mut palette) = self.palette.take() {
            let tools = self.editor_script_names(&ctx);
            let tool_shortcuts = self.editor_scripts.tool_shortcuts();
            let tools_enabled = !blocked && self.editor_scripts_runnable();
            let (run, keep_open) = palette.show(
                &ctx,
                &self.workspace,
                palette::Tools {
                    names: &tools,
                    shortcuts: &tool_shortcuts,
                },
                tools_enabled,
                |action| {
                    #[cfg(any(target_os = "linux", windows))]
                    if action == Action::ToggleAgent {
                        return true;
                    }
                    #[cfg(any(target_os = "linux", windows))]
                    if matches!(action, Action::AttachAssetToAgent | Action::FindUses) {
                        return true;
                    }
                    matches!(
                        action,
                        Action::New
                            | Action::Open
                            | Action::OpenBeside
                            | Action::Save
                            | Action::SaveAllScenes
                            | Action::SaveAs
                            | Action::RecoveryCheckpoints
                            | Action::ReloadEditorScripts
                            | Action::SelectTool
                            | Action::Move
                            | Action::Rotate
                            | Action::Scale
                            | Action::Undo
                            | Action::Redo
                            | Action::CreateEmpty
                            | Action::CreateCanvas
                            | Action::CreateWorldCanvas
                            | Action::CreateUiText
                            | Action::CreateUiImage
                            | Action::CreateUiButton
                            | Action::CreateUiSlider
                            | Action::CreateUiToggle
                            | Action::CreateUiInputField
                            | Action::CreateUiDropdown
                            | Action::CreateOnScreenStick
                            | Action::CreateOnScreenButton
                            | Action::CreateCube
                            | Action::CreateSphere
                            | Action::CreateCapsule
                            | Action::CreateTriangularPrism
                            | Action::CreateCylinder
                            | Action::CreatePlane
                            | Action::CreateSprite
                            | Action::CreateWater
                            | Action::CreateDecal
                            | Action::CreateRoad
                            | Action::CreatePhysicsSprite
                            | Action::Create2dCamera
                            | Action::CreateTilemap
                            | Action::CreateLight2d
                            | Action::CreateLight
                            | Action::CreateDirectionalLight
                            | Action::CreateSpotLight
                            | Action::CreateAreaLight
                            | Action::GroupSelection
                            | Action::NewFolder
                            | Action::FolderFromSelection
                            | Action::PlaceSelectionOnGround
                            | Action::SaveAsPrefab
                            | Action::CreateRagdoll
                            | Action::CreatePieces
                            | Action::SnapSelectionToSurface
                            | Action::SnapVertexToVertex
                            | Action::SculptTerrain
                            | Action::ShapeTerrain
                            | Action::TerrainSettings
                            | Action::CreateFoliage
                            | Action::PaintFoliage
                            | Action::PaintTiles
                            | Action::EraseTiles
                            | Action::Duplicate
                            | Action::Rename
                            | Action::Delete
                            | Action::Frame
                            | Action::SetGameCameraFromView
                            | Action::IsolateSelection
                            | Action::ExitIsolation
                            | Action::ExpandAll
                            | Action::CollapseAll
                            | Action::MoveToView
                            | Action::AlignWithView
                            | Action::SaveView
                            | Action::GoToView1
                            | Action::GoToView2
                            | Action::GoToView3
                            | Action::GoToView4
                            | Action::Measure
                            | Action::FindObjects
                            | Action::FindContent
                            | Action::FindProperties
                            | Action::ToggleScene
                            | Action::ToggleGame
                            | Action::SplitSceneAndGame
                            | Action::AddSceneView
                            | Action::FourViews
                            | Action::MaximizePanel
                            | Action::PopOutPanel
                            | Action::SaveLayoutAs
                            | Action::ToggleAssets
                            | Action::ToggleConsole
                            | Action::ToggleProfiler
                            | Action::ToggleTimeline
                            | Action::ToggleScriptPanels
                            | Action::ToggleAudioMixer
                            | Action::ToggleAnimator
                            | Action::ToggleBehaviorTree
                            | Action::ToggleVersionControl
                            | Action::Tutorials
                            | Action::ToggleFrameDebugger
                            | Action::ToggleUndoHistory
                            | Action::Preferences
                            | Action::KeyboardShortcuts
                            | Action::MusicComposer
                            | Action::RenderSequence
                            | Action::ProjectSettings
                            | Action::InputActions
                            | Action::AuthoringGuides
                            | Action::ClearPlaySaveData
                            | Action::PlayChecks
                            | Action::RunAllPlayChecks
                            | Action::ScriptDebugger
                            | Action::DebugContinue
                            | Action::DebugStep
                            | Action::DebugStepInto
                            | Action::DebugStepOut
                            | Action::DebugStop
                            | Action::Play
                            | Action::Simulate
                            | Action::Pause
                            | Action::Step
                            | Action::PlayFromSceneView
                            | Action::ApplyPlayValues
                            | Action::MuteGameAudio
                            | Action::ShadingLit
                            | Action::ShadingUnlit
                            | Action::ShadingWireframe
                            | Action::ShadingNormals
                            | Action::ShadingRoughness
                            | Action::ShadingMetallic
                            | Action::ShadingAlbedo
                            | Action::ShadingAo
                            | Action::ShadingDepth
                            | Action::ShadingClusters
                            | Action::ShadingCascades
                            | Action::ShadingCycle
                    ) || cfg!(any(target_os = "linux", windows))
                        && matches!(action, Action::RefreshAssets | Action::ImportAsset)
                        || cfg!(target_os = "linux")
                            && matches!(action, Action::ExportPackage | Action::ImportPackage)
                        || cfg!(any(target_os = "linux", windows))
                            && matches!(
                                action,
                                Action::Export
                                    | Action::BuildAndRun
                                    | Action::BakeLightProbes
                                    | Action::BakeLighting
                                    | Action::CreateTerrain
                                    | Action::FlattenAlongPath
                            )
                },
                |action| {
                    #[cfg(any(target_os = "linux", windows))]
                    if action == Action::ImportAsset {
                        return !blocked && !transform_active && self.can_pick_asset_files();
                    }
                    #[cfg(any(target_os = "linux", windows))]
                    if action == Action::FindUses {
                        return !blocked
                            && !asset_dialog
                            && !transform_active
                            && self.project_settings.is_none()
                            && self.selected_uses_asset().is_some();
                    }
                    #[cfg(any(target_os = "linux", windows))]
                    if action == Action::AttachAssetToAgent {
                        return !blocked
                            && !asset_dialog
                            && !transform_active
                            && self.project_settings.is_none()
                            && self.can_attach_selected_asset_to_agent();
                    }
                    if let Some(enabled) = self.asset_edit_enabled(action) {
                        return !blocked && enabled;
                    }
                    !blocked
                        && self.prefab_stage_allows(action)
                        && (!matches!(
                            action,
                            Action::SnapSelectionToSurface | Action::SnapVertexToVertex
                        ) || self.can_snap_to_surface())
                        && (action != Action::SculptTerrain || self.sculpt_terrain_available())
                        && (!matches!(action, Action::ShapeTerrain | Action::TerrainSettings)
                            || self.shape_terrain_available())
                        && (action != Action::CreateFoliage || self.can_create_foliage())
                        && (action != Action::PaintFoliage || self.can_paint_foliage())
                        && (!matches!(action, Action::PaintTiles | Action::EraseTiles)
                            || self.can_paint_tiles())
                        && (action != Action::Rename
                            || self.selected_index.is_some()
                            || self.folder().is_some())
                        && (action != Action::IsolateSelection || self.isolate_refusal().is_none())
                        && (action != Action::ExitIsolation || self.isolating())
                        && (!matches!(action, Action::MoveToView | Action::AlignWithView)
                            || self.view_move_refusal(action).is_none())
                        && (action != Action::SaveView || self.save_view_refusal().is_none())
                        && (!matches!(
                            action,
                            Action::GoToView1
                                | Action::GoToView2
                                | Action::GoToView3
                                | Action::GoToView4
                        ) || self.views_refusal().is_none()
                            && self.scene_view.views.len() > go_to_view_index(action))
                        && (action != Action::ApplyPlayValues
                            || self.apply_play_values_refusal().is_none())
                        && (action != Action::PlayFromSceneView
                            || self.play_from_view_refusal().is_none())
                        && (action != Action::CreateRagdoll || self.ragdoll_root().is_some())
                        && (action != Action::CreatePieces || self.pieces_target().is_some())
                        && (action != Action::FlattenAlongPath || self.flatten_target().is_some())
                        && (action != Action::SaveAsPrefab
                            || self.can_save_as_prefab(false) && self.selected_index.is_some())
                        && (action != Action::ClearPlaySaveData || self.can_clear_play_save_data())
                        && (!matches!(
                            action,
                            Action::GroupSelection
                                | Action::FolderFromSelection
                                | Action::PlaceSelectionOnGround
                                | Action::Duplicate
                                | Action::Delete
                                | Action::Frame
                        ) || !self.selection.is_empty()
                            || action == Action::Delete && self.folder().is_some())
                },
            );
            if keep_open {
                self.palette = Some(palette);
            }
            match run {
                Some(palette::Run::Action(action)) => self.command_from_ui(&ctx, action),
                Some(palette::Run::Tool(index)) => self.choose_editor_script(index, &ctx),
                None => {}
            }
        }
        let env = component_dock::PaneEnv {
            blocked,
            transform_active,
            popup_was_open,
            build_open: build_open || build_report_open,
            asset_dialog,
            escape_pressed,
        };
        #[cfg(any(target_os = "linux", windows))]
        self.asset_context_frame(&ctx, blocked || transform_active);
        if let (None, None, Some(trigger), None) = (
            &self.sound_cue,
            &self.script_property,
            self.manual_property_menu_focus,
            ctx.memory(egui::Memory::top_modal_layer),
        ) {
            self.manual_property_menu_focus = None;
            ctx.memory_mut(|memory| memory.request_focus(trigger));
        }
        self.hold_asset_drop_released_outside(&ctx);
        #[cfg_attr(not(any(unix, windows)), allow(unused_mut))]
        let mut viewport = self.dock_ui(ui, env, draw_viewport, ai);
        self.popped_panes_ui(&ctx, env, draw_viewport, ai);
        // A view drawn in its own window is captured from there.
        for (docked, popped) in viewport
            .iter_mut()
            .zip(std::mem::take(&mut self.painted_viewports))
        {
            if popped.is_some() {
                *docked = popped;
            }
        }
        if let Some(selection) = self.selection_after_property.take() {
            self.apply_panel_selection(&ctx, selection);
        }
        self.status_bar(ui, status_rect);
        #[cfg(any(target_os = "linux", windows))]
        {
            let draft_dirty = self.inspector_scrub.is_some() || self.value_preview.is_some();
            // Before the dialog, so the key that submits it answers nothing.
            self.show_build_scripts_question(&ctx);
            self.build.show(
                &ctx,
                &self.session,
                self.assets.as_ref(),
                draft_dirty,
                self.assets_loading(),
            );
            if !self.close_pending {
                if let Some(error) = self.build.show_report(&ctx) {
                    self.error = Some(error);
                }
            }
            self.show_build_save_prompt(&ctx);
        }
        self.component_play_checks_ui(&ctx);
        self.show_project_settings(&ctx);
        self.show_material_draft(&ctx);
        self.show_visual_script(&ctx);
        self.show_music_composer(&ctx);
        self.show_sound_cue(&ctx);
        self.show_script_property(&ctx);
        self.show_editor_script_dialog(&ctx);
        self.show_project_scripts_question(&ctx);
        // Wait for egui to release the modal layer before restoring Inspector focus.
        if self.manual_property_menu_focus.is_some()
            && self.sound_cue.is_none()
            && self.script_property.is_none()
        {
            ctx.request_repaint();
        }
        self.show_sensor_binding(&ctx);
        self.update_sound_audition();
        self.show_game_hud(&ctx);
        if std::mem::take(&mut self.about_requested) {
            crate::branding::open_about(&ctx);
        }
        crate::branding::show_about(&ctx);
        if let Some(url) = self.url_request.take() {
            if crate::platform::shell::open_url(&url).is_err() {
                self.error = Some(Text::DocumentationOpenFailed.plain().into());
            }
        }
        self.show_display_draft(&ctx);
        self.show_camera_draft(&ctx);
        self.show_light_aim(&ctx);
        self.show_collider_fit(&ctx);
        self.show_unpack_prefab(&ctx);
        self.show_prefab_change(&ctx);
        self.show_create_pieces(&ctx);
        self.show_rig2d(&ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.show_terrain_shape(&ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.show_terrain_settings(&ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.show_render_sequence(&ctx);
        self.show_apply_all_overrides(&ctx);
        self.show_lua_completion(&ctx);
        self.open_requested_prefab_stage(&ctx);
        self.create_requested_prefab_variant();
        self.show_prefab_stage_exit(&ctx);
        self.asset_use_reveal = None;
        self.show_asset_uses(&ctx);
        #[cfg(any(target_os = "linux", windows))]
        self.show_project_uses(&ctx);
        if let Some(document) = self.confirm_project_switch(&ctx) {
            return Some(document);
        }
        if let Some(document) = self.show_new_scene(&ctx) {
            return Some(document);
        }
        self.version_control_dialogs(&ctx);
        if self.version_control_reopens() {
            let path = self.path.clone();
            if let Some(document) = self.open_document(&path, false) {
                #[cfg(any(unix, windows))]
                {
                    self.finish_capture_frame(&ctx, [None, None]);
                    self.revoke_ai_connection = true;
                }
                return Some(document);
            }
        }
        self.show_save_layout(&ctx, escape_pressed);
        self.show_view_dialog(&ctx, escape_pressed);
        #[cfg(any(target_os = "linux", windows))]
        if self
            .scene_picker
            .as_ref()
            .is_some_and(|picker| !picker.source_current(self))
        {
            self.scene_picker = None;
            self.error = Some(Text::ProjectUsesChanged.plain().into());
        }
        if let Some(mut picker) = self.scene_picker.take() {
            picker.version_control = self.version_control.status().cloned();
            let dirty = self.any_unsaved_scene();
            picker.beside = self
                .open_scenes
                .others
                .iter()
                .map(|scene| scene.file().to_owned())
                .collect();
            picker.unsaved = if picker.beside.is_empty() {
                Vec::new()
            } else {
                self.unsaved_scenes()
            };
            match picker.show(&ctx, dirty) {
                Some(SceneChoice::Browse) => {
                    #[cfg(any(unix, windows))]
                    {
                        self.revoke_ai_connection = true;
                    }
                    self.open_path = Some(String::new());
                    self.open_focused = false;
                    self.error = None;
                }
                Some(SceneChoice::Choose(pin, scene_id)) => {
                    self.start_target = Some((pin, scene_id));
                    self.error = None;
                }
                Some(SceneChoice::Cancel) => {}
                Some(SceneChoice::Activate(file)) => {
                    let number = self.open_scenes.number_of(&self.path.with_file_name(file));
                    if let Some(number) = number {
                        self.error = self.activate_scene(number, None).err();
                    }
                }
                Some(SceneChoice::Beside(pin, document)) => {
                    let opened = pin
                        .check_source(Some(self))
                        .and_then(|()| pin.verify())
                        .and_then(|_| self.show_opened_beside(*document));
                    match opened {
                        Ok(()) => self.error = None,
                        Err(error) => {
                            picker.problem(error);
                            self.scene_picker = Some(picker);
                        }
                    }
                }
                Some(SceneChoice::Open(mut pin, document, save)) => {
                    match pin.check_source(Some(self)).and_then(|()| pin.verify()) {
                        Ok(path) => {
                            if !save || self.save_open_scenes() {
                                if save {
                                    pin.saved_source();
                                }
                                if !save || path != self.path {
                                    #[cfg(any(unix, windows))]
                                    {
                                        self.finish_capture_frame(&ctx, [None, None]);
                                        self.revoke_ai_connection = true;
                                    }
                                    return Some(OpenedScene::Picked(pin, document));
                                }
                            } else if let Some(error) = &self.error {
                                picker.problem(error.clone());
                                self.scene_picker = Some(picker);
                            }
                        }
                        Err(error) => {
                            picker.problem(error);
                            self.scene_picker = Some(picker);
                        }
                    }
                }
                None => {
                    self.scene_picker = Some(picker);
                }
            }
        }
        if let Some(mut path) = self.open_path.take() {
            let mut cancel = false;
            let mut opened = None;
            let mut activate = None;
            egui::Modal::new(egui::Id::unique("component_open"))
                .frame(editor_theme::dialog_frame(&ctx))
                .show(&ctx, |ui| {
                    ui.set_width((ctx.content_rect().width() - 2.0 * SPACE_XL).clamp(260.0, 480.0));
                    kit::dialog_heading(ui, Text::ComponentOpenScene.plain());
                    let label = ui.label(Text::ComponentSceneFile.plain());
                    let edit = ui
                        .add(egui::TextEdit::singleline(&mut path).desired_width(f32::INFINITY))
                        .labelled_by(label.id);
                    if !self.open_focused {
                        edit.request_focus();
                        self.open_focused = true;
                    }
                    let mut error = self.error.take().unwrap_or_default();
                    self.browser.show(
                        ui,
                        &mut path,
                        &mut error,
                        project_picker::BrowseKind::OpenScene,
                    );
                    self.error = (!error.is_empty()).then_some(error);
                    let target = std::path::Path::new(path.trim());
                    let beside = self.open_scenes.number_of(target);
                    let dirty = beside.is_none() && self.any_unsaved_scene();
                    if dirty {
                        ui.label(Text::ComponentUnsaved.plain());
                        if !self.open_scenes.is_empty() {
                            for file in self.unsaved_scenes() {
                                ui.label(file);
                            }
                        }
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(editor_theme::colors(ui).error, error);
                    }
                    cancel = ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    });
                    let submit = (edit.has_focus() || edit.lost_focus())
                        && ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        });
                    let ready = !target.as_os_str().is_empty();
                    let primary = if dirty {
                        Text::ComponentSaveOpen
                    } else {
                        Text::ComponentOpen
                    }
                    .plain();
                    let discard = Text::ComponentDiscardOpen.plain();
                    let cancel_label = Text::ComponentCancel.plain();
                    let actions = [discard, cancel_label, primary];
                    let action = kit::dialog_footer(ui, &actions[usize::from(!dirty)..], |ui| {
                        let discard = dirty
                            && ui
                                .add_enabled_ui(ready, |ui| kit::button(ui, discard))
                                .inner
                                .clicked();
                        cancel |= kit::button(ui, cancel_label).clicked();
                        let open = ui
                            .add_enabled_ui(ready, |ui| kit::primary_button(ui, primary))
                            .inner
                            .clicked();
                        if open || ready && submit {
                            Some(dirty)
                        } else if discard {
                            Some(false)
                        } else {
                            None
                        }
                    });
                    if let Some(save) = action.filter(|_| !cancel) {
                        if beside.is_some() {
                            activate = beside;
                            return;
                        }
                        opened = self.open_document(target, save);
                        if self.error.is_some() {
                            ctx.request_repaint();
                        }
                    }
                });
            if !cancel && opened.is_none() && activate.is_none() {
                self.open_path = Some(path);
            } else {
                self.browser = Default::default();
                self.error = None;
            }
            if let Some(number) = activate {
                self.error = self.activate_scene(number, None).err();
            }
            #[cfg(any(unix, windows))]
            self.finish_capture_frame(&ctx, [None, None]);
            return opened;
        }
        if self.clear_play_save_data_pending {
            self.show_clear_play_save_data(&ctx);
        }
        if self.close_pending {
            let modal = egui::Modal::new(egui::Id::unique("component_close"))
                .frame(editor_theme::dialog_frame(&ctx))
                .show(&ctx, |ui| {
                    ui.set_width((ctx.content_rect().width() - 2.0 * SPACE_XL).clamp(260.0, 400.0));
                    kit::dialog_heading(ui, Text::ComponentUnsaved.plain());
                    self.unsaved_scenes_ui(ui);
                    let discard = Text::ComponentDiscardClose.plain();
                    let cancel = Text::ComponentCancel.plain();
                    let save = Text::ComponentSaveClose.plain();
                    kit::dialog_footer(ui, &[discard, cancel, save], |ui| {
                        let discard = kit::button(ui, discard).clicked();
                        let cancel = kit::button(ui, cancel).clicked();
                        let save = kit::primary_button(ui, save);
                        if !std::mem::replace(&mut self.close_prompt_focused, true) {
                            save.request_focus();
                            ctx.request_repaint();
                        }
                        (discard, cancel, save.clicked())
                    })
                });
            let (discard, cancel, save) = modal.inner;
            if cancel
                || modal.is_top_modal
                    && !modal.any_popup_open
                    && ctx.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    })
            {
                self.close_pending = false;
                self.close_prompt_focused = false;
                self.close_to_hub = false;
            } else if discard || save && self.save_open_scenes() {
                self.close_pending = false;
                self.close_prompt_focused = false;
                self.approve_exit();
            }
        }
        self.close_beside_ui(&ctx);
        self.scene_move_ui(&ctx);
        let route_clipboard_keys = ctx.input(|input| input.focused)
            && !shortcuts_blocked
            && !egui::Popup::is_any_open(&ctx)
            && (self.workspace.capturing_shortcut()
                || self.object_clipboard_shortcuts(
                    &ctx,
                    self.project_switch.is_some()
                        || self.close_pending
                        || self.scene_picker.is_some()
                        || self.new_scene.is_some()
                        || self.save_layout_open()
                        || self.view_dialog_open()
                        || self.project_settings.is_some()
                        || self.palette.is_some()
                        || self.runtime.input_owned(),
                ));
        rot_app::rot_set_clipboard_key_routing(&ctx, route_clipboard_keys);
        #[cfg(any(unix, windows))]
        {
            self.finish_capture_frame(&ctx, viewport);
            if draw_viewport {
                self.finish_offscreen_game_capture(ui);
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = viewport;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};

    #[test]
    fn dirty_exit_keyboard_saves_retries_and_cancels() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let original =
            ComponentScene::from_legacy(&Session::new(Scene::empty("exit")).unwrap()).unwrap();
        original.save_new(&path).unwrap();
        let original_bytes = std::fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateCube);
        assert!(editor.session.is_dirty());

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let frame = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(editor.show_workspace(ui, false).is_none());
                },
            )
            .textures_delta
            .clear();
        };
        let key = |key, modifiers| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect()
        };
        let none = egui::Modifiers::NONE;

        editor.command(Action::NewProject);
        frame(&mut editor, vec![]);
        frame(&mut editor, key(egui::Key::Tab, egui::Modifiers::SHIFT));
        frame(&mut editor, vec![]);
        frame(&mut editor, key(egui::Key::Enter, none));
        assert!(!editor.close_pending && !editor.close_to_hub);
        assert!(!editor.close_approved && !editor.take_hub_request());
        assert!(editor.session.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), original_bytes);

        std::fs::write(&path, b"External changes").unwrap();
        editor.command(Action::Quit);
        frame(&mut editor, vec![]);
        frame(&mut editor, key(egui::Key::Enter, none));
        assert!(editor.error.is_some(), "Enter tried to save");
        assert!(editor.close_pending && !editor.close_approved);
        assert_eq!(std::fs::read(&path).unwrap(), b"External changes");
        frame(&mut editor, key(egui::Key::Escape, none));
        assert!(!editor.close_pending && !editor.close_approved);
        assert!(editor.session.is_dirty());

        std::fs::write(&path, original_bytes).unwrap();
        editor.command(Action::Quit);
        frame(&mut editor, vec![]);
        frame(&mut editor, key(egui::Key::Enter, none));
        assert!(!editor.close_pending && editor.close_approved);
        assert!(!editor.session.is_dirty());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene().objects.len(),
            1
        );
    }

    #[test]
    fn clear_play_save_data_command_preserves_game_saves_and_other_project_files() {
        use rot_support::save_data::{SaveMap, SaveStore};

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let project = editor
            .startup_project
            .as_ref()
            .unwrap()
            .play_save_store()
            .unwrap();
        let game = SaveStore::for_game(&root.join("data"), "Saved game").unwrap();
        let save = [("score".into(), serde_json::json!(7))]
            .into_iter()
            .collect::<SaveMap>();
        project
            .write("default", &Default::default(), &save)
            .unwrap();
        game.write("default", &Default::default(), &save).unwrap();
        let outside_cache = root.join(".rot-cache/kept");
        std::fs::write(&outside_cache, "another cache file").unwrap();

        assert_eq!(editor.command(Action::ClearPlaySaveData), Handled::Done);
        assert!(editor.clear_play_save_data_pending);
        assert_eq!(project.load("default").unwrap().data, save);
        editor.clear_play_save_data().unwrap();
        assert!(project.slots().unwrap().is_empty());
        assert_eq!(game.load("default").unwrap().data, save);
        assert!(outside_cache.is_file() && path.is_file());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn duplicate_shares_selection_and_undo_between_editor_and_mcp() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let root = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(root.clone());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor.select(Some(root.clone()));
        editor.inspector_scrub =
            editor.begin_inspector_scrub(vec![editor.selected_index.unwrap_or(0)]);
        assert!(editor.inspector_scrub.is_some());
        editor.command(Action::Duplicate);
        assert_eq!(editor.session.scene(), &scene);
        let command = |editor: &mut ComponentWorkspace, revision: &str| {
            editor.ai_command("s", "scene_duplicate", &serde_json::json!({
                "expected_session_token":"s","expected_revision":revision,"object_ids":[root,child],
            }))
        };
        assert_eq!(command(&mut editor, "0")["error"]["code"], "drafts_pending");
        editor.rebuild_draft(); // End the owned Inspector interaction.
        editor.command(Action::Duplicate);
        let copied_root = editor.selection.iter().next().unwrap().clone();
        assert_ne!(copied_root, root);
        assert_eq!(command(&mut editor, "0")["error"]["code"], "stale_revision");
        let undo = editor.ai_command(
            "s",
            "scene_undo",
            &serde_json::json!({
                "expected_session_token":"s","expected_revision":"1",
            }),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene(), &scene);
        let reply = command(&mut editor, "2");
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            reply["result"]["root_ids"],
            serde_json::json!([copied_root])
        );
        assert_eq!(reply["result"]["object_count"], 2);
        assert_eq!(editor.selection, HashSet::from([copied_root]));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    /// Save as Prefab was only in the Hierarchy context menu; the dry run
    /// looked for it in the Object menu and in the command palette.
    #[test]
    fn save_as_prefab_is_a_registered_command_with_the_context_menu_undo() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let object = scene.objects[0].id.clone();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        let action = Action::ALL
            .into_iter()
            .find(|action| action.label() == Text::SaveAsPrefab.plain())
            .expect("Save as Prefab is not a registered command");
        assert!(crate::scene_editor::palette::matches("save as prefab").contains(&action));
        editor.select(None);
        editor.command(action);
        assert!(
            editor.session.scene().prefabs.is_empty(),
            "nothing selected"
        );
        editor.select(Some(object.clone()));
        editor.command(action);
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::SaveAsPrefab.plain())
        );
        assert_eq!(editor.session.scene().prefabs.len(), 1);
        editor.command(Action::Undo);
        assert!(editor.session.scene().prefabs.is_empty());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn group_selection_shares_editor_and_mcp_guards_and_history() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let member = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(member.clone());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor.select(Some(member.clone()));
        let mut args = serde_json::json!({
            "expected_session_token":"scene","expected_revision":"0",
            "object_id":"assembly","name":"Assembly","member_ids":[member],
        });

        editor.set_view_flag(Flag::Locked, true, vec![child.clone()]);
        editor.command(Action::GroupSelection);
        assert_eq!(
            editor.error.as_deref(),
            Some(Text::GroupSelectionLocked.plain())
        );
        assert_eq!(
            editor.ai_command("scene", "scene_group_create", &args)["error"]["code"],
            "objects_locked"
        );
        editor.set_view_flag(Flag::Locked, false, vec![child]);
        args["expected_revision"] = "1".into();
        assert_eq!(
            editor.ai_command("scene", "scene_group_create", &args)["error"]["code"],
            "stale_revision"
        );
        assert_eq!(editor.session.scene(), &scene);
        assert!(matches!(editor.session.undo(0), Err(SceneError::NoUndo)));

        args["expected_revision"] = "0".into();
        let grouped = editor.ai_command("scene", "scene_group_create", &args);
        assert_eq!(grouped["result"]["revision"], "1", "{grouped}");
        assert_eq!(editor.selection_anchor.as_deref(), Some("assembly"));
        let expected = editor.session.scene().clone();
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &expected);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(path).unwrap().scene(), &expected);
        editor.command(Action::Undo);
        editor.select(Some(member));
        let modifiers = egui::Modifiers::CTRL;
        run_workspace_frame_with_modifiers(
            &egui::Context::default(),
            &mut editor,
            &mut 0.0,
            modifiers,
            vec![egui::Event::Key {
                key: egui::Key::G,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
        );
        assert_eq!(editor.session.scene().objects[0].name, "Group");
        assert_eq!(
            editor.session.history_label(true),
            Some(Text::LabelGroupSelection.plain())
        );
        args = serde_json::json!({"expected_session_token":"scene","expected_revision":"5"});
        assert_eq!(
            editor.ai_command("scene", "scene_undo", &args)["result"]["revision"],
            "6"
        );
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn preferences_command_opens_general_page_and_closes_on_escape() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.workspace.settings_open = false;

        editor.command(Action::Preferences);
        assert!(editor.workspace.settings_open);
        assert_eq!(editor.workspace.settings_page, SettingsPage::General);

        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.show_workspace(ui, false);
        });
        output.textures_delta.clear();
        assert!(editor.workspace.settings_open);

        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        assert!(!editor.workspace.settings_open);
    }

    #[test]
    #[ignore = "explicit release benchmark; runs editor panels without a window or 3D rendering"]
    fn benchmark_component_hierarchy() {
        use std::time::Instant;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("5000.scene.json");
        let scene = rot_render::benchmark::scene(5_000).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let context = egui::Context::default();
        let mut samples = Vec::with_capacity(120);
        for workload in ["selected object", "range selection", "t:mesh search"] {
            samples.clear();
            if workload == "t:mesh search" {
                editor.hierarchy_search.query = "t:mesh".into();
            }
            for frame in 0..130 {
                let start = Instant::now();
                if workload == "range selection" {
                    editor.select_row(0, egui::Modifiers::NONE);
                    editor.select_row(4_999, egui::Modifiers::SHIFT);
                    assert_eq!(editor.selection.len(), 5_000);
                }
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1920.0, 1080.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        editor.show_workspace(ui, false);
                    },
                );
                std::hint::black_box(context.tessellate(output.shapes, output.pixels_per_point));
                output.textures_delta.clear();
                if frame >= 10 {
                    samples.push(start.elapsed().as_secs_f64() * 1_000.0);
                }
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "5000 objects · {workload} · editor panels through tessellation · p50 {:.3} ms · p95 {:.3} ms · n={}",
                samples[60],
                samples[113],
                samples.len()
            );
        }
        assert_eq!(editor.hierarchy_search.results.len(), 5_000);
        editor.hierarchy_search.query.clear();

        let mut time = 0.0;
        let run = |editor: &mut ComponentWorkspace, time: &mut f64, events| {
            *time += 1.0 / 60.0;
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1920.0, 1080.0),
                    )),
                    time: Some(*time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            )
        };
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let ready = run(&mut editor, &mut time, vec![]);
        let origin = find_inspector_axis(&ready.shapes, "Position", 0);
        let original = editor.session.scene().objects[4_999].transform.translation[0];
        let revision = editor.session.revision();
        run(
            &mut editor,
            &mut time,
            vec![egui::Event::PointerMoved(origin), pointer(origin, true)],
        );
        samples.clear();
        for frame in 1..=130 {
            let start = Instant::now();
            let pos = origin + egui::vec2(frame as f32, 0.0);
            let output = run(&mut editor, &mut time, vec![egui::Event::PointerMoved(pos)]);
            std::hint::black_box(context.tessellate(output.shapes, output.pixels_per_point));
            if frame > 10 {
                samples.push(start.elapsed().as_secs_f64() * 1_000.0);
            }
        }
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(editor.session.revision(), revision);
        run(
            &mut editor,
            &mut time,
            vec![pointer(origin + egui::vec2(130.0, 0.0), false)],
        );
        run(&mut editor, &mut time, vec![]);
        assert_eq!(editor.session.revision(), revision + 1);
        let changed = editor.session.scene().objects[4_999].transform.translation[0];
        assert!(
            (changed - original - 1.3).abs() < 0.1,
            "{changed} vs {original}"
        );
        samples.sort_by(f64::total_cmp);
        println!(
            "5000 objects · active Position X scrub · editor panels through tessellation · p50 {:.3} ms · p95 {:.3} ms · n={}",
            samples[60],
            samples[113],
            samples.len()
        );
    }

    #[test]
    fn switching_documents_preserves_edits_until_save_or_discard() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.json");
        let destination = directory.path().join("destination.json");
        let mut legacy = Session::new(Scene::demo()).unwrap();
        legacy.save(&destination).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&source)
            .unwrap();
        let original = std::fs::read(&source).unwrap();
        let mut editor =
            ComponentWorkspace::new(source.clone(), ComponentSession::open(&source).unwrap());

        editor.inspector_scrub = editor.begin_inspector_scrub(vec![0]);
        assert!(editor.open_document(&destination, true).is_none());
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(std::fs::read(&source).unwrap(), original);

        let missing = directory.path().join("missing.json");
        assert!(editor.open_document(&missing, false).is_none());
        assert!(editor.inspector_scrub.is_some());
        assert!(matches!(
            editor.open_document(&destination, false),
            Some(OpenedScene::Components(_, ref opened)) if opened.scene() == &ComponentScene::from_legacy(&legacy).unwrap()
        ));
        assert!(ComponentSession::open(&destination).is_ok());
        assert_eq!(std::fs::read(&source).unwrap(), original);

        editor.rebuild_draft();
        editor.draft.as_mut().unwrap().name = "Changed".into();
        assert!(editor.apply());
        let Some(OpenedScene::Components(_, reopened)) = editor.open_document(&source, true) else {
            panic!("v23 document");
        };
        assert_eq!(reopened.scene().objects[0].name, "Changed");
        assert!(!reopened.is_dirty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn asset_inspect_reports_first_import_failure_retained_model_and_recovery() {
        use rot_assets::fixtures::{animated_glb, AnimatedFixture};
        use serde_json::{json, Value};

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("imports")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let assets = root.join("Assets");
        std::fs::create_dir(&assets).unwrap();
        let model = animated_glb(AnimatedFixture {
            material_fallbacks: true,
            ..Default::default()
        });
        let accepted = assets.join("Accepted.glb");
        let fresh = assets.join("Fresh.glb");
        let unavailable = assets.join("Unavailable.obj");
        std::fs::write(&accepted, &model).unwrap();
        std::fs::write(&fresh, b"bad GLB").unwrap();
        std::fs::write(&unavailable, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        store
            .import("unavailable", "Assets/Unavailable.obj")
            .unwrap();
        drop(store);
        std::fs::remove_dir_all(root.join(".rot-cache")).unwrap();
        std::fs::remove_file(&unavailable).unwrap();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let inspect = |editor: &mut ComponentWorkspace| {
            let reply = editor.ai_command("session", "asset_inspect", &json!({}));
            assert_eq!(reply["ok"], true, "{reply}");
            reply["result"].clone()
        };
        let mut update = |editor: &mut ComponentWorkspace| {
            let issues = store.reconcile_project_files(&BTreeSet::new(), || true);
            editor
                .asset_browser
                .refresh(&store, Vec::new(), &issues, &[], &[]);
            editor.meshes = store.mesh_snapshots();
            editor.textures = store.texture_snapshots();
            editor.assets = Some(store.project_snapshot());
            inspect(editor)
        };

        let initial = update(&mut editor);
        let model_id = initial["models"][0]["id"].as_str().unwrap();
        assert!(initial["models"][0]["warning_count"].as_u64().unwrap() > 0);
        assert_eq!(initial["issue_count"], 2);
        let first = &initial["issues"][0];
        assert_eq!(first["source"], "Assets/Fresh.glb");
        assert_eq!(first["status"], "invalid");
        assert_eq!(first["asset_id"], Value::Null);
        assert_eq!(first["last_good_available"], false);
        assert!(first["diagnostic"]
            .as_str()
            .is_some_and(|text| !text.is_empty()));
        let missing = &initial["issues"][1];
        assert_eq!(missing["asset_id"], "unavailable");
        assert_eq!(missing["status"], "missing");
        assert_eq!(missing["last_good_available"], false);

        editor.place_model(model_id, None, None).unwrap();
        let placed = editor.session.scene().clone();
        std::fs::write(&accepted, b"bad GLB").unwrap();
        let rejected = update(&mut editor);
        assert_eq!(rejected["asset_revision"], initial["asset_revision"]);
        assert_eq!(rejected["issues"][0]["asset_id"], model_id);
        assert_eq!(rejected["issues"][0]["last_good_available"], true);
        assert_eq!(editor.session.scene(), &placed);
        editor.place_model(model_id, None, None).unwrap();
        let both = editor.session.scene().clone();

        std::fs::write(&accepted, &model).unwrap();
        let recovered = update(&mut editor);
        assert_eq!(recovered["issue_count"], 2);
        assert_eq!(recovered["issues"][0], *first);
        assert_eq!(recovered["models"], initial["models"]);
        assert_eq!(editor.session.scene(), &both);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &both);
        editor.place_model(model_id, None, None).unwrap();
    }

    #[test]
    fn hierarchy_rename_uses_focused_row_and_keeps_selection_and_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].name = "Twin".into();
        scene.objects[1].name = "Twin".into();
        scene.objects[1].parent = Some(scene.objects[2].id.clone());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(directory.path().join("editor.json")));
        editor.select(Some(scene.objects[0].id.clone()));
        editor.hierarchy_focus = Some((1, false));

        let ctx = egui::Context::default();
        let draw = |editor: &mut ComponentWorkspace, focused, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    focused,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            );
            output.textures_delta.clear();
        };
        let frame = |editor: &mut ComponentWorkspace, events| draw(editor, true, events);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::F2)]);
        assert_eq!(
            editor.hierarchy_rename.as_ref().unwrap().id,
            scene.objects[1].id
        );
        frame(&mut editor, vec![]);
        draw(&mut editor, false, vec![egui::Event::WindowFocused(false)]);
        assert!(editor.hierarchy_rename.is_some());
        draw(&mut editor, false, vec![]);
        assert!(editor.hierarchy_rename.is_some());
        frame(&mut editor, vec![egui::Event::WindowFocused(true)]);
        frame(&mut editor, vec![egui::Event::Text("   ".into())]);
        assert_eq!(editor.hierarchy_rename.as_ref().unwrap().name, "   ");
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        assert!(editor.hierarchy_rename.as_ref().unwrap().error.is_some());
        assert_eq!(editor.session.revision(), 0);
        frame(&mut editor, vec![key(egui::Key::Escape)]);
        assert!(editor.hierarchy_rename.is_none());
        assert_eq!(editor.target_ids(None), [scene.objects[0].id.clone()]);

        let binding = editor
            .workspace
            .prefs
            .bindings
            .iter_mut()
            .find(|binding| binding.action == Action::Rename)
            .unwrap();
        binding.key = Some(egui::Key::F4);
        frame(&mut editor, vec![key(egui::Key::F2)]);
        assert!(editor.hierarchy_rename.is_none());
        frame(&mut editor, vec![key(egui::Key::F4)]);
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![egui::Event::Text("Not Committed".into())]);
        frame(&mut editor, vec![key(egui::Key::Tab)]);
        frame(&mut editor, vec![]);
        assert!(editor.hierarchy_rename.is_none());
        assert_eq!(editor.session.scene(), &scene);

        editor.hierarchy_focus = Some((1, false));
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::F4)]);
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![egui::Event::Text("Renamed Child".into())]);
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        let updated = editor.session.scene().clone();
        assert_eq!(updated.objects[0], scene.objects[0]);
        assert_eq!(updated.objects[1].id, scene.objects[1].id);
        assert_eq!(updated.objects[1].parent, scene.objects[1].parent);
        assert_eq!(updated.objects[1].name, "Renamed Child");
        assert_eq!(editor.target_ids(None), [scene.objects[0].id.clone()]);
        assert_eq!(editor.session.revision(), 1);

        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::F4)]);
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        assert_eq!(editor.session.revision(), 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene(), &updated);
    }

    #[test]
    fn hierarchy_disclosure_keeps_full_scene_and_reveals_only_target_ancestors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        for (id, parent) in [
            ("bay-a", None),
            ("bank-a", Some("bay-a")),
            ("bolt-a", Some("bank-a")),
            ("bay-b", None),
            ("bank-b", Some("bay-b")),
        ] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: "Part".into(),
                parent: parent.map(str::to_owned),
                transform: Default::default(),
                enabled: true,
                components: Vec::new(),
            });
        }
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let disk = std::fs::read(path).unwrap();
        editor.select_row(2, egui::Modifiers::NONE);
        editor.toggle_disclosure(1);
        editor.toggle_disclosure(0);
        editor.toggle_disclosure(3);
        assert_eq!(editor.target_ids(None), ["bolt-a"]);
        assert_eq!(editor.rows.len(), 5);
        assert_eq!(editor.visible_row_count(), 2);
        editor.select_row(0, egui::Modifiers::NONE);
        editor.select_row(1, egui::Modifiers::SHIFT);
        assert_eq!(editor.target_ids(None), ["bay-a", "bay-b"]);

        editor.refresh();
        assert_eq!(editor.visible_row_count(), 2);
        editor.reveal_hierarchy_ancestors(2);
        assert_eq!(editor.visible_row_of(2), Some(2));
        assert!(editor.visible_row_of(4).is_none());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(std::fs::read(&editor.path).unwrap(), disk);
    }

    #[test]
    fn hierarchy_name_frames_collapsed_descendants_without_editing_scene() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let assembly = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[0].components.clear();
        scene.objects[1].parent = Some(assembly.clone());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.view.aspect = Some(1.5);
        let expected_camera = editor.frame_objects(Some(&child), None).unwrap();
        editor.view.navigation.camera = None;
        editor.toggle_disclosure(0);
        assert!(editor.visible_row_of(1).is_none());

        editor.select(Some(child.clone()));
        editor.inspector_scrub =
            editor.begin_inspector_scrub(vec![editor.selected_index.unwrap_or(0)]);
        assert!(editor.inspector_scrub.is_some());
        editor.select_and_frame_hierarchy_name(0);
        assert_eq!(editor.target_ids(None), [child]);
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(editor.view.navigation.camera, None);

        editor.rebuild_draft();
        editor.select_and_frame_hierarchy_name(0);
        assert_eq!(editor.target_ids(None), [assembly]);
        assert_eq!(editor.view.navigation.camera, Some(expected_camera));
        assert!(editor.visible_row_of(1).is_none());
        assert!(editor.error.is_none());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert!(!editor.session.is_dirty());
        assert!(matches!(editor.session.undo(0), Err(SceneError::NoUndo)));
    }

    #[test]
    fn frame_light_rig_uses_only_projected_pivots_and_selected_visible_meshes() {
        let project = tempfile::tempdir().unwrap();
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("rig")).unwrap()).unwrap();
        let object =
            |id: &str, parent: Option<&str>, translation, enabled, components| ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.into(),
                parent: parent.map(str::to_owned),
                enabled,
                transform: Transform {
                    translation,
                    ..Default::default()
                },
                components,
            };
        let light = |id: &str, range, enabled| ComponentInstance {
            id: id.into(),
            enabled,
            kind: Component::Light {
                color: [1.; 3],
                intensity: 0.,
                kind: rot_scene::LightKind::Point {
                    range,
                    shadow: Default::default(),
                },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        };
        scene.objects = vec![
            object("rig", None, [10., 3., 0.], true, vec![]),
            object(
                "near",
                Some("rig"),
                [-3., 1., 0.],
                true,
                vec![light("near-light", 1., true)],
            ),
            object(
                "far",
                Some("rig"),
                [5., -1., 2.],
                true,
                vec![light("far-light", 600., true)],
            ),
            object(
                "hidden",
                Some("rig"),
                [100., 25., -50.],
                true,
                vec![light("hidden-light", 1., true)],
            ),
            object(
                "disabled-branch",
                Some("rig"),
                [200., 75., -50.],
                false,
                vec![],
            ),
            object(
                "disabled-leaf",
                Some("disabled-branch"),
                [200., 75., -50.],
                true,
                vec![light("branch-light", 1., true)],
            ),
            object(
                "disabled-component",
                Some("rig"),
                [500., 25., -50.],
                true,
                vec![light("disabled-light", 1., false)],
            ),
            // An unrelated component ID can equal the selected owner ID.
            object(
                "unrelated",
                None,
                [900., 0., 0.],
                true,
                vec![light("rig", 1., true)],
            ),
            object(
                "mesh",
                None,
                [10., 3., 8.],
                true,
                vec![ComponentInstance {
                    id: "mesh-draw".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                }],
            ),
            object("empty", None, [0.; 3], true, vec![]),
        ];
        let path = project.path().join("scene.json");
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.scene_view.hidden.insert("hidden".into());
        editor.refresh_view();
        editor.collapsed_objects.insert("rig".into());
        editor.refresh_disclosure();
        assert!(editor.visible_row_of(1).is_none());
        editor.view.aspect = Some(0.5);

        let top = editor
            .frame_objects(Some("near"), Some(rot_render::ViewPreset::Top))
            .unwrap();
        assert_eq!(top.target, [7., 4., 0.]);
        assert_eq!(top.distance, 3.);
        assert!(top.orthographic);
        let rig = editor.frame_objects(Some("rig"), None).unwrap();
        assert_eq!(rig.target, [11., 3., 1.]);
        assert!((rig.distance - 3. * 72_f32.sqrt()).abs() < 1e-5);
        assert_eq!(
            (rig.yaw, rig.pitch, rig.orthographic),
            (top.yaw, top.pitch, top.orthographic)
        );
        assert!(rig.matrices(0.5).is_some());

        let mut far = editor.session.scene().objects[2].clone();
        let Component::Light { kind, .. } = &mut far.components[0].kind else {
            unreachable!()
        };
        *kind = rot_scene::LightKind::Point {
            range: 0.5,
            shadow: Default::default(),
        };
        editor.session.put_object(0, far).unwrap();
        editor.refresh();
        assert_eq!(editor.frame_objects(Some("rig"), None), Ok(rig));

        editor.selection = ["rig".into(), "mesh".into()].into();
        let mixed = editor.frame_objects(None, None).unwrap();
        assert_eq!(mixed.target, [11., 3., 4.25]);
        assert!((mixed.distance - 3. * (64_f32 + 4. + 8.5 * 8.5).sqrt()).abs() < 1e-5);
        for id in ["hidden", "disabled-leaf", "disabled-component", "empty"] {
            assert!(editor.frame_objects(Some(id), None).is_err());
            assert_eq!(editor.view.navigation.camera, Some(mixed));
        }
        editor.view.aspect = Some(f32::NAN);
        assert!(editor.frame_objects(Some("rig"), None).is_err());
        assert_eq!(editor.view.navigation.camera, Some(mixed));
        assert_eq!(editor.session.revision(), 1);
        assert!(editor.collapsed_objects.contains("rig"));
    }

    #[test]
    fn native_object_commands_create_parent_and_restore_a_subtree() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());

        editor.command(Action::CreateEmpty);
        let root = editor.draft.as_ref().unwrap().id.clone();
        editor.draft.as_mut().unwrap().transform.translation[0] = 3.0;
        editor.command(Action::CreateSphere);
        let child = editor.draft.as_ref().unwrap().id.clone();
        assert_ne!(root, child);
        let world = editor.session.scene().world_matrices().unwrap()[1];
        editor.move_in_hierarchy(
            Some(&child),
            HierarchyDestination::Parent(Some(root.clone())),
        );
        assert_eq!(editor.session.scene().world_matrices().unwrap()[1], world);
        let subtree = editor.session.scene().clone();
        assert_eq!(subtree.objects[1].parent.as_deref(), Some(root.as_str()));

        editor.select(Some(root));
        editor.command(Action::Delete);
        assert!(editor.session.scene().objects.is_empty());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &subtree);
        editor.command(Action::Save);
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &subtree);
    }

    #[test]
    fn scene_view_preferences_inherit_and_reopen_without_changing_scene_or_play() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let preferences = directory.path().join("editor.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(preferences.clone()));
        editor.command(Action::CreateEmpty);
        let parent = editor.draft.as_ref().unwrap().id.clone();
        editor.command(Action::CreateCube);
        let child = editor.draft.as_ref().unwrap().id.clone();
        editor.move_in_hierarchy(
            Some(&child),
            HierarchyDestination::Parent(Some(parent.clone())),
        );
        assert!(editor.save());
        let saved = std::fs::read(&path).unwrap();
        let revision = editor.session.revision();
        editor.set_view_flag(Flag::Hidden, true, vec![parent.clone()]);
        editor.set_view_flag(Flag::Locked, true, vec![parent.clone()]);
        assert!(editor.view_flags[1].hidden && editor.view_flags[1].locked);
        assert!(editor.preview.as_ref().unwrap().scene().objects.is_empty());
        assert_eq!(
            rot_render::component_preview::project(editor.session.scene())
                .unwrap()
                .scene()
                .objects[0]
                .id,
            child
        );
        assert_eq!(editor.session.revision(), revision);
        assert!(!editor.session.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), saved);

        let mut reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        reopened.adopt_workspace(Workspace::at_for_test(preferences));
        assert!(reopened.view_flags[1].hidden && reopened.view_flags[1].locked);
        reopened.set_view_flag(Flag::Hidden, false, vec![parent]);
        assert!(!reopened.view_flags[1].hidden && reopened.view_flags[1].locked);
        assert_eq!(
            reopened.preview.as_ref().unwrap().scene().objects[0].id,
            child
        );
        assert_eq!(std::fs::read(&path).unwrap(), saved);
    }

    #[test]
    fn declared_script_fields_attach_drop_undo_and_preserve_removed_values() {
        use rot_scene::PropertyValue;

        let directory = tempfile::tempdir().unwrap();
        let assets_path = directory.path().join("Assets");
        std::fs::create_dir(&assets_path).unwrap();
        let script = assets_path.join("Fields.lua");
        std::fs::write(
            &script,
            r#"return {
            properties = { title = "Hello", target = "object", speed = 7 },
            on_update = function() end,
        }"#,
        )
        .unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateEmpty);
        let mut target = editor.draft.as_ref().unwrap().clone();
        target.name = "Drag Target".into();
        editor
            .session
            .put_object(editor.session.revision(), target)
            .unwrap();
        editor.refresh();
        editor.command(Action::CreateEmpty);
        let owner = editor.draft.as_ref().unwrap().id.clone();

        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let draw = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440.0, 1000.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, true);
                },
            );
            output.textures_delta.clear();
            output
        };
        let wait_for_script = |editor: &mut ComponentWorkspace,
                               predicate: &dyn Fn(&str) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                draw(editor, vec![]);
                if let Some(id) = editor.assets.as_ref().and_then(|assets| {
                    assets.infos().find_map(|info| {
                        (info.source == "Assets/Fields.lua"
                            && assets
                                .ready_script(&info.id)
                                .is_some_and(|(_, text)| predicate(text)))
                        .then(|| info.id.clone())
                    })
                }) {
                    break id;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "waited for script asset refresh"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let script_id = wait_for_script(&mut editor, &|text| text.contains("target"));
        editor.add_component(component_inspector::AddComponent::Script {
            source: script_id,
            owner: owner.clone(),
        });
        let target = editor.session.scene().objects[0].id.clone();
        let component = editor.draft.as_ref().unwrap().components[0].id.clone();
        let property = |editor: &ComponentWorkspace| {
            let object = editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == owner)
                .unwrap();
            let Component::Script { binding, .. } = &object.components[0].kind else {
                panic!("expected Script")
            };
            binding.properties.get("target").cloned()
        };
        let locate = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let output = draw(&mut editor, vec![]);
        let title = locate(&output, "title").expect("declared text label");
        let field = locate(&output, Text::ScriptNoneObject.plain()).expect("declared object field");
        let speed = locate(&output, "speed").expect("declared number label");
        assert!(title.y < field.y && field.y < speed.y);
        assert!(
            property(&editor).is_none(),
            "unmodified defaults stay sparse"
        );

        let start = locate(&output, "Drag Target").expect("visible hierarchy object");
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let revision = editor.session.revision();
        draw(&mut editor, vec![egui::Event::PointerMoved(start)]);
        draw(&mut editor, vec![button(start, true)]);
        draw(&mut editor, vec![egui::Event::PointerMoved(field)]);
        draw(&mut editor, vec![button(field, false)]);
        assert_eq!(editor.session.revision(), revision + 1);
        assert_eq!(
            property(&editor),
            Some(PropertyValue::ObjectRef(Some(target.clone())))
        );
        editor.command(Action::Undo);
        assert!(property(&editor).is_none());
        editor.command(Action::Redo);

        let route = editor.session.scene().objects[0].clone();
        let stable = route.id.clone();
        let mut renamed = route;
        renamed.name = "Renamed Target".into();
        editor
            .session
            .put_object(editor.session.revision(), renamed)
            .unwrap();
        editor.refresh();
        editor.session.save(&path).unwrap();
        assert!(draw(&mut editor, vec![]).shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.galley.job.text == "Renamed Target")
        }));
        let saved = ComponentScene::open(&path).unwrap();
        let attached = saved
            .objects
            .iter()
            .find(|object| object.id == owner)
            .unwrap();
        let Component::Script { binding, .. } = &attached.components[0].kind else {
            panic!("expected Script")
        };
        assert_eq!(
            binding.properties["target"],
            PropertyValue::ObjectRef(Some(stable))
        );

        std::fs::write(
            &script,
            r#"return {
            properties = { title = "Updated", speed = 7 },
            on_update = function() end,
        }"#,
        )
        .unwrap();
        wait_for_script(&mut editor, &|text| text.contains("Updated"));
        let output = draw(&mut editor, vec![]);
        assert!(locate(&output, "Updated").is_some());
        assert!(
            locate(&output, "target").is_none(),
            "unused row starts collapsed"
        );
        let unused = locate(&output, Text::ScriptUnused.plain()).expect("unused disclosure");
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(unused), button(unused, true)],
        );
        draw(&mut editor, vec![button(unused, false)]);
        let output = draw(&mut editor, vec![]);
        let remove = locate(&output, Text::Remove.plain()).expect("remove unused reference");
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(remove), button(remove, true)],
        );
        draw(&mut editor, vec![button(remove, false)]);
        assert_eq!(editor.draft.as_ref().unwrap().components[0].id, component);
        assert!(property(&editor).is_none());
    }

    #[test]
    fn hierarchy_drag_reparents_and_preserves_world_pose() {
        let directory = tempfile::tempdir().unwrap();
        let assets = directory.path().join("Assets");
        std::fs::create_dir(&assets).unwrap();
        std::fs::write(
            assets.join("Arrow.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateEmpty);
        editor.draft.as_mut().unwrap().transform.translation[0] = 3.0;
        editor.command(Action::CreateSphere);
        let original = editor.session.scene().clone();
        let parent = original.objects[0].id.as_str();

        let ctx = egui::Context::default();
        let draw = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, true);
                },
            );
            output.textures_delta.clear();
            output
        };
        let drag = |editor: &mut ComponentWorkspace, from: &str, to: &str| {
            let output = draw(editor, vec![]);
            let locate = |label| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                            Some(text.pos + text.galley.size() / 2.0)
                        }
                        _ => None,
                    })
                    .expect("visible Hierarchy row")
            };
            let start = locate(from);
            let end = locate(to);
            let pointer = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(editor, vec![egui::Event::PointerMoved(start)]);
            draw(editor, vec![pointer(start, true)]);
            draw(editor, vec![egui::Event::PointerMoved(end)]);
            draw(editor, vec![pointer(end, false)]);
        };
        drag(
            &mut editor,
            &original.objects[1].name,
            &original.objects[0].name,
        );
        let reparented = editor.session.scene().clone();
        assert_eq!(reparented.objects[1].parent.as_deref(), Some(parent));
        assert_eq!(
            reparented.world_matrices().unwrap(),
            original.world_matrices().unwrap()
        );

        let revision = editor.session.revision();
        drag(
            &mut editor,
            &original.objects[0].name,
            &original.objects[1].name,
        );
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &reparented);

        drag(
            &mut editor,
            &original.objects[1].name,
            Text::ComponentSceneRoot.plain(),
        );
        assert_eq!(editor.session.scene(), &original);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &reparented);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.assets_loading() && std::time::Instant::now() < deadline {
            editor.poll_runtime(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(editor.meshes.len(), 1);
        drag(&mut editor, "Arrow.obj", &original.objects[0].name);
        let placed = &editor.session.scene().objects[2];
        assert_eq!(placed.parent.as_deref(), Some(parent));
        assert_eq!(placed.name, "Arrow");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &reparented);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &reparented);
    }

    #[cfg(unix)]
    #[test]
    fn static_component_play_preserves_world_draw_data_and_shares_mcp_controls() {
        use rot_scene::{Light, Lighting};
        use serde_json::{json, Value};
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut authored = rot_render::benchmark::scene(5_000).unwrap();
        authored.objects.truncate(280);
        // A nonuniformly scaled parent and a tilted child produce shear.
        let parent = authored.objects[1].id.clone();
        authored.objects[1].transform.scale = [2.0, 0.5, 1.0];
        authored.objects[1].transform.rotation[1] = 0.5;
        authored.objects[0].parent = Some(parent.clone());
        authored.objects[0].transform.rotation[2] = 0.7;
        let sun = Light::directional(None);
        authored.objects[0].components.push(ComponentInstance {
            id: "sun".into(),
            enabled: true,
            kind: Component::Light {
                color: sun.color,
                intensity: sun.intensity,
                kind: sun.kind,
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        });
        let world = authored.world_matrices().unwrap()[0];
        assert!(Transform::try_from_affine(world).is_err());
        authored.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let context = egui::Context::default();
        editor.adopt_workspace(Workspace::at_for_test(dir.path().join("workspace.json")));
        editor.set_view_flag(Flag::Hidden, true, vec![parent]);
        assert_eq!(editor.preview.as_ref().unwrap().scene().objects.len(), 278);

        let tick_editor = |editor: &mut ComponentWorkspace| {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                editor.show_workspace(ui, false);
            });
            output.textures_delta.clear();
            editor.ai_command("scene", "behavior_runtime_inspect", &json!({}))["result"].clone()
        };
        let wait = |editor: &mut ComponentWorkspace, predicate: &dyn Fn(&Value) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let report = tick_editor(editor);
                if predicate(&report) {
                    break report;
                }
                assert!(Instant::now() < deadline, "{report}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let control = |editor: &mut ComponentWorkspace, op: &str, run: &str| {
            editor.ai_command(
                "scene",
                op,
                &json!({
                    "expected_session_token":"scene", "expected_revision":"0",
                    "expected_run_id":run
                }),
            )
        };

        tick_editor(&mut editor);
        assert_eq!(
            editor.draft.as_ref(),
            editor.session.scene().objects.first(),
            "Rendering the Inspector must leave the draft unchanged."
        );
        editor.command(Action::Play);
        let running = wait(&mut editor, &|report| {
            report["playing"] == true && report["tick"] != "0"
        });
        let run = running["run_id"].as_str().unwrap();
        assert_eq!(running["object_count"], 280);
        assert_eq!(
            running["objects"][0]["world_matrix"],
            json!(world.as_mat4().to_cols_array_2d())
        );
        assert!(running["lighting"]["lights"].get("sun").is_some());
        let tail = editor.ai_command(
            "scene",
            "behavior_runtime_inspect",
            &json!({"offset":"272"}),
        );
        assert_eq!(tail["result"]["objects"].as_array().unwrap().len(), 8);
        assert!(tail["result"]["next_offset"].is_null());
        let mut expected_engine = rot_behavior::Engine::new(Default::default()).unwrap();
        let expected_runtime = expected_engine.reset_component(&authored, 0).unwrap();
        let expected_draw = expected_runtime.draw_frame();
        let draw = editor
            .runtime
            .displayed_frame()
            .unwrap()
            .draw_frame
            .clone()
            .unwrap();
        assert_eq!(
            draw.hierarchy().unwrap().matrices(),
            expected_draw.hierarchy().unwrap().matrices()
        );
        assert_eq!(draw.scene().lighting, expected_draw.scene().lighting);
        assert!(matches!(draw.scene().lighting, Lighting::Authored { .. }));

        assert_eq!(
            control(&mut editor, "behavior_runtime_pause", "1:0:0")["error"]["code"],
            "stale_run"
        );
        let pause = control(&mut editor, "behavior_runtime_pause", run);
        assert_eq!(pause["ok"], true, "{pause}");
        let paused = wait(&mut editor, &|report| {
            report["playing"] == false && report["busy"] == false
        });
        let tick = paused["tick"].as_str().unwrap().parse::<u64>().unwrap();
        let step = control(&mut editor, "behavior_runtime_step", run);
        assert_eq!(step["ok"], true, "{step}");
        let advanced = (tick + 1).to_string();
        let stepped = wait(&mut editor, &|report| {
            report["tick"] == advanced && report["busy"] == false
        });
        assert_eq!(stepped["playing"], false);
        assert_eq!(
            editor
                .runtime
                .displayed_frame()
                .unwrap()
                .draw_frame
                .as_ref()
                .unwrap()
                .hierarchy()
                .unwrap()
                .matrices(),
            draw.hierarchy().unwrap().matrices()
        );
        let receipt = editor.ai_command(
            "scene",
            "behavior_runtime_inspect",
            &json!({"operation_id":step["result"]["operation_id"]}),
        );
        assert_eq!(receipt["result"]["operation"]["state"], "completed");
        assert_eq!(
            receipt["result"]["operation"]["committed_input"]["origin"],
            "neutral"
        );

        let stop = control(&mut editor, "behavior_runtime_stop", run);
        assert_eq!(stop["ok"], true, "{stop}");
        wait(&mut editor, &|report| {
            report["visible"] == false && report["busy"] == false
        });
        assert!(editor.runtime.displayed_frame().is_none());
        assert_eq!(editor.session.scene(), &authored);
        assert_eq!(editor.session.revision(), 0);
        assert!(matches!(editor.session.undo(0), Err(SceneError::NoUndo)));
        assert_eq!(ComponentScene::open(&path).unwrap(), authored);
    }

    #[test]
    fn v23_step_runs_the_edited_revision_without_saving_runtime_state() {
        let scene = ComponentScene::read_json(
            include_bytes!("../../../../examples/motion-lab/resources/generic.scene.json")
                .as_slice(),
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let draft = editor.draft.as_mut().unwrap();
        draft.name = "Renamed".into();
        let owner = draft.id.clone();
        draft
            .components
            .iter_mut()
            .find(|component| matches!(component.kind, Component::MeshRenderer { .. }))
            .unwrap()
            .enabled = false;
        assert!(editor.apply());
        assert!(editor.save());
        let authored = std::fs::read(&path).unwrap();
        let revision = editor.session.revision();
        assert!(revision > 0);
        let initial_transform = editor.session.scene().objects[0].transform.clone();
        editor.command(Action::Step);

        let context = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                editor.show_workspace(ui, true);
            });
            output.textures_delta.clear();
            if let Some(frame) = editor
                .live_inspector_frame()
                .filter(|frame| frame.tick == 1)
            {
                assert_eq!(frame.key.authored_revision, revision);
                assert!(!frame
                    .draw_frame
                    .as_ref()
                    .unwrap()
                    .scene()
                    .objects
                    .iter()
                    .any(|object| object.id == owner));
                assert_eq!(frame.component_scene.as_ref().unwrap().objects[0].id, owner);
                let live_transform = &frame.component_transforms.as_ref().unwrap()[0];
                assert_ne!(*live_transform, initial_transform);
                assert_eq!(
                    component_live::frame_transform_values(frame, &editor.selection).unwrap()[0],
                    live_transform.translation.map(Some),
                );
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "v23 step did not publish: {}",
                editor.runtime.status,
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            editor.session.scene().objects[0].transform,
            initial_transform
        );
        assert_eq!(std::fs::read(&path).unwrap(), authored);
        assert!(editor.runtime.in_play_mode());
        editor.runtime.stop(1, revision);
        assert!(!editor.runtime.in_play_mode());
        assert!(editor.live_inspector_frame().is_none());
        assert_eq!(editor.draft.as_ref().unwrap().transform, initial_transform);
    }

    #[test]
    fn adding_and_editing_components_uses_editor_undo_and_v23_persistence() {
        use component_inspector::AddComponent;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateEmpty);
        editor.add_component(AddComponent::MeshRenderer);
        editor.add_component(AddComponent::Collider);
        let mesh_id = editor.session.scene().objects[0].components[0].id.clone();
        let collider = editor.session.scene().objects[0].components[1].clone();

        let before_invalid_edit = editor.session.revision();
        if let Component::Collider { shape, .. } =
            &mut editor.draft.as_mut().unwrap().components[1].kind
        {
            *shape = rot_scene::ColliderShape::Sphere { radius: 0.0 };
        }
        assert!(!editor.apply());
        assert_eq!(editor.session.revision(), before_invalid_edit);
        assert_eq!(editor.session.scene().objects[0].components[1], collider);
        editor.select(Some(editor.session.scene().objects[0].id.clone()));

        let draft = editor.draft.as_mut().unwrap();
        draft.transform.scale = [2.0, 3.0, 4.0];
        draft.components[1].enabled = false;
        let Component::Collider { shape, .. } = &mut draft.components[1].kind else {
            panic!("added collider");
        };
        *shape = rot_scene::ColliderShape::Box {
            half_extents: [1.0, 1.5, 2.0],
        };
        assert!(editor.apply());
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects[0].components[1], collider);
        editor.command(Action::Redo);
        assert!(editor.save());

        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(reopened.scene(), editor.session.scene());
        let object = &reopened.scene().objects[0];
        assert_eq!(object.components[0].id, mesh_id);
        assert!(!object.components[1].enabled);
        let preview = rot_render::component_preview::project(reopened.scene()).unwrap();
        assert!(matches!(
            object.components[1].kind,
            Component::Collider { .. }
        ));
        assert!(preview.scene().objects[0].collider.is_none());
    }

    #[test]
    fn inspector_validation_feedback_follows_draft_without_clearing_scene_errors() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.select(Some(scene.objects[0].id.clone()));
        editor.error = Some("An unrelated scene error".into());
        let reject_blank = |editor: &mut ComponentWorkspace| {
            editor.draft.as_mut().unwrap().name.clear();
            assert!(!editor.apply());
            assert_eq!(editor.inspector_error.as_deref(),
                Some("invalid scene: display name requires 1..128 UTF-8 bytes without surrounding whitespace or control characters"));
        };
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_workspace(ui, false);
                },
            )
            .textures_delta
            .clear();
        };

        reject_blank(&mut editor);
        frame(&mut editor, vec![]);
        assert!(editor.inspector_error.is_some());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.draft.as_ref().unwrap().name, scene.objects[0].name);

        reject_blank(&mut editor);
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!editor.inspector_changed());
        assert!(editor.inspector_error.is_none());
        assert_eq!(editor.session.revision(), 0);
        assert!(matches!(editor.session.undo(0), Err(SceneError::NoUndo)));
        assert_eq!(editor.error.as_deref(), Some("An unrelated scene error"));

        reject_blank(&mut editor);
        editor.draft.as_mut().unwrap().name = "Corrected Name".into();
        assert!(editor.apply());
        assert!(editor.inspector_error.is_none());
        assert_eq!(editor.error.as_deref(), Some("An unrelated scene error"));
        assert_eq!(editor.session.revision(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn point_light_native_and_mcp_edits_share_history() {
        use component_inspector::AddComponent;
        use rot_scene::LightKind;
        use serde_json::json;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateCube);
        let cube = editor.session.scene().objects[0].id.clone();
        editor.create(Action::CreateLight, Some(cube.clone()));
        let light = editor.session.scene().objects[1].clone();
        assert_eq!(light.parent.as_deref(), Some(cube.as_str()));
        assert_eq!(light.name, Action::CreateLight.label());
        assert_eq!(light.transform.translation, [0.0, 2.0, 0.0]);
        assert_eq!(
            light.components,
            [AddComponent::Light.instance(light.components[0].id.clone())]
        );

        editor.select(Some(cube.clone()));
        editor.add_component(AddComponent::Light);
        let original = editor.session.scene().objects[0].components.clone();
        let mut replacement = original[1].clone();
        replacement.kind = Component::Light {
            color: [0.15, 0.4, 0.9],
            intensity: 3.5,
            kind: LightKind::Point {
                range: 7.0,
                shadow: Default::default(),
            },
            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        };
        let result = editor.ai_command("scene", "scene_components_edit", &json!({
            "expected_session_token":"scene", "expected_revision":editor.session.revision().to_string(),
            "edits":[
                {"operation":"replace", "object_id":cube, "component":replacement},
                {"operation":"set_enabled", "object_id":cube, "component_id":replacement.id, "enabled":false},
            ],
        }));
        assert_eq!(result["result"]["changed"], true, "{result}");
        assert_eq!(editor.session.scene().objects[0].components[0], original[0]);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects[0].components, original);
        editor.command(Action::Redo);
        let edited = &editor.session.scene().objects[0].components[1];
        assert!(!edited.enabled);
        assert_eq!(edited.kind, replacement.kind);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[cfg(unix)]
    #[test]
    fn spot_light_edits_are_guarded_and_invalid_cones_are_atomic() {
        use serde_json::json;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("scene")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateSpotLight);
        let owner = editor.session.scene().objects[0].clone();
        assert_eq!(owner.name, "Spot Light");
        let original = json!(owner.components[0]);
        assert_eq!(
            original["kind"],
            json!({"type":"spot","range":5.0,"inner_degrees":0.0,"outer_degrees":45.0})
        );
        let edit = |editor: &mut ComponentWorkspace, component: &serde_json::Value| {
            let revision = editor.session.revision().to_string();
            editor.ai_command(
                "scene",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"scene", "expected_revision":revision,
                    "edits":[{"operation":"replace","object_id":owner.id,"component":component}]
                }),
            )
        };
        let revision = editor.session.revision();
        let mut replacement = original.clone();
        replacement["kind"]["inner_degrees"] = json!(55.0);
        assert_eq!(edit(&mut editor, &replacement)["ok"], false);
        assert_eq!(editor.session.revision(), revision);
        replacement["kind"]["outer_degrees"] = json!(60.0);
        assert_eq!(edit(&mut editor, &replacement)["result"]["changed"], true);
        editor.command(Action::Undo);
        assert_eq!(
            json!(editor.session.scene().objects[0].components[0]),
            original
        );
        editor.command(Action::Redo);
        assert_eq!(
            json!(editor.session.scene().objects[0].components[0]),
            replacement
        );
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[cfg(unix)]
    #[test]
    fn directional_light_settings_survive_mcp_and_editor_edits() {
        use component_inspector::AddComponent;
        use rot_scene::{Light, LightKind, ShadowQuality, SunShadow};
        use serde_json::json;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateDirectionalLight);
        let light = editor.session.scene().objects.last().unwrap();
        assert_eq!(light.name, Action::CreateDirectionalLight.label());
        assert_eq!(light.transform, Light::directional(None).transform);
        let default = json!(light.components[0]);
        assert_eq!(default["kind"]["type"], "directional");
        assert!(default["kind"].get("shadow").is_none());

        let mesh_object = editor.session.scene().objects[0].clone();
        editor.select(Some(mesh_object.id.clone()));
        editor.add_component(AddComponent::DirectionalLight);
        let object = &editor.session.scene().objects[0];
        assert_eq!(object.transform, mesh_object.transform);
        assert_eq!(object.components[0], mesh_object.components[0]);
        let mut configured = object.components[1].clone();
        let mut shadow = SunShadow {
            enabled: true,
            quality: ShadowQuality::High,
            depth_bias_texels: 0.35,
            normal_bias_texels: 1.25,
            softness: 0.0,
        };
        configured.kind = Component::Light {
            color: [0.98, 0.96, 0.75],
            intensity: 1.5,
            kind: LightKind::Directional { shadow },
            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        };
        let result = editor.ai_command("scene", "scene_components_edit", &json!({
            "expected_session_token":"scene", "expected_revision":editor.session.revision().to_string(),
            "edits":[{"operation":"replace", "object_id":mesh_object.id, "component":configured}],
        }));
        assert_eq!(result["result"]["changed"], true, "{result}");

        let draft = &mut editor.draft.as_mut().unwrap().components[1];
        let Component::Light {
            intensity,
            kind: LightKind::Directional { shadow: settings },
            ..
        } = &mut draft.kind
        else {
            panic!("expected directional light");
        };
        *intensity = 2.0;
        settings.enabled = false;
        shadow.enabled = false;
        assert_eq!(*settings, shadow);
        assert!(editor.apply());
        let edited = editor.session.scene().objects[0].components[1].clone();
        assert_eq!(
            edited.kind,
            Component::Light {
                color: [0.98, 0.96, 0.75],
                intensity: 2.0,
                kind: LightKind::Directional { shadow },
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            }
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().objects[0].components[1], configured);
        editor.command(Action::Redo);
        assert_eq!(editor.session.scene().objects[0].components[1], edited);
        assert_eq!(edited.id, configured.id);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }

    #[test]
    fn native_v23_commands_apply_undo_redo_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let legacy = Session::new(Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();

        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.draft.as_mut().unwrap().enabled = false;
        editor.draft.as_mut().unwrap().transform.translation[0] = 4.0;
        assert!(editor.apply());
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().objects.len(),
            scene.objects.len() - 1
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(Action::Redo);
        editor.command(Action::Save);
        let reopened = ComponentSession::open(&path).unwrap();
        assert_eq!(reopened.scene(), editor.session.scene());
        assert!(!reopened.scene().objects[0].enabled);
        assert_eq!(reopened.scene().objects[0].transform.translation[0], 4.0);
        assert_eq!(reopened.revision(), 0);
    }

    fn run_workspace_frame(
        ctx: &egui::Context,
        editor: &mut ComponentWorkspace,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        run_workspace_frame_with_modifiers(ctx, editor, time, egui::Modifiers::NONE, events)
    }

    fn run_workspace_frame_with_modifiers(
        ctx: &egui::Context,
        editor: &mut ComponentWorkspace,
        time: &mut f64,
        modifiers: egui::Modifiers,
        mut events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        *time += 0.1;
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(*time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    fn find_inspector_axis(
        shapes: &[egui::epaint::ClippedShape],
        row_label: &str,
        axis: usize,
    ) -> egui::Pos2 {
        let axis_label = ["X", "Y", "Z"][axis];
        let centers = |label: &str| {
            shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                        Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let row = centers(row_label)
            .into_iter()
            .find(|point| point.x > 640.0)
            .unwrap_or_else(|| panic!("missing {row_label} label in Inspector"));
        centers(axis_label)
            .into_iter()
            .filter(|point| point.x > 640.0 && point.y >= row.y - 10.0)
            .min_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)))
            .unwrap_or_else(|| panic!("missing {axis_label} axis letter on {row_label}"))
    }

    #[test]
    fn inspector_axis_scrub_updates_preview_live_and_commits_one_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].transform.rotation = [0.0; 3];
        scene.objects[0].transform.scale = [1.0; 3];
        let parent_id = scene.objects[0].id.clone();
        scene.objects[1].parent = Some(parent_id.clone());
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "child-spot".into(),
            name: "Child Spot".into(),
            enabled: true,
            parent: Some(parent_id.clone()),
            transform: Transform {
                translation: [0.0, 2.0, 3.0],
                ..Default::default()
            },
            components: vec![{
                let spot = rot_scene::Light::spot(None);
                ComponentInstance {
                    id: "spot-light".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: spot.color,
                        intensity: spot.intensity,
                        kind: spot.kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                }
            }],
        });

        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.select(Some(parent_id.clone()));
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);

        let initial_parent_mat = editor.active_preview().unwrap().draw_matrices()[0];
        let initial_child_mat = editor.active_preview().unwrap().draw_matrices()[1];
        let initial_spot_pos = editor
            .active_preview()
            .unwrap()
            .scene()
            .lighting
            .light("spot-light")
            .unwrap()
            .transform
            .translation;
        let initial_parent_tx = editor.session.scene().objects[0].transform.translation[0];

        // 1) Scrub Position X by +100 px (step 0.01 -> +1.0)
        let pos_x = find_inspector_axis(&shapes, "Position", 0);
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![
                egui::Event::PointerMoved(pos_x),
                egui::Event::PointerButton {
                    pos: pos_x,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for step in 1..=10 {
            let pos = pos_x + egui::vec2(10.0 * step as f32, 0.0);
            run_workspace_frame(
                &ctx,
                &mut editor,
                &mut time,
                vec![egui::Event::PointerMoved(pos)],
            );
        }
        assert_eq!(editor.session.revision(), 0, "no commit before release");
        assert!(editor.inspector_scrub.is_some());
        let live_preview = editor.active_preview().unwrap();
        assert!(
            (live_preview.draw_matrices()[0].w_axis.x - (initial_parent_mat.w_axis.x + 1.0)).abs()
                < 1e-3
        );
        assert!(
            (live_preview.draw_matrices()[1].w_axis.x - (initial_child_mat.w_axis.x + 1.0)).abs()
                < 1e-3,
            "child mesh updates live mid-drag"
        );
        let live_spot_pos = live_preview
            .scene()
            .lighting
            .light("spot-light")
            .unwrap()
            .transform
            .translation;
        assert!(
            (live_spot_pos[0] - (initial_spot_pos[0] + 1.0)).abs() < 1e-3,
            "child spot light updates live mid-drag"
        );

        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pos_x + egui::vec2(100.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        assert!(editor.inspector_scrub.is_none());
        assert_eq!(editor.session.revision(), 1, "one commit on release");
        assert!(
            (editor.session.scene().objects[0].transform.translation[0]
                - (initial_parent_tx + 1.0))
                .abs()
                < 1e-3
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene, "one Undo restores Position");

        // 2) Scrub Rotation Y with Shift held (10x fast)
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let rot_y = find_inspector_axis(&shapes, "Rotation", 1);
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerMoved(rot_y)],
        );
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerButton {
                pos: rot_y,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerMoved(rot_y + egui::vec2(9.0, 0.0))],
        );
        let rev_before_release = editor.session.revision();
        assert!(editor.inspector_scrub.is_some());
        let rot_preview = editor.active_preview().unwrap();
        assert_ne!(
            rot_preview.draw_matrices()[1],
            initial_child_mat,
            "child mesh rotates live mid-drag"
        );
        let spot_rot = rot_preview
            .scene()
            .lighting
            .light("spot-light")
            .unwrap()
            .transform
            .rotation;
        assert!(
            spot_rot[1].abs() > 1.0,
            "spot light rotated live: {spot_rot:?}"
        );
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerButton {
                pos: rot_y + egui::vec2(9.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        assert_eq!(editor.session.revision(), rev_before_release + 1);
        let committed_rot_y = editor.session.scene().objects[0].transform.rotation[1].to_degrees();
        assert!(
            (committed_rot_y - 90.0).abs() < 1e-2,
            "Shift+Rotation scrub applied 10x speed: {committed_rot_y} deg"
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);

        // 3) Scrub Scale Z with Alt held (0.1x precision)
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let scale_z = find_inspector_axis(&shapes, "Scale", 2);
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerMoved(scale_z)],
        );
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::ALT,
            vec![egui::Event::PointerButton {
                pos: scale_z,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::ALT,
            }],
        );
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::ALT,
            vec![egui::Event::PointerMoved(scale_z + egui::vec2(100.0, 0.0))],
        );
        assert!(editor.inspector_scrub.is_some());
        let scale_preview = editor.active_preview().unwrap();
        assert!(
            (scale_preview.draw_matrices()[0].z_axis.z - (initial_parent_mat.z_axis.z + 0.1)).abs()
                < 1e-3,
            "parent scale updates live with Alt 0.1x speed"
        );
        let rev_before_scale_release = editor.session.revision();
        run_workspace_frame_with_modifiers(
            &ctx,
            &mut editor,
            &mut time,
            egui::Modifiers::ALT,
            vec![egui::Event::PointerButton {
                pos: scale_z + egui::vec2(100.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::ALT,
            }],
        );
        assert_eq!(editor.session.revision(), rev_before_scale_release + 1);
        assert!((editor.session.scene().objects[0].transform.scale[2] - 1.1).abs() < 1e-3);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn inspector_axis_scrub_escape_cancels_preview_and_suppresses_remaining_drag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let original_mat = editor.active_preview().unwrap().draw_matrices()[0];
        let pos_x = find_inspector_axis(&shapes, "Position", 0);

        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![
                egui::Event::PointerMoved(pos_x),
                egui::Event::PointerButton {
                    pos: pos_x,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerMoved(pos_x + egui::vec2(50.0, 0.0))],
        );
        assert!(editor.inspector_scrub.is_some());
        assert_ne!(
            editor.active_preview().unwrap().draw_matrices()[0],
            original_mat
        );

        // Escape cancels live preview and restores the draft transform.
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.inspector_scrub.is_none());
        assert_eq!(
            editor.active_preview().unwrap().draw_matrices()[0],
            original_mat
        );
        assert_eq!(
            editor.draft.as_ref().unwrap().transform,
            scene.objects[0].transform
        );

        // Moving pointer while button stays down must stay suppressed, and release must not commit.
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerMoved(pos_x + egui::vec2(80.0, 0.0))],
        );
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pos_x + egui::vec2(80.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.inspector_scrub.is_none());
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(
            editor.draft.as_ref().unwrap().transform,
            scene.objects[0].transform
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn multi_inspector_axis_scrub_previews_live_and_commits_one_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].transform.translation = [1.0, 0.0, 0.0];
        scene.objects[1].transform.translation = [5.0, 0.0, 0.0];
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::new(scene.clone()).unwrap());
        editor.selection = [scene.objects[0].id.clone(), scene.objects[1].id.clone()]
            .into_iter()
            .collect();
        editor.rebuild_draft();
        assert!(editor.multi_draft.is_some());

        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let pos_x = find_inspector_axis(&shapes, "Position", 0);

        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![
                egui::Event::PointerMoved(pos_x),
                egui::Event::PointerButton {
                    pos: pos_x,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for step in 1..=5 {
            run_workspace_frame(
                &ctx,
                &mut editor,
                &mut time,
                vec![egui::Event::PointerMoved(
                    pos_x + egui::vec2(20.0 * step as f32, 0.0),
                )],
            );
        }
        assert_eq!(editor.session.revision(), 0);
        assert!(editor.inspector_scrub.is_some());
        let live = editor.active_preview().unwrap().draw_matrices();
        assert!((live[0].w_axis.x - 2.0).abs() < 1e-3);
        assert!((live[1].w_axis.x - 6.0).abs() < 1e-3);

        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pos_x + egui::vec2(100.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        assert!(editor.inspector_scrub.is_none());
        assert_eq!(editor.session.revision(), 1);
        assert!((editor.session.scene().objects[0].transform.translation[0] - 2.0).abs() < 1e-3);
        assert!((editor.session.scene().objects[1].transform.translation[0] - 6.0).abs() < 1e-3);

        use rot_scene::component_scene::HistoryOrigin;
        assert_eq!(editor.session.history_position(), (1, 1));
        let scrub = editor.session.history_action(0).unwrap();
        assert_eq!(scrub.label, Some(Text::ComponentPosition.plain()));
        assert_eq!(scrub.origin, HistoryOrigin::Editor);
        let scrubbed = editor.session.scene().clone();

        let rename = |editor: &mut ComponentWorkspace, revision: &str| {
            editor.ai_command(
                "scene",
                "scene_rename",
                &serde_json::json!({
                    "expected_session_token": "scene",
                    "expected_revision": revision,
                    "object_id": scene.objects[0].id,
                    "name": "AI rename",
                }),
            )
        };
        assert_eq!(rename(&mut editor, "0")["error"]["code"], "stale_revision");
        assert_eq!(rename(&mut editor, "1")["ok"], true);
        assert_eq!(rename(&mut editor, "2")["ok"], true);
        assert_eq!(editor.session.history_position(), (2, 2));
        assert_eq!(
            editor.session.history_action(1).unwrap().origin,
            HistoryOrigin::Ai
        );
        assert_eq!(
            editor.session.history_action(1).unwrap().label,
            Some(Text::AssetRename.plain())
        );

        editor.command(Action::CreateCube);
        let edited = editor.session.scene().clone();
        assert_eq!(editor.session.history_position(), (3, 3));
        assert_eq!(
            editor.session.history_action(2).unwrap().origin,
            HistoryOrigin::Editor
        );

        editor.navigate_history(0);
        assert_eq!(editor.session.history_position(), (0, 3));
        assert_eq!(editor.session.scene(), &scene);
        editor.navigate_history(1);
        assert_eq!(editor.session.history_position(), (1, 3));
        assert_eq!(editor.session.scene(), &scrubbed);
        editor.command(Action::Redo);
        let reply = editor.ai_command(
            "scene",
            "scene_redo",
            &serde_json::json!({
                "expected_session_token": "scene",
                "expected_revision": editor.session.revision().to_string(),
            }),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(editor.session.history_position(), (3, 3));
        assert_eq!(editor.session.scene(), &edited);
        assert_eq!(
            editor.session.history_action(2).unwrap().origin,
            HistoryOrigin::Editor
        );

        editor.navigate_history(1);
        editor.command(Action::CreateSphere);
        assert_eq!(editor.session.history_position(), (2, 2));
        assert_eq!(
            editor.session.history_action(0).unwrap().creation_revision,
            1
        );
        assert_eq!(
            editor.session.history_action(1).unwrap().origin,
            HistoryOrigin::Editor
        );
        assert!(editor.session.history_action(2).is_none());

        let sibling = path.with_file_name("other.scene.json");
        scene.save_new(&sibling).unwrap();
        let other = ComponentSession::open(&sibling).unwrap();
        let switched = ComponentWorkspace::open_in_project(sibling, other, Some(&mut editor));
        assert_eq!(switched.session.history_position(), (0, 0));
        assert_eq!(switched.session.scene(), &scene);
    }

    #[test]
    fn inspector_axis_click_without_drag_does_not_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let shapes = run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        let pos_x = find_inspector_axis(&shapes, "Position", 0);

        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![
                egui::Event::PointerMoved(pos_x),
                egui::Event::PointerButton {
                    pos: pos_x,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_workspace_frame(
            &ctx,
            &mut editor,
            &mut time,
            vec![egui::Event::PointerButton {
                pos: pos_x,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        assert!(editor.inspector_scrub.is_none());
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn shading_actions_and_command_palette_switch_modes() {
        for query in ["wireframe", "clusters", "cascades", "normals", "ao"] {
            assert!(
                !palette::matches(query).is_empty(),
                "command palette must match {query}"
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
        assert_eq!(
            editor.view.navigation.shading_mode,
            rot_render::ShadingMode::Lit
        );
        editor.command(Action::ShadingWireframe);
        assert_eq!(
            editor.view.navigation.shading_mode,
            rot_render::ShadingMode::Wireframe
        );
        editor.command(Action::ShadingClusters);
        assert_eq!(
            editor.view.navigation.shading_mode,
            rot_render::ShadingMode::Clusters
        );
        editor.command(Action::ShadingCycle);
        assert_eq!(
            editor.view.navigation.shading_mode,
            rot_render::ShadingMode::Cascades
        );
        editor.command(Action::ShadingCycle);
        assert_eq!(
            editor.view.navigation.shading_mode,
            rot_render::ShadingMode::Lit
        );
    }

    #[test]
    fn script_logs_and_console_toggle_appear_in_editor_console() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner_id = scene.objects[0].id.clone();
        scene.script_files.insert(
            "logger".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-logger".into(),
                path: "Scripts/logger.lua".into(),
                text: r#"
                return {
                    on_start = function(t, p, host)
                        host.globals.visits = (host.globals.visits or 0) + 1
                        host.log("visit " .. host.globals.visits)
                        if host.globals.visits == 1 then
                            host.warn("careful now")
                        else
                            host.ui.pause(true)
                            host.log("before quit")
                            host.quit()
                        end
                    end,
                    on_update = function(t, p, dt, host)
                        host.log("leaving first visit")
                        host.reload_scene()
                    end,
                }
                "#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "logger-comp".into(),
            enabled: true,
            kind: Component::Script {
                binding: rot_scene::BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(owner_id.clone()),
                    source_id: "logger".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.save_new(&path).unwrap();
        let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        editor.command(Action::Play);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.console.count(crate::console::Level::Info) < 4
            && std::time::Instant::now() < deadline
        {
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(editor.console.count(crate::console::Level::Info), 4);
        assert_eq!(editor.console.count(crate::console::Level::Warning), 1);
        let entries: Vec<_> = editor.console.entries().collect();
        assert_eq!(entries[0].source, "Script");
        assert_eq!(entries[0].text, format!("[{owner_id}] visit 1"));
        assert_eq!(entries[1].text, format!("[{owner_id}] careful now"));
        assert_eq!(entries[2].text, format!("[{owner_id}] leaving first visit"));
        assert_eq!(entries[3].text, format!("[{owner_id}] visit 2"));
        assert_eq!(entries[4].text, format!("[{owner_id}] before quit"));
        assert!(entries.iter().all(|entry| entry.repeats == 1));
        assert!(editor.pane_visible(Pane::Console));
        editor.command(Action::ToggleConsole);
        assert!(!editor.pane_visible(Pane::Console));
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
    }

    #[test]
    fn a_kept_object_survives_a_reload_in_play_and_the_saved_scene_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner_id = scene.objects[0].id.clone();
        scene.script_files.insert(
            "mover".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-mover".into(),
                path: "Scripts/mover.lua".into(),
                text: r#"
                return {
                    on_start = function(t, p, host)
                        host.log(string.format("arrived %s at %g",
                            tostring(host.arrived_kept), t.translation[2]))
                        if host.arrived_kept then host.quit() end
                    end,
                    on_update = function(t, p, dt, host)
                        t.translation[2] = 40
                        host.reload_scene()
                    end,
                }
                "#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "mover-keep".into(),
            enabled: true,
            kind: Component::KeepAcrossScenes,
        });
        scene.objects[0].components.push(ComponentInstance {
            id: "mover-comp".into(),
            enabled: true,
            kind: Component::Script {
                binding: rot_scene::BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(owner_id.clone()),
                    source_id: "mover".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.save_new(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let start_y = scene.objects[0].transform.translation[1];
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::new(scene).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        editor.command(Action::Play);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.console.count(crate::console::Level::Info) < 2
            && std::time::Instant::now() < deadline
        {
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let entries: Vec<_> = editor
            .console
            .entries()
            .map(|entry| entry.text.clone())
            .collect();
        assert_eq!(
            entries,
            [
                format!("[{owner_id}] arrived false at {start_y}"),
                format!("[{owner_id}] arrived true at 40"),
            ]
        );
        for _ in 0..20 {
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        }
        assert_eq!(
            editor.session.scene().objects[0].transform.translation[1],
            start_y,
            "the edited scene is the authored one after Play"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            saved,
            "the file is untouched"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn script_debugger_steps_a_live_project_and_console_opens_error_source() {
        exercise_debugger_source(false);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn script_debugger_steps_a_required_module_and_console_opens_its_source() {
        exercise_debugger_source(true);
    }

    #[cfg(target_os = "linux")]
    fn exercise_debugger_source(required_module: bool) {
        use serde_json::json;
        use std::{
            fs,
            os::unix::fs::PermissionsExt,
            thread,
            time::{Duration, Instant},
        };

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let script = "Assets/Turn & Test.lua";
        fs::create_dir(root.join("Assets")).unwrap();
        fs::write(
            root.join(script),
            concat!(
                "return {\n",
                "on_start = function(t, p, host) host.log('ready') end,\n",
                "on_update = function(t, p, dt, host)\n",
                "  local amount = 7\n",
                "  local offset = amount * dt\n",
                "  local moved = offset + amount\n",
                "  error('movement failed')\n",
                "end}\n",
            ),
        )
        .unwrap();
        let mut assets = rot_assets::AssetStore::open(root).unwrap();
        let attached = if required_module {
            let wrapper = "Assets/Caller.lua";
            fs::write(root.join(wrapper), "return require('Turn & Test')").unwrap();
            assets.import("library", script).unwrap();
            wrapper
        } else {
            script
        };
        assets.import("turn", attached).unwrap();
        let hash = assets.asset_info("turn").unwrap().hash.clone().unwrap();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner_id = scene.objects[0].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "turn-component".into(),
            enabled: true,
            kind: Component::Script {
                binding: rot_scene::BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(owner_id),
                    source_id: "turn".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: Some(rot_scene::component_scene::ScriptSourceKind::Asset),
                movement: Default::default(),
            },
        });
        if required_module {
            // A file can be both an attachment and a shared module in the same scene.
            let mut other = scene.objects[0].components.last().unwrap().clone();
            other.id = "disabled-library".into();
            other.enabled = false;
            let Component::Script { binding, .. } = &mut other.kind else {
                unreachable!()
            };
            binding.enabled = false;
            binding.source_id = "library".into();
            scene.objects[0].components.push(other);
        }
        let scene_path = root.join("test.scene.json");
        fs::write(
            root.join(".rot-editor-debugger.json"),
            serde_json::to_vec(&json!([{
                "source": if required_module { "library" } else { "turn" },
                "line": 5,
                "enabled": true
            }]))
            .unwrap(),
        )
        .unwrap();
        let mut editor = ComponentWorkspace::new(scene_path, ComponentSession::new(scene).unwrap());
        let launcher = root.join("test-editor");
        let capture = root.join("opened.txt");
        fs::write(
            &launcher,
            "#!/bin/sh\nprintf '%s' \"$2\" > \"$1/opened.txt\"\n",
        )
        .unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
        editor.workspace.prefs.external_editor = crate::behavior_files::LaunchSpec {
            executable: launcher,
            args: vec!["{workspace}".into(), "{file}:{line}".into()],
        };
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        let mut drive = |editor: &mut ComponentWorkspace,
                         predicate: &dyn Fn(&ComponentWorkspace) -> bool| {
            let until = Instant::now() + Duration::from_secs(8);
            loop {
                run_workspace_frame(&ctx, editor, &mut time, vec![]);
                if predicate(editor) {
                    break;
                }
                assert!(Instant::now() < until, "{}", editor.runtime.status);
                thread::sleep(Duration::from_millis(5));
            }
        };
        drive(&mut editor, &|editor| {
            editor
                .assets
                .as_ref()
                .is_some_and(|assets| assets.ready_script("turn").is_some())
        });
        let mut point = json!({"expected_session_token":"scene","expected_revision":editor.session.revision().to_string(),
            "operation":"set","asset_id":"turn","line":"99","enabled":true,"expected_source_hash":"0".repeat(64)});
        assert_eq!(
            editor.ai_command("scene", "script_debugger_breakpoint", &point)["error"]["code"],
            "stale_source_hash"
        );
        point["expected_source_hash"] = hash.into();
        assert_eq!(
            editor.ai_command("scene", "script_debugger_breakpoint", &point)["result"]["changed"],
            true
        );
        let mut debugger_args = json!({"expected_session_token":"scene","expected_revision":editor.session.revision().to_string()});
        let report = editor.ai_command("scene", "script_debugger_inspect", &debugger_args);
        assert_eq!(report["result"]["breakpoints"].as_array().unwrap().len(), 2);
        point["operation"] = "remove".into();
        let args = point.as_object_mut().unwrap();
        args.remove("enabled");
        args.remove("expected_source_hash");
        assert_eq!(
            editor.ai_command("scene", "script_debugger_breakpoint", &point)["result"]["changed"],
            true
        );
        let report = editor.ai_command("scene", "script_debugger_inspect", &debugger_args);
        assert_eq!(report["result"]["breakpoints"].as_array().unwrap().len(), 1);

        editor.command(Action::ScriptDebugger);
        editor.command(Action::Play);
        drive(&mut editor, &|editor| {
            editor.runtime.debug_snapshot().is_some()
        });
        let stop = editor.runtime.debug_snapshot().unwrap();
        assert_eq!(stop.line, Some(5));
        let amount = stop.frames[0]
            .locals
            .iter()
            .find(|local| local.name == "amount")
            .unwrap();
        assert!(matches!(
            stop.nodes[amount.node as usize],
            rot_behavior::debug::ValueNode::Integer(7)
        ));
        assert!(editor.pane_visible(Pane::ScriptDebugger));

        let report = editor.ai_command("scene", "script_debugger_inspect", &debugger_args);
        assert_eq!(report["result"]["stop"]["path"], script);
        debugger_args["expected_run_id"] = report["result"]["run_id"].clone();
        debugger_args["expected_stop_id"] = report["result"]["stop"]["stop_id"].clone();
        let mut local_args = debugger_args.clone();
        local_args["offset"] = amount.node.to_string().into();
        let page = editor.ai_command("scene", "script_debugger_inspect", &local_args);
        assert_eq!(
            page["result"]["nodes"][0]["value"],
            json!({"kind":"integer","value":"7"})
        );

        debugger_args["mode"] = "step".into();
        assert_eq!(
            editor.ai_command("scene", "script_debugger_resume", &debugger_args)["result"]
                ["accepted"],
            true
        );
        drive(&mut editor, &|editor| {
            editor
                .runtime
                .debug_snapshot()
                .is_some_and(|next| next.stop != stop.stop)
        });
        assert_eq!(editor.runtime.debug_snapshot().unwrap().line, Some(6));
        debugger_args["mode"] = "continue".into();
        assert_eq!(
            editor.ai_command("scene", "script_debugger_resume", &debugger_args)["error"]["code"],
            "stale_stop"
        );
        debugger_args["expected_stop_id"] = editor
            .runtime
            .debug_snapshot()
            .unwrap()
            .stop
            .get()
            .to_string()
            .into();
        assert_eq!(
            editor.ai_command("scene", "script_debugger_resume", &debugger_args)["result"]
                ["accepted"],
            true
        );
        drive(&mut editor, &|editor| editor.runtime.diagnostic.is_some());
        let log = editor
            .console
            .entries()
            .find(|entry| entry.text.ends_with("ready"))
            .unwrap();
        assert_eq!(
            log.location
                .as_ref()
                .map(|location| (location.path.as_str(), location.line)),
            Some((script, 2))
        );
        let error = editor
            .console
            .entries()
            .find(|entry| {
                entry.level == crate::console::Level::Error
                    && entry.text.contains("movement failed")
            })
            .unwrap();
        assert!(error.text.contains(&format!("{script}:7:")));
        let location = error.location.clone().unwrap();
        assert_eq!((location.path.as_str(), location.line), (script, 7));
        editor.open_console_source(location);
        drive(&mut editor, &|_| capture.exists());
        assert_eq!(
            fs::read_to_string(capture).unwrap(),
            format!("{}:7", root.join(script).display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn live_scene_values_mcp_and_undo_edit_during_play_without_restart() {
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let mover_id = scene.objects[0].id.clone();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "prop".into(),
            name: "Prop".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "prop-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.0; 4],
                        material: Some("m1".into()),
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "prop-light".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.0, 1.0, 1.0],
                        intensity: 2.0,
                        kind: rot_scene::Light::point(None).kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                },
            ],
        });
        scene
            .materials
            .insert("m1".into(), rot_scene::OpaqueMaterial::default());
        scene.script_files.insert(
            "mover-src".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-mover".into(),
                path: "Scripts/mover.lua".into(),
                text: r#"
                local starts = 0
                local counter = 0
                return {
                    on_start = function()
                        starts = starts + 1
                    end,
                    on_update = function(t, props, dt, host)
                        counter = counter + 1
                        t.translation[1] = t.translation[1] + props.speed
                        host.log(tostring(starts) .. ":" .. tostring(counter))
                    end,
                }
                "#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "mover-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: rot_scene::BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(mover_id.clone()),
                    source_id: "mover-src".into(),
                    enabled: true,
                    properties: BTreeMap::from([(
                        "speed".into(),
                        rot_scene::PropertyValue::Number(1.0),
                    )]),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.save_new(&path).unwrap();

        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        let step_ui = |editor: &mut ComponentWorkspace, time: &mut f64| {
            run_workspace_frame(&ctx, editor, time, vec![]);
            editor.ai_command("scene", "behavior_runtime_inspect", &json!({}))["result"].clone()
        };
        let wait_until = |editor: &mut ComponentWorkspace,
                          time: &mut f64,
                          pred: &dyn Fn(&serde_json::Value) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let report = step_ui(editor, time);
                if pred(&report) {
                    return report;
                }
                assert!(std::time::Instant::now() < deadline, "timeout: {report}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        step_ui(&mut editor, &mut time);
        editor.command(Action::Play);
        let initial = wait_until(&mut editor, &mut time, &|r| {
            r["playing"] == true
                && r["tick"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0)
                    >= 2
        });
        let run_id = initial["run_id"].as_str().unwrap().to_owned();

        // 1) Scene Values Inspector edit on `prop` without stopping/restarting Play.
        editor.edit_scene_during_play = true;
        editor.select(Some("prop".into()));
        editor.draft.as_mut().unwrap().transform.translation = [3.0, 4.0, 5.0];
        assert!(editor.apply());

        // 2) MCP transform + display + material edits during Play (shared Undo, no restart).
        let rev = editor.session.revision().to_string();
        let res = editor.ai_command(
            "scene",
            "scene_display_set",
            &json!({
                "expected_session_token": "scene",
                "expected_revision": rev,
                "display": {"type": "surface_hdr", "exposure_stops": 1.0}
            }),
        );
        assert_eq!(res["ok"], true, "{res}");

        let rev = editor.session.revision().to_string();
        let res = editor.ai_command(
            "scene",
            "scene_material_set",
            &json!({
                "expected_session_token": "scene",
                "expected_revision": rev,
                "expected_asset_revision": editor.material_asset_revision().to_string(),
                "material_id": "m1",
                "material": {
                    "name": "M1",
                    "tint": [0.2, 0.4, 0.6],
                    "base_color_texture": null,
                    "filter": "linear",
                    "address": "repeat",
                    "metallic": 0.5
                }
            }),
        );
        assert_eq!(res["ok"], true, "{res}");

        // 3) Edit `prop` Light intensity via scene_components_edit while running.
        let rev = editor.session.revision().to_string();
        let updated_light = ComponentInstance {
            id: "prop-light".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0, 0.5, 0.25],
                intensity: 8.0,
                kind: rot_scene::Light::point(None).kind,
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        };
        let res = editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token": "scene",
                "expected_revision": rev,
                "edits": [{
                    "operation": "replace",
                    "object_id": "prop",
                    "component": updated_light
                }]
            }),
        );
        assert_eq!(res["ok"], true, "{res}");

        let after = wait_until(&mut editor, &mut time, &|r| {
            r["lighting"]["lights"]["prop-light"]["intensity"] == 8.0
        });
        assert_eq!(after["run_id"], run_id, "live edits must not restart Play");
        assert!(
            after["tick"].as_str().unwrap().parse::<u64>().unwrap() >= 2,
            "tick must keep advancing without reset"
        );
        let prop_tr = &after["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "prop")
            .unwrap()["transform"]["translation"];
        assert_eq!(prop_tr, &json!([3.0, 4.0, 5.0]));

        // 4) Undo the Light intensity edit while Play continues running.
        editor.command(Action::Undo);
        let after_undo = wait_until(&mut editor, &mut time, &|r| {
            r["lighting"]["lights"]["prop-light"]["intensity"] == 2.0
        });
        assert_eq!(
            after_undo["run_id"], run_id,
            "Undo must stay live without restart"
        );
        assert!(
            editor
                .console
                .entries()
                .all(|e| !e.text.contains("] 2:") || e.text.starts_with('[')),
            "starts count stays 1 (no on_start rerun): {:?}",
            editor
                .console
                .entries()
                .map(|e| &e.text)
                .collect::<Vec<_>>()
        );
        assert!(
            editor
                .console
                .entries()
                .filter(|e| e.source == "Script")
                .all(|e| e.text.contains("] 1:")),
            "on_start never re-ran across live edits or Undo"
        );
    }

    #[test]
    fn ephemeral_play_values_live_edit_apply_to_scene_and_stop_revert() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let obj_id = scene.objects[0].id.clone();
        let initial_translation = scene.objects[0].transform.translation;
        scene.objects[0].components.push(ComponentInstance {
            id: "lamp".into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0, 1.0, 1.0],
                intensity: 1.5,
                kind: rot_scene::Light::point(None).kind,
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        });
        scene.save_new(&path).unwrap();

        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);

        // Enter Play (Step to tick 1, paused).
        editor.command(Action::Step);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.live_inspector_frame().is_none_or(|f| f.tick < 1) {
            assert!(std::time::Instant::now() < deadline);
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let initial_run = editor.live_inspector_frame().unwrap().key;
        assert!(!editor.session.is_dirty());

        // Ephemeral live patch via Play Values pathway: scene remains clean (`!is_dirty`).
        let mut light_comp = scene.objects[0].components[1].clone();
        let Component::Light { intensity, .. } = &mut light_comp.kind else {
            panic!("light");
        };
        *intensity = 9.5;
        let mut patch = rot_behavior::LiveComponentPatch::default();
        patch.transforms.insert(
            obj_id.clone(),
            Transform {
                translation: [6.0, 7.0, 8.0],
                ..Transform::default()
            },
        );
        patch.components.push((obj_id.clone(), light_comp));
        assert!(editor.runtime.submit_live_patch(patch));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.live_inspector_frame().is_none_or(|f| {
            f.component_transforms.as_ref().unwrap()[0].translation != [6.0, 7.0, 8.0]
        }) {
            assert!(std::time::Instant::now() < deadline);
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            !editor.session.is_dirty(),
            "Play Values edit must remain ephemeral until Apply to Scene"
        );

        // Stop Play reverts back to authored Scene values.
        editor
            .runtime
            .stop(RUNTIME_GENERATION, editor.session.revision());
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        assert_eq!(
            editor.session.scene().objects[0].transform.translation,
            initial_translation
        );

        // Now Step again, tweak ephemerally, and test `merge_live_into_authored` (`Apply to Scene`).
        editor.command(Action::Step);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor.live_inspector_frame().is_none_or(|f| f.tick < 1) {
            assert!(std::time::Instant::now() < deadline);
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let run2 = editor.live_inspector_frame().unwrap().key;
        assert_ne!(run2, initial_run);
        let mut patch = rot_behavior::LiveComponentPatch::default();
        patch.transforms.insert(
            obj_id.clone(),
            Transform {
                translation: [2.0, 3.0, 4.0],
                ..Transform::default()
            },
        );
        assert!(editor.runtime.submit_live_patch(patch));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let live_obj = loop {
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            if let Some(frame) = editor.live_inspector_frame() {
                if let Some(obj) = component_live::effective_live_object(frame, 0) {
                    if obj.transform.translation == [2.0, 3.0, 4.0] {
                        break obj;
                    }
                }
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        let merged =
            component_live::merge_live_into_authored(&editor.session.scene().objects[0], &live_obj);
        let rev = editor.session.revision();
        editor.session.put_object(rev, merged).unwrap();
        editor.refresh();
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
        assert_eq!(
            editor.live_inspector_frame().unwrap().key,
            run2,
            "Apply to Scene must commit to Undo history without restarting Play"
        );
        assert_eq!(
            editor.session.scene().objects[0].transform.translation,
            [2.0, 3.0, 4.0]
        );
        editor.command(Action::Undo);
        assert_eq!(
            editor.session.scene().objects[0].transform.translation,
            initial_translation
        );
    }

    #[test]
    fn structural_edit_during_play_cleanly_restarts_play() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();

        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);

        editor.command(Action::Play);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor
            .live_inspector_frame()
            .is_none_or(|f| !editor.runtime.is_playing() || f.tick < 1)
        {
            assert!(std::time::Instant::now() < deadline);
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let first_key = editor.live_inspector_frame().unwrap().key;
        let first_count = editor.session.scene().objects.len();

        // Adding a new object is a structural edit, so Play restarts cleanly with it.
        editor.command(Action::CreateCube);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            run_workspace_frame(&ctx, &mut editor, &mut time, vec![]);
            if let Some(frame) = editor.live_inspector_frame() {
                if frame.key != first_key && editor.runtime.is_playing() {
                    assert_eq!(
                        frame.component_scene.as_ref().unwrap().objects.len(),
                        first_count + 1
                    );
                    break;
                }
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "component_workspace_import_tests.rs"]
mod asset_import_tests;
