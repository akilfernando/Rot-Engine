//! The other open scenes in the Hierarchy: a heading with the file name of
//! each, and its objects under it.
use super::open_scenes::{Listed, ListedObject, OnDisk, OpenScene};
use super::*;
use crate::scene_editor::toolbar_icons::Icon;
use crate::ui_kit::tokens::{CONTROL_HEIGHT, ICON, TREE_INDENT};

/// The most of the pane the other scenes take from the active one.
const LARGEST_SHARE: f32 = 0.45;

enum Clicked {
    Fold(usize),
    Branch(usize, String),
    Folder(usize, String),
    Close(usize),
    Activate(u64, Option<String>),
    /// An object of the active scene was dropped on the heading.
    Take(u64, String),
}

impl ComponentWorkspace {
    /// Whether the Hierarchy lists the other open scenes. In Play they are
    /// rows of the running game, and Prefab Mode shows its prefab alone.
    pub(super) fn lists_open_scenes(&self) -> bool {
        !self.open_scenes.is_empty() && self.prefab_stage.is_none() && !self.runtime_rows.active()
    }

    /// The top row's name: with several scenes open, whose objects these are.
    pub(super) fn scene_root_label(&self) -> (String, &'static str) {
        if self.lists_open_scenes() {
            let label = Text::OpenScenesActive
                .plain()
                .replace("{file}", self.active_file());
            (label, Text::OpenScenesActiveTip.plain())
        } else {
            (
                Text::ComponentSceneRoot.plain().into(),
                Text::HierarchySceneRootTip.plain(),
            )
        }
    }

    /// The height the other scenes need under the active one.
    pub(super) fn open_scenes_height(&mut self, available: f32) -> f32 {
        if !self.lists_open_scenes() {
            return 0.0;
        }
        let by_name = self.hierarchy_by_name();
        let rows: usize = self
            .open_scenes
            .others
            .iter_mut()
            .map(|scene| 1 + scene.listed(by_name))
            .sum();
        // One line says which scene's settings are used.
        ((rows + 1) as f32 * ROW_HEIGHT + 4.0 * SPACE_XS)
            .min(available * LARGEST_SHARE)
            .max(3.0 * ROW_HEIGHT)
    }

    pub(super) fn open_scenes_ui(&mut self, ui: &mut egui::Ui, blocked: bool) {
        if !self.lists_open_scenes() {
            return;
        }
        let by_name = self.hierarchy_by_name();
        // Where each scene's heading is in one list of rows.
        let mut headings = Vec::with_capacity(self.open_scenes.others.len());
        let mut count = 0;
        for scene in &mut self.open_scenes.others {
            headings.push(count);
            count += 1 + scene.listed(by_name);
        }
        ui.separator();
        let note = match &self.open_scenes.not_drawn {
            Some(_) => Text::OpenScenesNotDrawn.plain().to_owned(),
            None => Text::OpenScenesSettings
                .plain()
                .replace("{file}", self.active_file()),
        };
        let label = ui.add(egui::Label::new(egui::RichText::new(&note).weak()).truncate());
        label.on_hover_text(match &self.open_scenes.not_drawn {
            Some(why) => format!("{note}\n{why}"),
            None => format!("{note}\n{}", Text::OpenScenesSettingsTip.plain()),
        });
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("open_scenes")
            .show_rows(ui, ROW_HEIGHT, count, |ui, range| {
                for at in range {
                    let index = headings.partition_point(|&heading| heading <= at) - 1;
                    let action = match at - headings[index] {
                        0 => self.open_scene_heading(ui, index, blocked),
                        row => self.open_scene_row(ui, index, row - 1),
                    };
                    clicked = action.or(clicked.take());
                }
            });
        ui.spacing_mut().item_spacing.y = spacing;
        match clicked {
            Some(Clicked::Fold(index)) => {
                let scene = &mut self.open_scenes.others[index];
                scene.expanded = !scene.expanded;
            }
            Some(Clicked::Branch(index, id)) => self.open_scenes.others[index].toggle(&id),
            Some(Clicked::Folder(index, id)) => self.fold_folder_beside(index, &id),
            Some(Clicked::Close(index)) => self.ask_to_close_beside(index),
            Some(Clicked::Activate(number, object)) if !blocked => {
                self.select_from_panel(ui.ctx(), DeferredSelection::OtherScene(number, object))
            }
            Some(Clicked::Take(number, object)) if !blocked => {
                self.move_to_scene(number, Some(&object));
            }
            Some(Clicked::Activate(..) | Clicked::Take(..)) => {}
            None => return,
        }
        ui.ctx().request_repaint();
    }

    /// The Hierarchy menu's list of open scenes to move the selection to.
    pub(super) fn move_to_scene_menu(&self, ui: &mut egui::Ui, blocked: bool) -> Option<u64> {
        if self.open_scenes.is_empty() || self.runtime.in_play_mode() {
            return None;
        }
        let mut chosen = None;
        ui.add_enabled_ui(!blocked, |ui| {
            ui.menu_button(Text::MoveToScene.plain(), |ui| {
                for scene in &self.open_scenes.others {
                    if ui.button(scene.file()).clicked() {
                        chosen = Some(scene.number());
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(Text::MoveToSceneTip.plain());
        });
        chosen
    }

    fn open_scene_heading(
        &self,
        ui: &mut egui::Ui,
        index: usize,
        blocked: bool,
    ) -> Option<Clicked> {
        let scene = &self.open_scenes.others[index];
        let file = scene.file();
        let problem = match &scene.on_disk {
            OnDisk::Same => None,
            OnDisk::Changed(None) => Some(Text::OpenScenesChanged.plain().to_owned()),
            OnDisk::Changed(Some(error)) => {
                Some(format!("{}\n{error}", Text::OpenScenesUnreadable.plain()))
            }
            OnDisk::Missing => Some(Text::OpenScenesMissing.plain().to_owned()),
        };
        let problem = match (problem, scene.refusal()) {
            (Some(problem), _) => Some(problem),
            (None, Some(why)) => Some(format!("{}\n{why}", Text::OpenScenesNoPlay.plain())),
            (None, None) => None,
        };
        let mut clicked = None;
        ui.push_id(("open_scene", index), |ui| {
            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                if hierarchy_disclosure(ui, file, !scene.expanded).clicked() {
                    clicked = Some(Clicked::Fold(index));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = Text::OpenScenesClose.plain().replace("{file}", file);
                    if ui
                        .add_enabled_ui(!blocked, |ui| {
                            crate::ui_kit::icon_button(ui, "×", &close, None, false)
                        })
                        .inner
                        .clicked()
                    {
                        clicked = Some(Clicked::Close(index));
                    }
                    if let Some(problem) = &problem {
                        ui.colored_label(editor_theme::colors(ui).warning, "!")
                            .on_hover_text(problem);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let mark = if scene.is_dirty() { "*" } else { "" };
                        let text = egui::RichText::new(format!("{file}{mark}")).strong();
                        let mut tip = Text::OpenScenesActivate.plain().to_owned();
                        if scene.document.session.only_refreshed() {
                            tip = format!("{}\n{tip}", Text::PrefabRefreshTip.plain());
                        }
                        if ui
                            .add(egui::Button::new(text).frame(false).truncate())
                            .on_hover_text(tip)
                            .clicked()
                        {
                            clicked = Some(Clicked::Activate(scene.number(), None));
                        }
                    });
                });
            });
            if blocked {
                return;
            }
            let row = ui.interact(
                row.response.rect,
                ui.scope_id().with("drop"),
                egui::Sense::hover(),
            );
            if row
                .dnd_hover_payload::<HierarchyDrag>()
                .is_some_and(|drag| drag.revision == self.session.revision())
            {
                let stroke = egui::Stroke::new(1.0, editor_theme::colors(ui).accent);
                ui.painter()
                    .rect_stroke(row.rect, 3.0, stroke, egui::StrokeKind::Inside);
                if let Some(drag) = row.dnd_release_payload::<HierarchyDrag>() {
                    clicked = Some(Clicked::Take(scene.number(), drag.object_id.clone()));
                }
            }
        });
        clicked
    }

    fn open_scene_folder(
        ui: &mut egui::Ui,
        scene: &OpenScene,
        index: usize,
        row: &component_hierarchy_folders::FolderRow,
    ) -> Option<Clicked> {
        let folder = scene
            .document
            .session
            .scene()
            .folders
            .list
            .get(row.folder)?;
        let mut clicked = None;
        ui.push_id(("open_scene_folder", index, &folder.id), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                let indent = (TREE_INDENT * (row.depth + 1) as f32)
                    .min((ui.available_width() - 4.0 * CONTROL_HEIGHT).max(0.0));
                ui.add_space(indent);
                let closed = &scene.document.scene_view.closed_folders;
                if !row.holds {
                    ui.add_space(CONTROL_HEIGHT);
                } else if hierarchy_disclosure(ui, &folder.name, closed.contains(&folder.id))
                    .clicked()
                {
                    clicked = Some(Clicked::Folder(index, folder.id.clone()));
                }
                let color = editor_theme::colors(ui).secondary;
                let (icon, _) =
                    ui.allocate_exact_size(egui::vec2(ICON, ROW_HEIGHT), egui::Sense::hover());
                let stroke = egui::Stroke::new(1.2, color);
                Icon::Folder.paint(ui.painter(), icon.center(), stroke);
                let text = egui::RichText::new(&folder.name).color(color);
                if ui
                    .add(egui::Button::new(text).frame(false).truncate())
                    .on_hover_text(format!(
                        "{}\n{}",
                        folder.name,
                        Text::OpenScenesActivate.plain()
                    ))
                    .clicked()
                {
                    clicked = Some(Clicked::Activate(scene.number(), None));
                }
            });
        });
        clicked
    }

    fn open_scene_row(&self, ui: &mut egui::Ui, index: usize, row: usize) -> Option<Clicked> {
        let scene = &self.open_scenes.others[index];
        let ListedObject {
            index: at,
            depth,
            parent,
        } = match scene.row(row)? {
            Listed::Folder(row) => return Self::open_scene_folder(ui, scene, index, &row),
            Listed::Object(at, deeper) => scene.object_at(at, deeper)?,
        };
        let object = scene.document.session.scene().objects.get(at)?;
        let mut clicked = None;
        ui.push_id(("open_scene", index, &object.id), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                let indent = (TREE_INDENT * (depth + 1) as f32)
                    .min((ui.available_width() - 4.0 * CONTROL_HEIGHT).max(0.0));
                ui.add_space(indent);
                if parent {
                    let closed = scene.document.collapsed_objects.contains(&object.id);
                    if hierarchy_disclosure(ui, &object.name, closed).clicked() {
                        clicked = Some(Clicked::Branch(index, object.id.clone()));
                    }
                } else {
                    ui.add_space(CONTROL_HEIGHT);
                }
                let color = editor_theme::colors(ui).secondary;
                let (icon, _) =
                    ui.allocate_exact_size(egui::vec2(ICON, ROW_HEIGHT), egui::Sense::hover());
                Icon::for_object(object).paint(
                    ui.painter(),
                    icon.center(),
                    egui::Stroke::new(1.2, color),
                );
                let text = egui::RichText::new(&object.name).color(color);
                if ui
                    .add(egui::Button::new(text).frame(false).truncate())
                    .on_hover_text(format!(
                        "{}\n{}",
                        object.name,
                        Text::OpenScenesActivate.plain()
                    ))
                    .clicked()
                {
                    clicked = Some(Clicked::Activate(scene.number(), Some(object.id.clone())));
                }
            });
        });
        clicked
    }
}
