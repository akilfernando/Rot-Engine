//! Menus, the toolbar, and the status bar around the docked editor.
use super::*;
use crate::behavior_worker::Operation;
use crate::console::Level;
#[cfg(any(target_os = "linux", windows))]
use crate::ui_kit::tokens::*;

const COMPACT_WIDTH: f32 = 1_100.0;
const TOOL_ACTIONS: [(Icon, Action); 4] = [
    (Icon::Select, Action::SelectTool),
    (Icon::Move, Action::Move),
    (Icon::Rotate, Action::Rotate),
    (Icon::Scale, Action::Scale),
];

impl ComponentWorkspace {
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui, blocked: bool, transform_active: bool) {
        let palette = editor_theme::colors(ui);
        let panel = egui::Panel::top("component_menu")
            .frame(egui::Frame::side_top_panel(ui.style()).fill(palette.background));
        panel.show(ui, |ui| {
            if transform_active {
                ui.disable();
            }
            egui::MenuBar::new().ui(ui, |ui| {
                let menu = editor_theme::text_menu(ui, Text::ComponentFileMenu.plain(), |ui| {
                    self.menu_action(ui, Action::New);
                    self.menu_action(ui, Action::Open);
                    self.menu_action(ui, Action::OpenBeside);
                    ui.add_enabled_ui(self.prefab_stage.is_none(), |ui| self.open_recent_menu(ui));
                    self.menu_action(ui, Action::Save);
                    self.menu_action(ui, Action::SaveAs);
                    if !self.open_scenes.is_empty() {
                        self.menu_action(ui, Action::SaveAllScenes);
                    }
                    ui.separator();
                    self.menu_action(ui, Action::NewProject);
                    self.menu_action(ui, Action::OpenProject);
                    #[cfg(any(target_os = "linux", windows))]
                    {
                        ui.separator();
                        self.menu_action(ui, Action::Export);
                        self.menu_action(ui, Action::BuildAndRun);
                    }
                    ui.separator();
                    self.menu_action(ui, Action::Quit);
                });
                tutorial::mark(ui, Text::ComponentFileMenu.plain(), &menu);
                let menu = editor_theme::text_menu(ui, Text::ComponentEditMenu.plain(), |ui| {
                    self.menu_action(ui, Action::Undo);
                    self.menu_action(ui, Action::Redo);
                    ui.separator();
                    ui.add_enabled_ui(!blocked && !self.selection.is_empty(), |ui| {
                        self.menu_action(ui, Action::Cut);
                        self.menu_action(ui, Action::Copy);
                    });
                    ui.add_enabled_ui(!blocked && self.object_clip.is_some(), |ui| {
                        self.menu_action(ui, Action::Paste);
                    });
                    ui.separator();
                    ui.add_enabled_ui(self.selected_index.is_some(), |ui| {
                        self.menu_action(ui, Action::Duplicate);
                    });
                    let named = self.selected_index.is_some() || self.folder().is_some();
                    ui.add_enabled_ui(named, |ui| {
                        self.menu_action(ui, Action::Rename);
                        self.menu_action(ui, Action::Delete);
                    });
                    ui.separator();
                    self.menu_action(ui, Action::SelectAll);
                    ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                        self.menu_action(ui, Action::Frame);
                    });
                    self.menu_action(ui, Action::FindObjects);
                    self.menu_action(ui, Action::FindProperties);
                    ui.separator();
                    self.menu_action(ui, Action::Play);
                    self.menu_action(ui, Action::Simulate);
                    self.menu_action(ui, Action::Pause);
                    self.menu_action(ui, Action::Step);
                    self.play_from_view_menu_item(ui, Action::PlayFromSceneView);
                    self.apply_play_values_menu_item(ui, Action::ApplyPlayValues);
                    self.menu_action(ui, Action::MuteGameAudio);
                    ui.menu_button(Text::DebuggerMenu.plain(), |ui| {
                        let (go_on, step, stop) = self.debugger_commands();
                        for (enabled, action) in [
                            (go_on, Action::DebugContinue),
                            (step, Action::DebugStep),
                            (step, Action::DebugStepInto),
                            (step, Action::DebugStepOut),
                            (stop, Action::DebugStop),
                        ] {
                            ui.add_enabled_ui(!blocked && enabled, |ui| {
                                self.menu_action(ui, action);
                            });
                        }
                    });
                    ui.separator();
                    self.menu_action(ui, Action::ProjectSettings);
                    self.menu_action(ui, Action::InputActions);
                    ui.add_enabled_ui(!blocked && self.can_clear_play_save_data(), |ui| {
                        self.menu_action(ui, Action::ClearPlaySaveData);
                    });
                    self.menu_action(ui, Action::Preferences);
                    ui.separator();
                    if ui
                        .add_enabled(
                            !blocked
                                && !self.authored_edit_pending()
                                && self.prefab_stage.is_none(),
                            egui::Button::new(Text::SceneDisplay.plain()),
                        )
                        .clicked()
                    {
                        self.begin_display();
                        ui.close();
                    }
                    self.menu_action(ui, Action::CommandPalette);
                });
                tutorial::mark(ui, Text::ComponentEditMenu.plain(), &menu);
                let menu = editor_theme::text_menu(ui, Text::ComponentAssetsMenu.plain(), |ui| {
                    #[cfg(any(target_os = "linux", windows))]
                    ui.add_enabled_ui(!blocked && self.can_pick_asset_files(), |ui| {
                        self.menu_action(ui, Action::ImportAsset);
                    });
                    #[cfg(target_os = "linux")]
                    ui.add_enabled_ui(
                        !blocked
                            && self.package_job.is_none()
                            && self.asset_import.is_none()
                            && self.ai_asset_write.is_none(),
                        |ui| {
                            self.menu_action(ui, Action::ExportPackage);
                            self.menu_action(ui, Action::ImportPackage);
                        },
                    );
                    #[cfg(any(target_os = "linux", windows))]
                    ui.add_enabled_ui(
                        !blocked
                            && if cfg!(windows) {
                                self.can_start_asset_creation()
                            } else {
                                self.asset_import.is_none() && self.ai_asset_write.is_none()
                            },
                        |ui| {
                            let create = ui.menu_button(Text::ComponentCreate.plain(), |ui| {
                                #[cfg(target_os = "linux")]
                                if ui.button(Text::AssetNewFolderCommand.plain()).clicked() {
                                    self.asset_browser.open_new_folder();
                                    ui.close();
                                }
                                let project = self
                                    .startup_project
                                    .as_ref()
                                    .ok()
                                    .filter(|_| self.can_start_asset_creation());
                                let template = super::asset_panel::script_creation_items(
                                    ui,
                                    project.is_some(),
                                );
                                if let (Some(project), Some(template)) = (project, template) {
                                    let folder = self.asset_browser.import_folder();
                                    self.asset_browser
                                        .queue_new_script(project, folder, template);
                                }
                                if ui
                                    .add_enabled(
                                        self.session.path().is_some(),
                                        egui::Button::new(Text::PlayTest.plain()),
                                    )
                                    .on_hover_text(Text::PlayTestCreateTip.plain())
                                    .on_disabled_hover_text(Text::PlayTestNeedsScene.plain())
                                    .clicked()
                                {
                                    self.create_play_test();
                                    ui.close();
                                }
                                if ui.button(Text::AssetNewMaterial.plain()).clicked() {
                                    self.queue_material_dialog(
                                        self.asset_browser.import_folder(),
                                        None,
                                    );
                                    ui.close();
                                }
                                #[cfg(target_os = "linux")]
                                if ui.button(Text::AssetNewAnimationClip.plain()).clicked() {
                                    self.asset_browser.open_new_animation_clip(
                                        self.asset_browser.import_folder(),
                                    );
                                    ui.close();
                                }
                                #[cfg(target_os = "linux")]
                                if ui.button(Text::AssetNewMaterialFunction.plain()).clicked() {
                                    self.asset_browser.open_new_material_function(
                                        self.asset_browser.import_folder(),
                                    );
                                    ui.close();
                                }
                                #[cfg(target_os = "linux")]
                                if ui.button(Text::AssetNewPhysicsMaterial.plain()).clicked() {
                                    self.asset_browser.open_new_physics_material(
                                        self.asset_browser.import_folder(),
                                    );
                                    ui.close();
                                }
                                #[cfg(target_os = "linux")]
                                if ui.button(Text::AssetNewSpriteAtlas.plain()).clicked() {
                                    self.asset_browser
                                        .open_new_sprite_atlas(self.asset_browser.import_folder());
                                    ui.close();
                                }
                                let parent = self
                                    .selected_material_file()
                                    .filter(|(id, _, _)| self.material_resolved.contains_key(id));
                                if ui
                                    .add_enabled(
                                        parent.is_some(),
                                        egui::Button::new(Text::AssetNewMaterialInstance.plain()),
                                    )
                                    .on_disabled_hover_text(
                                        Text::AssetMaterialInstanceNeedsParent.plain(),
                                    )
                                    .clicked()
                                {
                                    if let Some((id, source, name)) = parent {
                                        let folder =
                                            std::path::Path::new(&source).parent().map_or_else(
                                                || "Assets".into(),
                                                std::path::Path::to_path_buf,
                                            );
                                        self.queue_material_dialog(folder, Some((id, name)));
                                    }
                                    ui.close();
                                }
                                #[cfg(any(target_os = "linux", windows))]
                                {
                                    let image = self.asset_browser.terrain_image();
                                    if ui
                                        .add_enabled(
                                            image.is_some(),
                                            egui::Button::new(Text::AssetTerrainFromImage.plain()),
                                        )
                                        .on_disabled_hover_text(
                                            Text::AssetTerrainNeedsImage.plain(),
                                        )
                                        .clicked()
                                    {
                                        if let Some(image) = image {
                                            self.asset_browser.create_terrain(image);
                                        }
                                        ui.close();
                                    }
                                }
                                #[cfg(target_os = "linux")]
                                if ui
                                    .button(Text::AssetLuaCompletionFiles.plain())
                                    .on_hover_text(Text::AssetLuaCompletionHover.plain())
                                    .clicked()
                                {
                                    self.create_lua_completion_files();
                                    ui.close();
                                }
                            });
                            tutorial::mark(ui, Text::ComponentCreate.plain(), &create.response);
                        },
                    );
                    #[cfg(any(target_os = "linux", windows))]
                    ui.add_enabled_ui(!blocked, |ui| self.menu_action(ui, Action::RefreshAssets));
                    self.menu_action(ui, Action::FindContent);
                    #[cfg(any(target_os = "linux", windows))]
                    ui.add_enabled_ui(!blocked && self.selected_uses_asset().is_some(), |ui| {
                        self.menu_action(ui, Action::FindUses)
                    })
                    .response
                    .on_disabled_hover_text(Text::ProjectUsesSelectAsset.plain());
                    #[cfg(any(target_os = "linux", windows))]
                    ui.add_enabled_ui(
                        !blocked && self.can_attach_selected_asset_to_agent(),
                        |ui| {
                            self.menu_action(ui, Action::AttachAssetToAgent);
                        },
                    );
                });
                tutorial::mark(ui, Text::ComponentAssetsMenu.plain(), &menu);
                editor_theme::text_menu(ui, Text::ComponentObjectMenu.plain(), |ui| {
                    self.create_menu(ui);
                    if self.can_create_foliage() {
                        ui.add_enabled_ui(!blocked, |ui| {
                            self.menu_action(ui, Action::CreateFoliage)
                        });
                    }
                    if self.can_paint_foliage() {
                        ui.add_enabled_ui(!blocked, |ui| {
                            self.menu_action(ui, Action::PaintFoliage)
                        });
                    }
                    ui.add_enabled_ui(
                        !blocked && !self.authored_edit_pending() && !self.runtime.in_play_mode(),
                        |ui| self.menu_action(ui, Action::GameUi),
                    );
                    ui.separator();
                    ui.add_enabled_ui(!blocked && !self.selection.is_empty(), |ui| {
                        self.menu_action(ui, Action::GroupSelection);
                    });
                    ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                        self.menu_action(ui, Action::PlaceSelectionOnGround);
                    });
                    ui.add_enabled_ui(
                        self.can_save_as_prefab(blocked) && self.selected_index.is_some(),
                        |ui| self.menu_action(ui, Action::SaveAsPrefab),
                    );
                    self.menu_action(ui, Action::SetGameCameraFromView);
                    for action in [Action::MoveToView, Action::AlignWithView] {
                        let refusal = self.view_move_refusal(action);
                        ui.add_enabled_ui(refusal.is_none(), |ui| {
                            self.menu_action(ui, action);
                        })
                        .response
                        .on_disabled_hover_text(refusal.map_or("", |reason| reason.plain()));
                    }
                    let by_name = self.hierarchy_by_name();
                    let objects = &self.session.scene().objects;
                    if let Some(index) = objects
                        .iter()
                        .position(|object| self.selection.contains(&object.id))
                    {
                        if let Some(destination) = sibling_move_items(
                            ui,
                            self.session.scene(),
                            index,
                            &self.selection,
                            by_name,
                        ) {
                            let id = objects[index].id.clone();
                            self.move_in_hierarchy(Some(&id), destination);
                        }
                    }
                    self.view_menu(ui);
                    ui.separator();
                    ui.add_enabled_ui(self.isolate_refusal().is_none(), |ui| {
                        self.menu_action(ui, Action::IsolateSelection);
                    });
                    ui.add_enabled_ui(self.isolating(), |ui| {
                        self.menu_action(ui, Action::ExitIsolation);
                    });
                    ui.separator();
                    self.menu_action(ui, Action::ExpandAll);
                    self.menu_action(ui, Action::CollapseAll);
                });
                // The Component menu acts on the selection; a locked Inspector
                // draft may belong to another object.
                let menu_enabled = self.can_add_components(blocked) && !self.inspector_detached();
                ui.add_enabled_ui(menu_enabled, |ui| {
                    if let Some(kind) = self.draft.as_ref().and_then(|draft| {
                        self.component_menu_picker.show_with_label(
                            ui,
                            Text::ComponentMenu,
                            draft,
                            self.assets.as_ref(),
                        )
                    }) {
                        self.add_component(kind);
                    } else if let Some(action) = self.component_menu_picker.take_tool() {
                        self.command_from_ui(ui.ctx(), action);
                    } else if self.draft.is_none() {
                        ui.add_enabled(
                            false,
                            egui::Button::new(Text::ComponentMenu.plain()).frame(false),
                        );
                    }
                });
                editor_theme::text_menu(ui, Text::ComponentToolsMenu.plain(), |ui| {
                    self.editor_scripts_menu(ui, blocked);
                    ui.separator();
                    self.menu_action(ui, Action::ReloadEditorScripts);
                    #[cfg(any(target_os = "linux", windows))]
                    {
                        ui.separator();
                        ui.add_enabled_ui(!blocked, |ui| {
                            self.menu_action(ui, Action::BakeLightProbes);
                            self.menu_action(ui, Action::BakeLighting);
                        });
                        self.lighting_bake_settings(ui, blocked);
                    }
                });
                editor_theme::text_menu(ui, Text::ComponentWindowMenu.plain(), |ui| {
                    self.window_panel_items(ui);
                    ui.separator();
                    self.menu_action(ui, Action::NextPanel);
                    self.menu_action(ui, Action::PreviousPanel);
                    if self.maximize_menu_item(ui) {
                        self.command_from_ui(ui.ctx(), Action::MaximizePanel);
                    }
                    if self.pop_out_menu_item(ui, None) {
                        self.command_from_ui(ui.ctx(), Action::PopOutPanel);
                    }
                    self.menu_action(ui, Action::FocusRuntime);
                    ui.separator();
                    #[cfg(any(unix, windows))]
                    self.menu_action(ui, Action::AiConnection);
                    self.menu_action(ui, Action::MusicComposer);
                    #[cfg(any(target_os = "linux", windows))]
                    self.menu_action(ui, Action::RenderSequence);
                    self.menu_action(ui, Action::PlayChecks);
                    self.menu_action(ui, Action::RunAllPlayChecks);
                    self.menu_action(ui, Action::RecoveryCheckpoints);
                    self.runtime.play_options_menu(
                        ui,
                        blocked,
                        self.assets.as_ref(),
                        Some(&self.workspace.prefs.external_editor),
                    );
                    ui.separator();
                    self.layout_menu(ui, Text::Layouts);
                });
                let help_menu =
                    editor_theme::text_menu(ui, Text::ComponentHelpMenu.plain(), |ui| {
                        self.menu_action(ui, Action::Documentation);
                        self.menu_action(ui, Action::Tutorials);
                        self.menu_action(ui, Action::AuthoringGuides);
                        self.menu_action(ui, Action::KeyboardShortcuts);
                        self.runtime.game_controls_menu_item(ui);
                        self.menu_action(ui, Action::About);
                    });
                self.runtime.input_help_menu_response(&help_menu);
                let marker = if self.session.is_dirty() { "*" } else { "" };
                let label = self
                    .path
                    .file_name()
                    .and_then(|file| file.to_str())
                    .and_then(|file| file.strip_suffix(".scene.json"))
                    .unwrap_or(&self.session.scene().id);
                let project = project_directory(&self.path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(Text::Project.plain());
                let branch = self
                    .version_control
                    .status()
                    .filter(|status| !status.branch.is_empty() && self.prefab_stage.is_none())
                    .map_or(String::new(), |status| format!(" ({})", status.branch));
                let back = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (context, name, back) = if let Some(stage) = &self.prefab_stage {
                            let back = ui
                                .add_enabled(
                                    !blocked && !self.authored_edit_pending(),
                                    egui::Button::new(Text::PrefabBack.plain()),
                                )
                                .on_hover_text(Text::PrefabBack.plain());
                            editor_theme::paint_focus_ring(ui, &back);
                            (Text::PrefabMode.plain(), stage.name(), back.clicked())
                        } else {
                            (project, label, false)
                        };
                        let mut text = egui::text::LayoutJob::default();
                        let project_format = egui::TextFormat::simple(
                            egui::FontId::proportional(TEXT_SMALL),
                            palette.secondary,
                        );
                        let scene_format = egui::TextFormat::simple(
                            crate::ui_kit::semibold(TEXT_SMALL),
                            palette.text,
                        );
                        text.append(context, 0.0, project_format.clone());
                        text.append(&branch, 0.0, project_format.clone());
                        text.append(" / ", 0.0, project_format);
                        text.append(name, 0.0, scene_format.clone());
                        text.append(marker, 0.0, scene_format);
                        let mut tip = format!("{context}{branch} / {name}{marker}");
                        if self.session.only_refreshed() {
                            tip = format!("{tip}\n{}", Text::PrefabRefreshTip.plain());
                        }
                        ui.add(egui::Label::new(text).truncate()).on_hover_text(tip);
                        back
                    })
                    .inner;
                if back {
                    self.request_prefab_stage_exit(None);
                }
            });
        });
    }

    fn open_recent_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(Text::OpenRecentScenes.plain(), |ui| {
            let recent = &self.workspace.prefs.recent;
            if recent.is_empty() {
                ui.weak(Text::NoRecentScenes.plain());
            }
            for path in recent {
                let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let label = file.strip_suffix(".scene.json").unwrap_or(file);
                if ui
                    .add_enabled(path != &self.path, egui::Button::new(label))
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    self.open_path = Some(path.to_string_lossy().into_owned());
                    self.open_focused = false;
                    self.error = None;
                    ui.close();
                }
            }
        });
    }

    pub(super) fn can_add_components(&self, blocked: bool) -> bool {
        !blocked
            && self.draft.is_some()
            && (!self.runtime.in_play_mode() || self.edit_scene_during_play)
    }

    pub(super) fn main_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
        transform_active: bool,
        ai: Option<&crate::scene_editor::ai_indicator::AiStatus>,
    ) {
        let assets_loading = self.assets_loading();
        let palette = editor_theme::colors(ui);
        egui::Panel::top("component_play")
            .frame(egui::Frame::new().fill(palette.chrome))
            .exact_size(TOOLBAR_HEIGHT)
            .show(ui, |ui| {
                if transform_active {
                    ui.disable();
                }
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), TOOLBAR_HEIGHT),
                    egui::Sense::hover(),
                );
                let part = |left: f32, right: f32, id| {
                    egui::UiBuilder::new()
                        .id_salt(id)
                        .max_rect(egui::Rect::from_min_max(
                            egui::pos2(left, rect.top()),
                            egui::pos2(right, rect.bottom()),
                        ))
                        .layout(egui::Layout::left_to_right(egui::Align::Center))
                };
                let playback_width = 5.0 * CONTROL_HEIGHT + 4.0 * SPACE_XS;
                let playback_left = rect.center().x - playback_width / 2.0;
                let playback_right = rect.center().x + playback_width / 2.0;
                let playback_well = egui::Rect::from_center_size(
                    rect.center(),
                    egui::vec2(playback_width + SPACE_S, CONTROL_HEIGHT + SPACE_XS),
                );
                ui.painter().rect(
                    playback_well,
                    RADIUS_MENU,
                    palette.background,
                    egui::Stroke::new(1.0, palette.divider),
                    egui::StrokeKind::Inside,
                );
                ui.scope_builder(part(rect.left() + SPACE_S, playback_left, "tools"), |ui| {
                    ui.add_enabled_ui(!blocked && !self.runtime.in_play_mode(), |ui| {
                        if rect.width() < COMPACT_WIDTH {
                            let overflow = egui::containers::menu::MenuButton::new("»")
                                .ui(ui, |ui| {
                                    self.tool_actions_menu(ui);
                                    ui.separator();
                                    self.transform_options(ui);
                                })
                                .0
                                .on_hover_text(Text::ToolbarOverflow.plain());
                            editor_theme::paint_focus_ring(ui, &overflow);
                        } else {
                            ui.spacing_mut().item_spacing.x = SPACE_XS;
                            for (icon, action) in TOOL_ACTIONS {
                                if icon
                                    .button(
                                        ui,
                                        true,
                                        Some(self.tool_selected(action)),
                                        action.label(),
                                        &self.workspace.shortcut_hint(action),
                                    )
                                    .clicked()
                                {
                                    self.command(action);
                                }
                            }
                            ui.separator();
                            self.transform_options(ui);
                        }
                    });
                });
                #[cfg(any(target_os = "linux", windows))]
                let players = self.play_players_choice();
                #[cfg(any(target_os = "linux", windows))]
                self.runtime.set_play_players(players);
                #[cfg(any(target_os = "linux", windows))]
                let mute_extra = self.workspace.prefs.mute_extra_players;
                #[cfg(any(target_os = "linux", windows))]
                let conditions = self.play_connection_choice().conditions();
                #[cfg(any(target_os = "linux", windows))]
                self.runtime.set_net_conditions(conditions);
                // Play keeps the scenes it started with when it restarts.
                if !self.runtime.in_play_mode() {
                    let parts = self.open_scenes.play_parts();
                    self.runtime.set_open_parts(parts);
                }
                let ctx = ui.ctx().clone();
                ui.scope_builder(part(playback_left, playback_right, "playback"), |ui| {
                    self.runtime.controls_for_source(
                        ui,
                        RuntimeSource::Components(
                            &self.session,
                            self.startup_project
                                .as_ref()
                                .ok()
                                .map(|project| (project, self.path.as_path())),
                            &self.input_action_map,
                        ),
                        RUNTIME_GENERATION,
                        blocked
                            || self.prefab_stage.is_some()
                            || assets_loading
                            || transform_active
                            || self.inspector_scrub.is_some(),
                        self.assets.as_ref(),
                        Some(&self.workspace),
                        |operation, entering_play, simulate| {
                            self.sound_audition.stop();
                            self.music_composer.stop();
                            if operation == Operation::Play && entering_play {
                                self.console.begin_play();
                                // With Players above 1, Play (or its
                                // restart) starts the other players afresh.
                                #[cfg(any(target_os = "linux", windows))]
                                if players > 1 && !simulate {
                                    super::component_play_players::start(
                                        &mut self.extra_players,
                                        &mut self.console,
                                        players,
                                        mute_extra,
                                        conditions,
                                        &self.session,
                                        self.startup_project.as_ref().ok(),
                                        &self.path,
                                        self.assets.as_ref(),
                                        &ctx,
                                    );
                                    if !self.open_scenes.is_empty() {
                                        self.console.push(
                                            crate::console::Level::Warning,
                                            Text::PlayPlayers.plain(),
                                            Text::PlayExtraPlayersBeside.plain(),
                                        );
                                    }
                                }
                            }
                        },
                    );
                });
                #[cfg(any(target_os = "linux", windows))]
                {
                    self.update_extra_players();
                    let left = playback_right + SPACE_S;
                    ui.scope_builder(part(left, left + 192.0, "players"), |ui| {
                        self.play_players_control(ui);
                    });
                }
                #[cfg(not(any(target_os = "linux", windows)))]
                let _ = ctx;
                let layout_width = 140.0;
                let right = rect.right() - SPACE_S;
                #[cfg(any(target_os = "linux", windows))]
                let goal = self.agent_panel.goal.status();
                #[cfg(not(any(target_os = "linux", windows)))]
                let goal: Option<&str> = None;
                let indicator_width = if goal.is_some() {
                    4.5 * CONTROL_HEIGHT
                } else {
                    CONTROL_HEIGHT
                };
                let left = right - layout_width - indicator_width - SPACE_XS;
                ui.scope_builder(part(left, right, "workspace_controls"), |ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_XS;
                    ui.allocate_ui_with_layout(
                        egui::vec2(layout_width, TOOLBAR_HEIGHT),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let layout =
                                egui::containers::menu::MenuButton::new(Text::Layout.plain())
                                    .ui(ui, |ui| self.layout_items(ui))
                                    .0
                                    .on_hover_text(Text::Layouts.plain());
                            editor_theme::paint_focus_ring(ui, &layout);
                        },
                    );
                    #[cfg(any(unix, windows))]
                    if let Some(ai) = ai {
                        if ai
                            .indicator(
                                ui,
                                &self.workspace.shortcut_hint(Action::AiConnection),
                                self.workspace.prefs.animate_rot_logo,
                                goal,
                            )
                            .clicked()
                        {
                            self.command_from_ui(ui.ctx(), Action::AiConnection);
                        }
                    }
                    #[cfg(not(any(unix, windows)))]
                    let _ = ai;
                });
            });
    }

    /// Leave room for the bar before docking. Create its controls after the
    /// dock, so forward tab traversal reaches them after the editor panes.
    pub(super) fn reserve_status_bar(ui: &mut egui::Ui) -> egui::Rect {
        egui::Panel::bottom("component_status")
            .frame(egui::Frame::new().fill(editor_theme::colors(ui).background))
            .exact_size(CONTROL_HEIGHT + SPACE_XS)
            .show(ui, |ui| ui.max_rect())
            .inner
    }

    pub(super) fn log_frame_messages(&mut self) {
        self.console.drain_engine_log();
        for note in self.group_notes.take() {
            self.console
                .push(Level::Info, Text::ComponentScript.plain(), note);
        }
        let logs: Vec<_> = self.runtime.take_script_logs().collect();
        self.held_logs.extend(logs.into_iter().map(|log| (log, 0)));
        let playing = self.runtime.in_play_mode();
        while let Some((log, waited)) = self.held_logs.front() {
            // A log can arrive before the frame that shows a new object in a
            // loaded scene or placed prefab; wait a little for its name.
            const MAX_WAIT: u8 = 30;
            if playing
                && *waited < MAX_WAIT
                && log.object_id.starts_with("prefab-")
                && self.console_object_label(&log.object_id) == log.object_id
            {
                if let Some((_, waited)) = self.held_logs.front_mut() {
                    *waited += 1;
                }
                break;
            }
            let Some((log, _)) = self.held_logs.pop_front() else {
                break;
            };
            let level = match log.level {
                rot_behavior::ScriptLogLevel::Info => Level::Info,
                rot_behavior::ScriptLogLevel::Warning => Level::Warning,
            };
            self.console.push_entry(crate::console::Entry {
                level,
                source: Text::ComponentScript.plain(),
                // The engine's own messages, such as a command's reply, have no object.
                text: if log.object_id.is_empty() {
                    log.message.clone()
                } else {
                    format!(
                        "[{}] {}",
                        self.console_object_label(&log.object_id),
                        log.message
                    )
                },
                location: log.location.as_ref().map(|(source, line)| {
                    self.console_location(source, *line, self.runtime.project_script_source(source))
                }),
                fault: None,
                show_in_status: true,
                repeats: 1,
            });
        }
        let rename_error = self
            .hierarchy_rename
            .as_ref()
            .and_then(|draft| draft.error.as_deref());
        let diagnostic = self.runtime.diagnostic.as_ref();
        let project_source = self.runtime.project_error_source();
        let location = diagnostic.and_then(|error| {
            Some(self.console_location(error.source_id.as_deref()?, error.line?, project_source))
        });
        #[cfg(any(target_os = "linux", windows))]
        let fault = diagnostic
            .zip(project_source)
            .filter(|_| self.prefab_stage.is_none())
            .and_then(|(diagnostic, source)| {
                script_fault_origin(
                    self.document_epoch,
                    self.session.scene().id.as_str(),
                    self.runtime
                        .authored_fault_frame()
                        .map(|frame| frame.scene.id.as_str()),
                    diagnostic,
                    source,
                )
            });
        #[cfg(not(any(target_os = "linux", windows)))]
        let fault = None;
        let mut message =
            std::borrow::Cow::Borrowed(diagnostic.map_or("", |error| error.message.as_str()));
        if let Some((source, location)) = diagnostic
            .and_then(|error| error.source_id.as_deref())
            .zip(location.as_ref())
            .filter(|(source, location)| location.asset.is_some() || location.path != *source)
        {
            let generated = format!("rot/{source}:{}:", location.line);
            if message.contains(&generated) {
                message = std::borrow::Cow::Owned(message.replacen(
                    &generated,
                    &format!("{}:{}:", location.path, location.line),
                    1,
                ));
            } else if let Some(shortened) = shortened_chunk(&message, source, location.line) {
                // Lua shortens a long chunk name to "...<its end>".
                message = std::borrow::Cow::Owned(message.replacen(
                    &shortened,
                    &format!("{}:{}:", location.path, location.line),
                    1,
                ));
            }
        }
        self.console.observe_at(
            "script_error",
            Text::ComponentScript.plain(),
            Level::Error,
            &message,
            location,
            fault,
        );
        let prefab_error = self
            .prefab_feedback
            .as_ref()
            .map(|feedback| feedback.detail());
        for (slot, source, level, message) in [
            (
                "inspector",
                "Inspector",
                Level::Error,
                self.inspector_error.as_deref(),
            ),
            ("scene", "Scene", Level::Error, self.error.as_deref()),
            ("rename", "Hierarchy", Level::Error, rename_error),
            ("asset", "Assets", Level::Error, self.asset_error.as_deref()),
            ("prefab", "Assets", Level::Error, prefab_error),
            (
                "import_issue",
                "Assets",
                Level::Warning,
                (!self.asset_browser.issues.is_empty())
                    .then_some(Text::AssetImportsNeedAttention.plain()),
            ),
            (
                "light_limit",
                "Scene",
                Level::Warning,
                self.light_budget_exceeded()
                    .then_some(Text::ViewportLightLimit.plain()),
            ),
        ] {
            self.console
                .observe(slot, source, level, message.unwrap_or_default());
        }
        // Why a model that takes clips got no copies from a source.
        let retarget = self
            .assets
            .as_ref()
            .map(|store| {
                store
                    .models()
                    .flat_map(|model| &model.retarget_problems)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        self.console
            .observe("retarget", "Assets", Level::Warning, &retarget);
        #[cfg(any(target_os = "linux", windows))]
        {
            self.console.observe(
                "import",
                "Assets",
                Level::Error,
                self.asset_import_error.as_deref().unwrap_or_default(),
            );
        }
        #[cfg(any(target_os = "linux", windows))]
        {
            let build = self.build.status();
            self.console.observe_console_only(
                "build_result",
                Text::ComponentBuild.plain(),
                build.map_or(Level::Info, |(level, _)| level),
                build.map(|(_, line)| line).unwrap_or_default(),
            );
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        self.log_frame_messages();
        let palette = editor_theme::colors(ui);
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            egui::Stroke::new(1.0, palette.divider),
        );
        let inset = rect.shrink2(egui::vec2(SPACE_S, SPACE_XXS));
        let counts_left = (inset.right() - 104.0).max(inset.left());
        #[cfg(any(target_os = "linux", windows))]
        let (build_width, import_width, compact) = status_task_widths(
            counts_left - inset.left(),
            self.build.notice().is_some(),
            self.asset_worker_busy(),
        );
        #[cfg(any(target_os = "linux", windows))]
        let import_left = counts_left - import_width;
        #[cfg(any(target_os = "linux", windows))]
        let split = import_left - build_width;
        #[cfg(not(any(target_os = "linux", windows)))]
        let split = counts_left;
        let slot = |id, left, right| {
            egui::UiBuilder::new()
                .id_salt(id)
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(left, inset.top()),
                    egui::pos2(right, inset.bottom()),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center))
        };
        ui.scope_builder(slot("status_message", inset.left(), split), |ui| {
            ui.set_clip_rect(inset.with_max_x(split));
            if let Some(stop) = self.runtime.debug_snapshot() {
                ui.label(self.debugger_location(&stop));
            } else if let Some(recording) = self.runtime.recording_status() {
                ui.add(egui::Label::new(egui::RichText::new(recording).small()).truncate());
            } else if self.transform_tool.surface_armed {
                ui.label(Text::SurfaceSnapArmed.plain());
            } else if self.transform_tool.vertex_armed {
                ui.label(Text::VertexSnapArmed.plain());
            } else if self
                .prefab_feedback
                .as_ref()
                .is_some_and(|feedback| feedback.show(ui, &mut self.prefab_details_open))
            {
                self.prefab_feedback = None;
                self.prefab_details_open = false;
            } else if self.prefab_feedback.is_none() {
                if let Some(entry) = self.console.latest_status() {
                    match entry.level {
                        Level::Info => ui.add(
                            egui::Label::new(egui::RichText::new(entry.summary()).small())
                                .truncate(),
                        ),
                        Level::Warning => crate::ui_kit::status_warning(ui, entry.summary()),
                        Level::Error => crate::ui_kit::status_error(ui, entry.summary()),
                    }
                    .on_hover_text(&entry.text);
                }
            }
        });
        #[cfg(any(target_os = "linux", windows))]
        if split < import_left {
            ui.scope_builder(slot("status_build", split, import_left), |ui| {
                ui.set_clip_rect(inset.with_min_x(split).with_max_x(import_left));
                self.build.show_result_status(ui, compact);
            });
        }
        #[cfg(any(target_os = "linux", windows))]
        if import_left < counts_left {
            ui.scope_builder(slot("status_import", import_left, counts_left), |ui| {
                ui.set_clip_rect(inset.with_min_x(import_left).with_max_x(counts_left));
                use std::sync::atomic::Ordering;
                let batch = self.asset_batch.as_ref();
                let cancel = batch
                    .map(|batch| &batch.cancel)
                    .or(self.asset_import_cancel.as_ref());
                let cancelling = cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire));
                let status = match (batch, cancelling) {
                    (Some(_), true) => Text::AssetBatchCancelling.plain().to_owned(),
                    (Some(batch), false) => batch.status(),
                    (None, true) => Text::StatusImportCancelling.plain().to_owned(),
                    (None, false) => Text::ImportingAssets.plain().to_owned(),
                };
                if ui.available_width() >= 200.0 {
                    ui.add(egui::Spinner::new().size(ICON));
                }
                let reserved = if cancel.is_some() {
                    (if compact {
                        MIN_HIT
                    } else {
                        IMPORT_CANCEL_WIDTH
                    }) + ui.spacing().item_spacing.x
                } else {
                    0.0
                };
                crate::ui_kit::status_bar_label(ui, &status, palette.secondary, reserved)
                    .on_hover_text(&status);
                if let Some(cancel) = cancel {
                    let label = if batch.is_some() {
                        Text::AssetBatchCancel
                    } else {
                        Text::StatusCancelImport
                    }
                    .plain();
                    let button = ui
                        .add_enabled_ui(!cancelling, |ui| {
                            if compact {
                                crate::ui_kit::status_bar_icon(ui, "×", label)
                            } else {
                                ui.add(
                                    egui::Button::new(label)
                                        .min_size(egui::vec2(IMPORT_CANCEL_WIDTH, CONTROL_HEIGHT)),
                                )
                                .on_hover_text(label)
                            }
                        })
                        .inner
                        .on_disabled_hover_text(&status);
                    editor_theme::paint_focus_ring(ui, &button);
                    if button.clicked() {
                        cancel.store(true, Ordering::Release);
                    }
                }
            });
        }
        ui.scope_builder(
            slot("status_counts", inset.right() - 104.0, inset.right()),
            |ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                for (level, icon, label, active_color) in [
                    (Level::Warning, "⚠", Text::StatusWarnings, palette.warning),
                    (Level::Error, "×", Text::StatusErrors, palette.error),
                ] {
                    let count = self.console.count(level);
                    let color = if count > 0 {
                        active_color
                    } else {
                        palette.secondary
                    };
                    let text = egui::RichText::new(format!("{icon} {count}"))
                        .small()
                        .color(color);
                    let button = ui.add_sized(
                        [50.0, CONTROL_HEIGHT],
                        egui::Button::new(text).frame_when_inactive(false),
                    );
                    let description = format!("{} ({count})", label.plain());
                    button.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            button.enabled(),
                            &description,
                        )
                    });
                    editor_theme::paint_focus_ring(ui, &button);
                    if button.on_hover_text(description).clicked() {
                        self.show_pane(Pane::Console, true);
                        ui.ctx().request_repaint();
                    }
                }
            },
        );
    }

    fn tool_actions_menu(&mut self, ui: &mut egui::Ui) {
        for (_, action) in TOOL_ACTIONS {
            self.menu_action(ui, action);
        }
    }

    fn tool_selected(&self, action: Action) -> bool {
        match action {
            Action::SelectTool => {
                !self.transform_tool.enabled && self.collider_tool.mode().is_none()
            }
            Action::Move => {
                self.transform_tool.enabled && self.transform_tool.tool == Tool::Translate
            }
            Action::Rotate => {
                self.transform_tool.enabled && self.transform_tool.tool == Tool::Rotate
            }
            Action::Scale => self.transform_tool.enabled && self.transform_tool.tool == Tool::Scale,
            _ => false,
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
fn script_fault_origin<'a>(
    document_epoch: u64,
    scene_id: &'a str,
    runtime_scene: Option<&str>,
    diagnostic: &rot_behavior::Diagnostic,
    source: &'a crate::scene_editor::script_assets::ProjectSource,
) -> Option<crate::console::ScriptFaultOrigin<'a>> {
    if runtime_scene != Some(scene_id)
        || diagnostic.code != rot_behavior::DiagnosticCode::Runtime
        || diagnostic.source_hash.as_deref() != Some(source.accepted_hash.as_str())
    {
        return None;
    }
    Some(crate::console::ScriptFaultOrigin {
        document_epoch,
        scene_id,
        source,
        line: diagnostic.line?,
    })
}

/// Which groups of the viewport's Tools menu can be chosen now.
pub(super) struct ToolMenuEnabled {
    pub tools: bool,
    pub surface: bool,
    pub sculpt: bool,
    pub tiles: bool,
    pub measure: bool,
}

pub(super) fn viewport_tool_menu(
    ui: &mut egui::Ui,
    workspace: &Workspace,
    tool: &mut Option<Action>,
    enabled: ToolMenuEnabled,
) {
    let ToolMenuEnabled {
        tools: enabled,
        surface: surface_enabled,
        sculpt: sculpt_enabled,
        tiles: tiles_enabled,
        measure: measure_enabled,
    } = enabled;
    let menu = ui.menu_button(Text::ViewportTools.plain(), |ui| {
        for (_, action) in TOOL_ACTIONS {
            if action_menu_item(ui, workspace, action, enabled) {
                *tool = Some(action);
            }
        }
        ui.separator();
        for action in [Action::SnapSelectionToSurface, Action::SnapVertexToVertex] {
            if action_menu_item(ui, workspace, action, surface_enabled) {
                *tool = Some(action);
            }
        }
        let action = Action::SculptTerrain;
        if action_menu_item(ui, workspace, action, sculpt_enabled) {
            *tool = Some(action);
        }
        for action in [Action::ShapeTerrain, Action::TerrainSettings] {
            if action_menu_item(ui, workspace, action, sculpt_enabled) {
                *tool = Some(action);
            }
        }
        for action in [Action::PaintTiles, Action::EraseTiles] {
            if action_menu_item(ui, workspace, action, tiles_enabled) {
                *tool = Some(action);
            }
        }
        ui.separator();
        let measure = ui
            .add_enabled(
                measure_enabled,
                egui::Button::new(Action::Measure.label())
                    .shortcut_text(workspace.shortcut_hint(Action::Measure)),
            )
            .on_hover_text(Text::MeasureHint.plain());
        if measure.clicked() {
            *tool = Some(Action::Measure);
            ui.close();
        }
    });
    menu.response.on_hover_text(Text::ViewportToolsTip.plain());
}

/// View Presets → Saved Views: Save View…, the scene's saved views to go
/// to (the first four show Go to View 1–4), Rename View and Remove View.
pub(super) struct SavedViewsMenu {
    pub names: Vec<String>,
    /// Why no saved view can be used now.
    pub refusal: Option<Text>,
    pub save_refusal: Option<Text>,
}

impl SavedViewsMenu {
    const GO_TO: [Action; 4] = [
        Action::GoToView1,
        Action::GoToView2,
        Action::GoToView3,
        Action::GoToView4,
    ];

    pub(super) fn show(
        &self,
        ui: &mut egui::Ui,
        workspace: &Workspace,
        request: &mut Option<scene_saved_views::ViewRequest>,
    ) {
        use scene_saved_views::ViewRequest;
        ui.separator();
        let menu = ui.menu_button(Text::SavedViews.plain(), |ui| {
            let save = ui
                .add_enabled(
                    self.save_refusal.is_none(),
                    egui::Button::new(Action::SaveView.label())
                        .shortcut_text(workspace.shortcut_hint(Action::SaveView)),
                )
                .on_hover_text(Text::SaveViewHint.plain());
            if let Some(reason) = self.save_refusal {
                save.clone().on_disabled_hover_text(reason.plain());
            }
            if save.clicked() {
                *request = Some(ViewRequest::Save);
                ui.close();
            }
            ui.separator();
            if self.names.is_empty() {
                ui.add_enabled(false, egui::Button::new(Text::SavedViewsNone.plain()));
                return;
            }
            let enabled = self.refusal.is_none();
            for (index, name) in self.names.iter().enumerate() {
                let keys = Self::GO_TO
                    .get(index)
                    .map(|&go_to| workspace.shortcut_hint(go_to))
                    .unwrap_or_default();
                let item = ui
                    .add_enabled(enabled, egui::Button::new(name).shortcut_text(keys))
                    .on_hover_text(Text::GoToSavedViewHint.plain());
                if let Some(reason) = self.refusal {
                    item.clone().on_disabled_hover_text(reason.plain());
                }
                if item.clicked() {
                    *request = Some(ViewRequest::GoTo(index));
                    ui.close();
                }
            }
            ui.separator();
            for (label, hint, rename) in [
                (Text::RenameView, Text::RenameViewHint, true),
                (Text::RemoveView, Text::RemoveViewHint, false),
            ] {
                ui.add_enabled_ui(enabled, |ui| {
                    ui.menu_button(label.plain(), |ui| {
                        for (index, name) in self.names.iter().enumerate() {
                            if ui.button(name).clicked() {
                                *request = Some(if rename {
                                    ViewRequest::Rename(index)
                                } else {
                                    ViewRequest::Remove(index)
                                });
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text(hint.plain());
                });
            }
        });
        menu.response.on_hover_text(Text::SavedViewsHint.plain());
    }
}

pub(super) fn viewport_shortcut(
    workspace: &Workspace,
    command: rot_render::ViewportShortcut,
) -> String {
    use rot_render::{ShadingMode, ViewPreset, ViewportShortcut};
    let action = match command {
        ViewportShortcut::Projection => Action::Projection,
        ViewportShortcut::Preset(preset) => match preset {
            ViewPreset::Front => Action::Front,
            ViewPreset::Back => Action::Back,
            ViewPreset::Left => Action::Left,
            ViewPreset::Right => Action::Right,
            ViewPreset::Top => Action::Top,
            ViewPreset::Bottom => Action::Bottom,
            ViewPreset::Isometric => Action::Isometric,
            ViewPreset::Free => Action::FreeView,
        },
        ViewportShortcut::Shading(mode) => match mode {
            ShadingMode::Lit => Action::ShadingLit,
            ShadingMode::Unlit => Action::ShadingUnlit,
            ShadingMode::Wireframe => Action::ShadingWireframe,
            ShadingMode::Normals => Action::ShadingNormals,
            ShadingMode::Roughness => Action::ShadingRoughness,
            ShadingMode::Metallic => Action::ShadingMetallic,
            ShadingMode::Albedo => Action::ShadingAlbedo,
            ShadingMode::Ao => Action::ShadingAo,
            ShadingMode::Depth => Action::ShadingDepth,
            ShadingMode::Clusters => Action::ShadingClusters,
            ShadingMode::Cascades => Action::ShadingCascades,
        },
        ViewportShortcut::CycleShading => Action::ShadingCycle,
        ViewportShortcut::CaptureCamera => Action::SetGameCameraFromView,
    };
    workspace.shortcut_hint(action)
}

#[cfg(any(target_os = "linux", windows))]
const IMPORT_CANCEL_WIDTH: f32 = 104.0;

#[cfg(any(target_os = "linux", windows))]
fn status_task_widths(width: f32, build: bool, import: bool) -> (f32, f32, bool) {
    let build_desired = if build { 300.0 } else { 0.0 };
    let import_desired = if import { 228.0 } else { 0.0 };
    if build_desired + import_desired == 0.0 {
        return (0.0, 0.0, false);
    }
    let build_min = if build { 164.0 } else { 0.0 };
    let import_min = if import { 116.0 } else { 0.0 };
    // Keep explicit button names at supported scale and compact when the
    // window gets too narrow to share a row with the feedback and counts.
    let compact = width < build_min + import_min + 116.0;
    let build_min = if compact && build { 88.0 } else { build_min };
    let import_min = if compact && import { 60.0 } else { import_min };
    let minimum = build_min + import_min;
    if width < minimum {
        return (
            width * build_min / minimum,
            width * import_min / minimum,
            true,
        );
    }
    let desired = build_desired + import_desired;
    // At compact widths the prefab message still needs two icon hit areas
    // and enough room for a truncated label.
    let budget = (width - (width * 0.25).max(80.0)).max(minimum);
    let fraction = ((budget - minimum) / (desired - minimum)).clamp(0.0, 1.0);
    (
        build_min + fraction * (build_desired - build_min),
        import_min + fraction * (import_desired - import_min),
        compact,
    )
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::script_fault_origin;
    use crate::scene_editor::script_assets::ProjectSource;
    use rot_behavior::{Diagnostic, DiagnosticCode, Phase};

    #[test]
    fn console_fault_origin_requires_the_authored_runtime_scene_and_source_digest() {
        let source = ProjectSource {
            asset_id: "walk".into(),
            source: "Assets/Walk.lua".into(),
            accepted_hash: "a".repeat(64),
        };
        let fault = Diagnostic {
            code: DiagnosticCode::Runtime,
            source_id: Some("lua-walk".into()),
            source_hash: Some(source.accepted_hash.as_str().into()),
            binding_id: None,
            object_id: Some("wayfarer".into()),
            phase: Phase::Update,
            message: "attempt to call a nil value".into(),
            line: Some(23),
        };

        let origin = script_fault_origin(11, "basalt", Some("basalt"), &fault, &source).unwrap();
        assert_eq!(
            (origin.document_epoch, origin.scene_id, origin.line),
            (11, "basalt", 23)
        );
        assert_eq!(origin.source, &source);
        assert!(script_fault_origin(11, "basalt", Some("terrace"), &fault, &source).is_none());
        assert!(script_fault_origin(11, "basalt", None, &fault, &source).is_none());

        let mut other_fault = fault.clone();
        other_fault.source_hash = Some("b".repeat(64).into_boxed_str());
        assert!(script_fault_origin(11, "basalt", Some("basalt"), &other_fault, &source).is_none());
        other_fault = fault.clone();
        other_fault.line = None;
        assert!(script_fault_origin(11, "basalt", Some("basalt"), &other_fault, &source).is_none());
        other_fault = fault;
        for code in [DiagnosticCode::Compile, DiagnosticCode::MissingSource] {
            other_fault.code = code;
            assert!(
                script_fault_origin(11, "basalt", Some("basalt"), &other_fault, &source).is_none()
            );
        }
    }
}

/// The "...<end of rot/{source}>:{line}:" Lua writes for a chunk name too
/// long to show whole, when `message` holds one.
fn shortened_chunk(message: &str, source: &str, line: u32) -> Option<String> {
    let suffix = format!(":{line}:");
    let end = message.find(&suffix)?;
    let start = message[..end].rfind("...")?;
    let tail = &message[start + 3..end];
    (!tail.is_empty() && format!("rot/{source}").ends_with(tail))
        .then(|| format!("{}{suffix}", &message[start..end]))
}
