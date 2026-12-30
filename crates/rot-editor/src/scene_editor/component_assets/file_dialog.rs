//! Asset name and file-operation dialogs shared by both editor platforms.

use super::*;
use crate::scene_editor::project_assets::material_filename;
use crate::scene_editor::project_assets::script_filename;

pub(super) enum DialogAction {
    Script(ManualScriptTarget, String),
    #[cfg(windows)]
    Material(ManualMaterialTarget, PathBuf, String),
    #[cfg(target_os = "linux")]
    File(FileAction),
    #[cfg(windows)]
    Move(Box<MoveRequest>),
}

pub(super) enum FileDialog {
    Script {
        target: ManualScriptTarget,
        name: String,
    },
    Material {
        #[cfg(windows)]
        target: ManualMaterialTarget,
        parent: PathBuf,
        name: String,
        /// The parent material's asset ID, for Create Material Instance.
        instance_of: Option<String>,
    },
    #[cfg(target_os = "linux")]
    AnimationClip { parent: PathBuf, name: String },
    /// The name of a new, empty Material Function file.
    #[cfg(target_os = "linux")]
    MaterialFunction { parent: PathBuf, name: String },
    /// The name of a new Physics Material file.
    #[cfg(target_os = "linux")]
    PhysicsMaterial { parent: PathBuf, name: String },
    /// The name of a new Sprite Atlas file.
    #[cfg(target_os = "linux")]
    SpriteAtlas { parent: PathBuf, name: String },
    /// The name of a new Prefab Variant of `base`, whose file is `source`.
    #[cfg(target_os = "linux")]
    PrefabVariant {
        base: String,
        source: String,
        name: String,
    },
    #[cfg(target_os = "linux")]
    Folder { parent: PathBuf, name: String },
    #[cfg(target_os = "linux")]
    Rename { source: PathBuf, stem: String },
    Move {
        #[cfg(windows)]
        hash: String,
        #[cfg(windows)]
        folders: Arc<BTreeMap<PathBuf, [u64; 3]>>,
        id: String,
        source: PathBuf,
        folder: Option<PathBuf>,
    },
    #[cfg(target_os = "linux")]
    Delete(PathBuf),
}

impl Browser {
    pub(super) fn start_file_dialog(&mut self, dialog: FileDialog) {
        self.file_dialog = self.catalog.clone().map(|catalog| (catalog, dialog));
        self.focus_file_name = true;
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn start_script_dialog(
        &mut self,
        catalog: AssetStateIdentity,
        target: ManualScriptTarget,
    ) {
        self.file_dialog = Some((
            catalog,
            FileDialog::Script {
                target,
                name: String::new(),
            },
        ));
        self.focus_file_name = true;
    }

    pub(super) fn show_file_dialog(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(AssetStateIdentity, DialogAction)> {
        let (catalog, mut dialog) = self.file_dialog.take()?;
        let focus_name = std::mem::take(&mut self.focus_file_name);
        let popup_owns_escape =
            matches!(&dialog, FileDialog::Move { .. }) && egui::Popup::is_any_open(ctx);
        let escaped = !popup_owns_escape
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut cancel = escaped;
        let mut submit = false;
        if let FileDialog::Move {
            id,
            source,
            folder,
            #[cfg(windows)]
            hash,
            #[cfg(windows)]
            folders,
        } = &mut dialog
        {
            #[cfg(target_os = "linux")]
            let candidates = || self.move_folders.iter();
            #[cfg(windows)]
            let candidates = || folders.keys();
            egui::Modal::new(egui::Id::unique("asset_move_folder"))
                .frame(editor_theme::dialog_frame(ctx))
                .show(ctx, |ui| {
                    ui.set_width((ctx.content_rect().width() - 48.0).clamp(220.0, 430.0));
                    ui.heading(Text::AssetMoveFolderTitle.plain());
                    let label = ui.label(Text::AssetMoveFolderLabel.plain());
                    let focus = crate::scene_editor::combo_focus::ComboFocus::capture(
                        ui,
                        "asset_move_destination",
                    );
                    let response = egui::ComboBox::from_id_salt("asset_move_destination")
                        .selected_text(folder.as_ref().map_or_else(
                            || Text::AssetMoveChooseFolder.plain().to_owned(),
                            |folder| folder.display().to_string(),
                        ))
                        .show_ui(ui, |ui| {
                            let mut selected = false;
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .show(ui, |ui| {
                                    for candidate in candidates() {
                                        if candidate.starts_with("Assets")
                                            && source.parent() != Some(candidate)
                                            && ui
                                                .selectable_label(
                                                    folder.as_ref() == Some(candidate),
                                                    candidate.display().to_string(),
                                                )
                                                .clicked()
                                        {
                                            *folder = Some(candidate.clone());
                                            selected = true;
                                            ui.close();
                                        }
                                    }
                                });
                            selected
                        });
                    focus.restore(ui, &response.response, response.inner.unwrap_or(false));
                    let response = response.response.labelled_by(label.id);
                    if focus_name {
                        response.request_focus();
                    }
                    if !candidates().any(|candidate| source.parent() != Some(candidate.as_path())) {
                        ui.weak(Text::AssetMoveNoFolders.plain());
                    }
                    if let (Some(folder), Some(leaf)) = (folder.as_ref(), source.file_name()) {
                        ui.label(Text::AssetMoveDestination.plain());
                        ui.add(
                            egui::Label::new(folder.join(leaf).display().to_string())
                                .wrap()
                                .selectable(true),
                        );
                    }
                    ui.weak(Text::AssetMoveNoUndo.plain());
                    ui.horizontal(|ui| {
                        submit = ui
                            .add_enabled_ui(folder.is_some(), |ui| {
                                editor_theme::primary_button(ui, Text::AssetMoveSubmit.plain())
                            })
                            .inner
                            .clicked();
                        cancel |= ui.button(Text::ComponentCancel.plain()).clicked();
                    });
                });
            if cancel {
                return None;
            }
            if submit {
                let folder = folder.take()?;
                #[cfg(target_os = "linux")]
                let action = DialogAction::File(FileAction::Move {
                    id: id.clone(),
                    source: source.clone(),
                    folder,
                });
                #[cfg(windows)]
                let action = DialogAction::Move(Box::new(MoveRequest {
                    id: id.clone(),
                    hash: hash.clone(),
                    origin_id: *folders.get(source.parent()?)?,
                    destination_id: *folders.get(&folder)?,
                    source: source.clone(),
                    folder,
                    catalog: catalog.clone(),
                }));
                return Some((catalog, action));
            }
            self.file_dialog = Some((catalog, dialog));
            return None;
        }
        egui::Modal::new(egui::Id::unique("asset_file_dialog"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                enum NameFormat {
                    Script(PathBuf, ScriptTemplate),
                    Material(PathBuf),
                    #[cfg(target_os = "linux")]
                    AnimationClip(PathBuf),
                    #[cfg(target_os = "linux")]
                    MaterialFunction(PathBuf),
                    #[cfg(target_os = "linux")]
                    PhysicsMaterial(PathBuf),
                    #[cfg(target_os = "linux")]
                    SpriteAtlas(PathBuf),
                    #[cfg(target_os = "linux")]
                    PrefabVariant(String),
                }
                let name_format = match &dialog {
                    FileDialog::Script { target, .. } => {
                        Some(NameFormat::Script(target.parent.clone(), target.template))
                    }
                    FileDialog::Material { parent, .. } => {
                        Some(NameFormat::Material(parent.clone()))
                    }
                    #[cfg(target_os = "linux")]
                    FileDialog::AnimationClip { parent, .. } => {
                        Some(NameFormat::AnimationClip(parent.clone()))
                    }
                    #[cfg(target_os = "linux")]
                    FileDialog::MaterialFunction { parent, .. } => {
                        Some(NameFormat::MaterialFunction(parent.clone()))
                    }
                    #[cfg(target_os = "linux")]
                    FileDialog::PhysicsMaterial { parent, .. } => {
                        Some(NameFormat::PhysicsMaterial(parent.clone()))
                    }
                    #[cfg(target_os = "linux")]
                    FileDialog::SpriteAtlas { parent, .. } => {
                        Some(NameFormat::SpriteAtlas(parent.clone()))
                    }
                    #[cfg(target_os = "linux")]
                    FileDialog::PrefabVariant { source, .. } => {
                        Some(NameFormat::PrefabVariant(source.clone()))
                    }
                    _ => None,
                };
                let (heading, action, name) = match &mut dialog {
                    FileDialog::Script { name, target } => (
                        match target.template {
                            ScriptTemplate::Lua => Text::AssetCreateLuaScript.plain(),
                            ScriptTemplate::WalkController => {
                                Text::AssetCreateWalkController.plain()
                            }
                            ScriptTemplate::Visual => Text::AssetCreateVisualScript.plain(),
                        },
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    FileDialog::Material {
                        name, instance_of, ..
                    } => (
                        if instance_of.is_some() {
                            Text::AssetCreateMaterialInstance.plain()
                        } else {
                            Text::AssetCreateMaterial.plain()
                        },
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::AnimationClip { name, .. } => (
                        Text::AssetCreateAnimationClip.plain(),
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::MaterialFunction { name, .. } => (
                        Text::MaterialFunctionCreate.plain(),
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::PhysicsMaterial { name, .. } => (
                        Text::PhysicsMaterialCreate.plain(),
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::SpriteAtlas { name, .. } => (
                        Text::SpriteAtlasCreate.plain(),
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::PrefabVariant { name, .. } => (
                        Text::PrefabVariantHeading.plain(),
                        Text::ComponentCreate.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::Folder { name, .. } => (
                        Text::AssetNewFolder.plain(),
                        Text::AssetCreateFolder.plain(),
                        Some(name),
                    ),
                    #[cfg(target_os = "linux")]
                    FileDialog::Rename { stem, .. } => (
                        Text::AssetRenameHeading.plain(),
                        Text::AssetRename.plain(),
                        Some(stem),
                    ),
                    FileDialog::Move { .. } => unreachable!("separate folder picker"),
                    #[cfg(target_os = "linux")]
                    FileDialog::Delete(_) => (
                        Text::AssetDeleteHeading.plain(),
                        Text::AssetMoveToTrash.plain(),
                        None,
                    ),
                };
                ui.heading(heading);
                let valid = if let Some(name) = name {
                    let label = ui.label(Text::ComponentName.plain());
                    let id = ui.make_persistent_id("asset_file_name");
                    if focus_name {
                        // Start the selection before handling the opening frame's
                        // text. The name and its undo history belong to this dialog.
                        use egui::text::{CCursor, CCursorRange};
                        let mut state = egui::text_edit::TextEditState::default();
                        state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(name.chars().count()),
                        )));
                        state.store(ctx, id);
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    let text = ui
                        .add(egui::TextEdit::singleline(name).id(id).return_key(None))
                        .labelled_by(label.id);
                    if focus_name {
                        // The click that chose a menu item is outside the field.
                        // Keep the new field focused after egui handles that click.
                        text.request_focus();
                    }
                    let enter = ui.memory(|memory| memory.has_focus(id)) && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                    let valid = match name_format {
                        Some(NameFormat::Script(parent, template)) => {
                            match script_filename(name, template) {
                                Ok(filename) => {
                                    ui.label(parent.join(filename).display().to_string());
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        Some(NameFormat::MaterialFunction(parent)) => {
                            match crate::scene_editor::project_assets::text_asset_filename(
                                name,
                                rot_assets::MATERIAL_FUNCTION_EXTENSION,
                            ) {
                                Ok(filename) => {
                                    ui.label(parent.join(filename).display().to_string());
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        Some(NameFormat::SpriteAtlas(parent)) => {
                            match crate::scene_editor::project_assets::text_asset_filename(
                                name,
                                rot_assets::SPRITE_ATLAS_EXTENSION,
                            ) {
                                Ok(filename) => {
                                    ui.label(parent.join(filename).display().to_string());
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        Some(NameFormat::PhysicsMaterial(parent)) => {
                            match crate::scene_editor::project_assets::text_asset_filename(
                                name,
                                rot_assets::PHYSICS_MATERIAL_EXTENSION,
                            ) {
                                Ok(filename) => {
                                    ui.label(parent.join(filename).display().to_string());
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        Some(NameFormat::AnimationClip(parent)) => {
                            match crate::scene_editor::project_assets::animation_clip_filename(name)
                            {
                                Ok(filename) => {
                                    ui.label(parent.join(filename).display().to_string());
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        Some(NameFormat::PrefabVariant(source)) => {
                            match crate::scene_editor::component_workspace::prefab_variants::variant_source(&source, name) {
                                Ok(path) => {
                                    ui.label(path);
                                    true
                                }
                                Err(error) => {
                                    if !name.trim().is_empty() {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    false
                                }
                            }
                        }
                                                Some(NameFormat::Material(parent)) => match material_filename(name) {
                            Ok(filename) => {
                                ui.label(parent.join(filename).display().to_string());
                                true
                            }
                            Err(error) => {
                                if !name.trim().is_empty() {
                                    ui.colored_label(ui.visuals().error_fg_color, error);
                                }
                                false
                            }
                        },
                        None => !name.trim().is_empty(),
                    };
                    submit = valid && enter;
                    valid
                } else {
                    #[cfg(target_os = "linux")]
                    if let FileDialog::Delete(source) = &dialog {
                        ui.label(source.display().to_string());
                        if let Some(search) = self
                            .project_uses
                            .as_ref()
                            .filter(|search| Path::new(&search.source) == source)
                        {
                            ui.label(Text::ProjectUsesDeleteWarning.plain());
                            let _ = search.list_ui(ui);
                        } else {
                            ui.label(Text::ProjectUsesDeleteUnknown.plain());
                        }
                    }
                    ui.label(Text::AssetTrashQuestion.plain());
                    true
                };
                ui.horizontal(|ui| {
                    submit |= ui.add_enabled(valid, egui::Button::new(action)).clicked();
                    cancel |= ui.button(Text::ComponentCancel.plain()).clicked();
                });
            });
        if cancel {
            return None;
        }
        if !submit {
            self.file_dialog = Some((catalog, dialog));
            return None;
        }
        Some((
            catalog,
            match dialog {
                FileDialog::Script { target, name } => {
                    DialogAction::Script(target, name.trim().to_owned())
                }
                #[cfg(windows)]
                FileDialog::Material {
                    target,
                    parent,
                    name,
                    ..
                } => DialogAction::Material(target, parent, name),
                #[cfg(windows)]
                FileDialog::Move { .. } => unreachable!("separate folder picker"),
                #[cfg(target_os = "linux")]
                other => DialogAction::File(self.legacy_file_action(other)?),
            },
        ))
    }

    #[cfg(target_os = "linux")]
    fn legacy_file_action(&mut self, dialog: FileDialog) -> Option<FileAction> {
        Some(match dialog {
            // A prefab file is written beside the prefab library, not by
            // the import worker.
            FileDialog::PrefabVariant { base, name, .. } => {
                self.create_variant = Some((base, name.trim().to_owned()));
                return None;
            }
            FileDialog::Script { .. } => unreachable!("separate starter submission"),
            FileDialog::Material {
                parent,
                name,
                instance_of: Some(instance_of),
            } => FileAction::CreateMaterialInstance {
                parent,
                name: name.trim().to_owned(),
                instance_of,
            },
            FileDialog::Material {
                parent,
                name,
                instance_of: None,
            } => FileAction::CreateMaterial {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::AnimationClip { parent, name } => FileAction::CreateAnimationClip {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::MaterialFunction { parent, name } => FileAction::CreateMaterialFunction {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::PhysicsMaterial { parent, name } => FileAction::CreatePhysicsMaterial {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::SpriteAtlas { parent, name } => FileAction::CreateSpriteAtlas {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::Folder { parent, name } => FileAction::CreateFolder {
                parent,
                name: name.trim().to_owned(),
            },
            FileDialog::Rename { source, stem } => FileAction::Rename {
                source,
                stem: stem.trim().to_owned(),
            },
            FileDialog::Delete(source) => FileAction::Trash(source),
            FileDialog::Move { .. } => unreachable!("separate folder picker"),
        })
    }
}
