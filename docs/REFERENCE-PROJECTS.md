# Reference projects and their checks

Every tracked project under `examples/` and the route that exercises it
([A16](PARITY-PLAN.md#4-architecture-decisions)). **Play** names a headless
behavioural test that runs in the ordinary gate (`python3 scripts/check.py`)
and asserts what the sample promises at a known fixed tick. **GPU** tests are
`#[ignore]` and run only with `python3 scripts/check.py --gpu`. A project with
no Play test states why. Checked 2026-12-03 against the test sources,
including tests that read sample folders at run time.

Add a row with every new example, and a Play test beside the others if the
example plays.

## Playable projects

Unless a crate is named, tests are in `rot-player` (`src/player.rs` and
`src/player/*_tests.rs`). R-SAMPLES added the tests marked ★; the samples
had none before.

| Project | Play test (crate) | Other routes and gaps |
| --- | --- | --- |
| `motion-lab` (Rust app) | its own `tests/generic.rs` (9 tests); `migrated_motion_lab_keeps_the_runtime_observation` (`rot-behavior/tests/cli.rs`) | Export: `scripts/tests/test_package_app.py` |
| `rot-platformer` | `canopy_saved_flag_check_matches_current_content` (`rot-editor`, saved Level 1 Play Check); `canopy_title_continues_to_saved_course_and_restores_jump`; `platformer_replays_a_jump_onto_the_second_platform`; `canopy_*` camera, footstep and options tests | Levels 2 and 3 play only in the ignored packaged route `canopy_walks_to_the_flag_and_loads_fern_ravine` (`rot-player/tests/player.rs`, needs `ROT_CANOPY_BUILD`): manual |
| `rot-yard` | ★ `rot_yard_saved_gate_check_passes_on_current_content` (`rot-editor`, saved Lift Play Check, pinned to current content) | Gallery: GPU `phase3b_interior_exit_gate_probe`, CPU `rot_yard_gallery_scene_loads_and_projects_phase3b_features` (`rot-render`). Its prefab, gate model and editor scripts feed `rot-editor` prefab-stage, asset and editor-script tests, including `the_sample_gate_handle_sets_open_x_and_moves_the_beacon` and `the_sample_archive_moves_only_kits_the_scene_does_not_place`. Riverside and Title scenes: manual |
| `content/additive-scenes` | `additive_scenes_sample_doors_load_and_unload_their_rooms` (bakes the rooms as the editor does) | The editor bake and a relocated build: `a_scene_part_with_its_own_assets_plays_checks_and_builds` (`rot-editor`) |
| `content/animation-clips` | `animation_clips_sample_built_matches_play_including_a_coin_from_a_prefab` (bakes the clips and the prefab itself; allows a 1e-4 pose difference) | Runtime: `animation_player_tests.rs` (`rot-behavior`); editor card and file tests in `component_animation_player.rs` (`rot-editor`) |
| `content/beacon-workshop` | ★ `beacon_workshop_sample_rolls_the_cart_into_the_kiln_room` (also checks the baked lighting ships) | GPU `reflection_capture_gpu_probe`, `baked_lighting_gpu_probe`; CPU `moving_probe_owner_updates_preview_without_reprojecting_scene`; release timing `baked_lighting_sample_bake_times` (`rot-render`) |
| `content/belt-crossing` | ★ `belt_crossing_sample_courier_crosses_both_conveyors_to_receiving` | Material graph: `material_shader_probe.rs` tests (`rot-render`); Material Function: `material_function_tests.rs` (`rot-scene`) and `material_function_gpu_probe`; puddle and cobbles: `belt_crossing_puddle_and_cobbles_compile_with_noise_and_normal_from_height` (`rot-render`), their look in the editor: manual; crate paint (a Color parameter in two instances, Stripe Mask placing Belt Scroll): `belt_crossing_sample_crates_share_one_graph_in_two_colours` (`rot-player`), `belt_crossing_builds_with_its_shared_function_and_keeps_the_belt_wgsl` (`rot-editor`) |
| `content/bridge-delivery` | ★ `bridge_delivery_sample_carrier_jumps_the_missing_span_and_delivers` | Send Back with a bidirectional link: manual |
| `content/button-counter` | `button_counter_sample_counts_three_presses_opens_the_door_and_carries_the_count` | Button events, loops and calculations: `visual_script_flow_tests.rs` (`rot-behavior`); editor menus: `component_visual_script_tests.rs` (`rot-editor`) |
| `content/camera-looks` | `camera_looks_sample_greys_the_right_view_and_keeps_the_left` (also the right view's Culling Layers) | GPU `camera_post_processing_gpu_probe` and `culling_layers_gpu_probe` (`rot-render`) |
| `content/camera-tools` | `camera_tools_sample_click_label_turret_and_shake_replay_the_same` | |
| `content/canvas-design` | ★ `canvas_design_sample_confirm_button_says_confirmed` | Canvas editing: `component_canvas_design_tests.rs` (`rot-editor`) |
| `content/curves` | `curves_sample_platform_follows_its_lift_curve_and_replays_the_same` | Curve evaluation and refusals: `curve.rs` tests (`rot-scene`), `script_curve_tests.rs` (`rot-behavior`). The curve editor and MCP: `script_curve_tests.rs` (`rot-editor`) |
| `content/chase-camera` | `chase_camera_course_clears_the_wall_recovers_at_fixed_rate_and_turns` (`rot-behavior`) | Player Look: `chase_camera_player_look_mouse_and_stick_turn_the_same_at_any_render_rate` (`rot-behavior`). Cursor lock and a real mouse: manual |
| `content/debug-draw` | `debug_draw_sample_draws_the_ray_and_its_hit_point_only_when_asked` (also the `host.overlap_all` box and the two balls sharing `Bouncy.physmat.json`) | Lines through geometry: GPU `debug_lines_depth_gpu_probe` (`rot-render`); calls, cap and replay: `debug_draw_tests.rs` (`rot-behavior`); overlap: `physics_overlap_tests.rs` (`rot-behavior`); build and Play bounce alike: `physics_material_build_test.rs`, Find Uses: `find_uses_of_a_physics_material_counts_each_collider` (`rot-editor`). Labels on screen: manual |
| `content/decals` | `decals_sample_draws_its_arrows_and_scorch_with_their_textures` | |
| `content/graded-look` | `graded_look_sample_grades_the_frame_and_fades_its_colour`; `graded_look_turn_sample_swings_its_camera_with_motion_blur` (turn scene); `graded_look_moving_sample_slides_its_block_past_a_still_camera` (moving scene) | Motion blur pixels: GPU `motion_blur_gpu_probe` and, for moving objects, `object_motion_gpu_probe` (`rot-render`); the turn and moving scenes save unchanged: `the_motion_blur_sample_loads_and_saves_to_the_same_bytes` (`rot-scene`). Blur seen in a window: manual |
| `content/graphics-settings` | `graphics_settings_sample_switches_levels_and_keeps_the_choice`, `graphics_settings_sample_window_rows_ask_for_a_window_and_keep_the_choice`, `graphics_settings_sample_steps_through_the_anti_aliasing_choices` | GPU `render_scale_gpu_probe` and `taa_gpu_probe` (`rot-render`). Window changes: `a_script_request_asks_once_and_borderless_keeps_the_windowed_size` (`rot-app`). Look at each level in a window: manual |
| `content/guard-patrol` | ★ `guard_patrol_sample_pursues_the_visitor_and_returns_to_patrol`; `guard_patrol_tree_sample_chases_what_it_sees_and_loses_it_behind_the_wall` (Behavior Tree scene, with its saved Play Check) | Inspector: `ai_controller_name_focus_keeps_narrow_inspector_aligned` (`rot-editor`). Saved Play Check: `guard_patrol_tree_saved_check_passes_on_current_content` (`rot-editor`) |
| `content/harbor-bell` | ★ `harbor_bell_sample_plays_its_cue_once_at_startup`, `harbor_bell_sample_steps_crossfades_at_the_boathouse_and_renders_the_same_twice` | Score and render: `harbor_sample_has_the_same_pitch_timing_velocity_and_trailing_rest_in_all_formats` (`rot-assets`). Footsteps, crossfade and zone rendered offline and compared across two runs. Audible output: manual |
| `content/input-modes` | `input_modes_sample_walks_jumps_opens_the_menu_and_replays_the_same` | 2D move, raw keys, control sets and rumble: `input_host_tests.rs` (`rot-behavior`), `rumble.rs` with a recording stand-in (`rot-app`). Rumble felt in the hand: manual |
| `content/joint-motor` | `joint_motor_sample_spins_its_wheel_and_shuttles_its_piston` | |
| `content/lens` | `lens_sample_draws_with_depth_of_field_and_auto_exposure` | |
| `content/loading-screen` | `loading_screen_sample_fills_its_bar_waits_for_continue_and_plays_the_same_twice`; `loading_screen_sample_keeps_ticking_and_taking_clicks_while_a_window_prepares_the_level` (thread preparation); `loading_screen_sample_play_check_switches_six_frames_after_the_request` | Runtime rules: `scene_load_tests.rs` (`rot-behavior`). Load time and the GPU upload hitch in a real window: manual |
| `content/localization` | `localization_sample_switches_its_menu_between_two_languages`; `localization_sample_fills_a_name_and_a_plural_in_each_language` | Japanese text needs a CJK font added under Game Fonts; none is committed. Machine-font measure: `cjk_text_measures_as_glyphs_with_a_machine_font` (`rot-app`) |
| `content/material-instances` | `material_instances_sample_draws_the_resolved_copies_of_its_instance_files` | `the_material_instances_sample_shader_compiles_and_declares_wear` (`rot-editor`) |
| `content/navigation` | `navigation_sample_patrols_between_its_goals_around_the_walls`; `the_navigation_sample_outlines_as_play_does_after_its_first_path` (`rot-behavior`); `navigation_slow_ground_sample_walks_to_the_nearer_goal_round_the_mud` (slow-ground scene); `navigation_sliding_gate_sample_goes_round_the_gate_and_arrives` (sliding-gate scene) | |
| `content/nested-prefabs` | `nested_prefabs_sample_lantern_edit_reaches_both_stalls` (`rot-editor`; also checks the Blue Stall Prefab Variant's tints) | Play has no scripts; the prefabs resolve in builds through `a_built_scene_contains_the_current_inner_prefab` and `a_built_scene_contains_a_prefab_variant_with_the_current_base` (`rot-editor`) |
| `content/net-session` | `two_players_host_join_and_see_each_others_capsule_follow`; `net_sample_walker_follows_the_host_and_the_rooms_change_together` (second room, walker, object message; 127.0.0.1) | Two machines on a LAN: manual |
| `content/particle-collision` | `collision_sample_keeps_its_sparks_above_the_floor`; `brazier_sample_plays_its_flame_sheet_and_spins_trailed_sparks`; `fireworks_sample_bursts_after_the_rockets_lifetime_and_repeats` (fireworks scene: sub emitter burst, smoke with noise) | Textures are drawn by `make_textures.py`. Sheets, spin and trails: GPU `particle_sheet_probe`, `particle_spin_probe`, `particle_trail_probe` (`rot-render`) |
| `content/platformer-2d` | `platformer_2d_sample_lands_runs_jumps_onto_a_platform_and_takes_a_coin`; `platformer_2d_camera_follows_inside_the_level_bounds_and_the_back_room_shows_its_camera` (2D follow with bounds and the Back Room's Camera Area, also replayed in editor Play's engine); `platformer_2d_runner_stands_idle_and_runs_moving_the_same_in_the_player_and_editor_play` (the runner's idle and run clips, tick by tick in both) | Follow and area rules: `runtime_follow_2d_tests.rs`, `runtime_camera_area_tests.rs` (`rot-behavior`). Clip stepping: `sprite_clip_tests.rs` (`rot-behavior`). Inspector and MCP: `camera_follow_2d_tests.rs`, `camera_area_tests.rs`, `component_sprite_tests.rs` (`rot-editor`) |
| `content/post-volumes` | `post_volumes_sample_changes_the_look_as_the_camera_enters_the_hall` | GPU `post_process_volume_gpu_probe` (`rot-render`) |
| `content/ragdoll` | ★ `ragdoll_sample_runner_goes_limp_and_comes_to_rest_on_the_track` | Runtime: `ragdoll_tests.rs` (`rot-behavior`); Create Ragdoll: `component_ragdoll_tests.rs` (`rot-editor`). Pile appearance: manual |
| `content/retarget` | `retarget_sample_points_both_characters_limbs_the_same_way` (the player and editor Play's behaviour engine) | Mannequin and scene are generated by `make_sample.py`. Bake and import: `glb_retarget_tests.rs`, `retarget_import_tests.rs` (`rot-assets`); Inspector, Undo and MCP: `component_model_retarget.rs` (`rot-editor`). Humanoid list and Play: `scripts/ui_drive.py` screenshots (P5B-198) |
| `content/ribbons` | `ribbons_sample_draws_the_retargeted_beam_and_the_runner_trail` | GPU `ribbon_gpu_probe` (`rot-render`) |
| `content/root-motion` | `root_motion_sample_walks_its_route_from_the_clip_and_stops_at_the_wall`, `root_motion_directions_sample_blends_on_two_parameters_with_breathing_added` | Model, script and both scenes are generated by `make_walker.py`. Runtime: `root_motion_tests.rs` (`rot-behavior`) |
| `content/runner-wave` | ★ `runner_wave_sample_masks_the_wave_to_the_right_arm` | Skinned appearance: manual |
| `content/screen-color` | ★ `screen_color_sample_switch_asks_for_the_stock_view`, `screen_color_sample_outline_reads_neighbours_and_time_then_switches` | The scene load itself is the generic catalog route. Shader: GPU `screen_color_gpu_probe`; `screen_color_accepts_sample_and_reemits_one_function`, `screen_color_outline_sample_takes_time_and_four_taps` (`rot-render`) |
| `content/script-calls` | `script_calls_sample_lever_opens_the_door_and_the_camera_keeps_up` (also runs a Play Check of the same eight seconds) | Calls, errors, rollback and `on_late_update`: `lua_script_calls_tests.rs` (`rot-behavior`). Seen in an editor window: manual |
| `content/script-layout` | `script_layout_sample_drones_walk_and_fly_and_replay_the_same` | Layout parsing and Play ignoring it: `script_layout_tests.rs` (`rot-behavior`). Groups, tips, conditions and MCP rows: `script_layout_tests.rs` (`rot-editor`). Tooltips seen by a person: manual |
| `content/shutter-puzzle` | `shutter_puzzle_sensor_lifts_the_three_shutters_in_order` (`rot-behavior`) | |
| `content/signal-run` | ★ `signal_run_sample_directs_its_cameras_at_each_cue` | Editor preview at cue times: `timeline_shot_inspection_follows_a_guarded_cut_edit_and_undo` (`rot-editor`) |
| `content/stacked-floors` | `stacked_floors_sample_walks_under_the_bridge_crosses_it_and_climbs_to_the_upper_floor` (also runs its saved Play Check); `stacked_floors_saved_check_passes_on_current_content` (`rot-editor`) | Walkable Ground on both levels: `scripts/ui_drive.py` screenshot (P5B-193) |
| `content/sprites` | `sheet_sample_plays_its_runner_and_keeps_the_frame_over_the_disc` | Overlap scene: `the_sprites_sample_draws_two_blended_sprites_with_the_disc_in_front` (`rot-scene`) |
| `content/terrain` | `terrain_sample_holds_a_ball_and_a_walking_agent_on_its_hills`; `terrain_sample_buoy_rises_and_falls_on_the_pond_waves` | |
| `content/timeline` | `timeline_sample_raises_its_lift_and_door_and_carries_the_ball` (also the trimmed chime, the walker's stateless jump clip and the door's Overshoot curve); `timeline_sample_door_overshoots_the_same_in_editor_play_and_the_player` | Editor Timeline tests and `a_built_player_includes_a_clip_only_a_timeline_plays` (`rot-editor`). Bars and posed model: `scripts/ui_drive.py` screenshots (P5B-210); Curves view and key curve plot (P5B-211) |
| `content/timeline-files` | `timeline_files_sample_two_scenes_bind_one_file_and_both_move` (bakes the file itself; allows a 1e-4 pose difference) | Play Check: `a_play_check_on_a_scene_that_binds_a_timeline_file_passes`; editor file tests in `component_timeline_file_tests.rs` (`rot-editor`). Light and camera cuts: manual |
| `content/two-bone-ik` | ★ `two_bone_ik_sample_keeps_the_hand_on_the_swinging_lever` | Runtime: `two_bone_ik_tests.rs` (`rot-behavior`). Skinned appearance: manual |
| `content/two-players` | `two_players_sample_moves_each_player_with_its_own_pad_and_replays_the_same`, `two_players_sample_reads_two_pads_from_one_native_frame` | Saved Play Check: `two_players_saved_check_passes_on_current_content` (`rot-editor`). Slots: `pads_tests.rs` (`rot-scene`), `lua_gamepad_tests.rs` (`rot-behavior`). Two real pads: manual |
| `content/vehicle` | ★ `vehicle_sample_buggy_drives_over_the_bumps_and_ramp_to_the_finish` | Runtime: `vehicle_tests.rs` (`rot-behavior`). Wheel look and keys/gamepad feel: manual |
| `content/ui-input` | `input_sample_greets_the_typed_name_and_welcomes_on_enter` | |
| `content/ui-layout` | `layout_sample_stacks_its_menu_and_its_icons` | |
| `content/ui-scroll` | `scroll_sample_lists_twelve_saves_in_a_box_that_shows_five` | |
| `content/ui-slider` | ★ `ui_slider_sample_shows_and_applies_the_music_volume` | |
| `content/ui-toggle` | `toggle_sample_mutes_and_restores_sound` | |
| `content/visual-script` | `visual_script_sample_opens_the_gate_and_turns_the_fan` | |
| `content/waypoints` | `waypoints_sample_visits_its_listed_stops_in_order_and_replays_the_same` | List of object references: `component_script_list_tests.rs` (`rot-scene`), `script_list_tests.rs` (`rot-behavior`). Editing the list in the Inspector: `component_declared_properties.rs` tests (`rot-editor`) |

## Projects without a Play test

| Project | Kind | Route |
| --- | --- | --- |
| `content/auto-lod` | Render sample, nothing moves | `the_auto_lod_sample_generates_the_levels_its_scene_uses` (`rot-assets`); GPU `shader_rejection_preserves_renderable_pipeline` (calls `mesh_lod::verify_sample`, `rot-render`). Model and scene are generated by `make_sample.py`. Appearance: manual |
| `content/foliage` | Render sample, nothing moves | `foliage_draw_and_capture_keep_one_selectable_owner_and_stable_rows` (`rot-render`); editor brush tests in `component_foliage.rs`. Appearance: manual |
| `content/hdri-sky` | Render sample, nothing moves | No test reads the sample. The feature has GPU `hdri_sky_gpu_probe` on a synthetic image. Appearance: manual |
| `content/modular-kit` | Render sample, nothing moves | `modular_kit_sample_draws_one_group_per_mesh_and_every_piece_is_static` (`rot-render`); draw-call workload for `rot-render --benchmark --scene`; release bake timing `baked_lighting_sample_bake_times` (`rot-render`). Meshes, palette and scene are generated by `make_kit.py`. Appearance: manual |
| `content/material-shader` | Render sample, shaders animate | `the_sample_scene_carries_a_function_that_passes_the_contract` (`rot-render`); `rot-editor` material tests read its WGSL. Appearance: manual |
| `content/unlit-materials` | Render sample, nothing moves | `rot-editor` material tests in `component_material.rs`, `material_parameters.rs`, `material_shader_textures.rs` |
| `arrangement.scene.json`, `content/scene.json` | Static three-mesh scenes for tools | `tracked_examples_read_canonically_and_legacy_scenes_migrate` (`rot-scene`); manual `scripts/ui_drive.py`, `mcp_smoke.py`, `measure_budgets.py` |
| `content/scene.wgsl`, `content/screen-color.wgsl`, `content/meshes` | Shader and mesh fixtures for the root content | `rot-render` shader tests; `scripts/tests/test_package_app.py` |
| `vertex-colors` | glTF import fixtures | `rot-assets` `glb_catalog`, `glb_unlit`, `glb_emissive` tests; `rot-editor` thumbnail and placement tests |
| `logistics.scenario.json` | Retired logistics v1 scenario | Nothing reads it; `rot-scene` rejects the format. A removal candidate |
