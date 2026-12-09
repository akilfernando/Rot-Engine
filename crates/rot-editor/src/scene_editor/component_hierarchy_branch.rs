//! Open or close a whole Hierarchy branch, or the whole tree, in one
//! disclosure refresh. Expansion is view state: the scene never changes.
use super::ComponentWorkspace;

impl ComponentWorkspace {
    /// The full rows of the object at `index` and everything under it.
    fn branch_rows(&self, index: usize) -> std::ops::Range<usize> {
        let Some(start) = self.rows.iter().position(|&(row, _)| row == index) else {
            return 0..0;
        };
        let depth = self.rows[start].1;
        let end = self.rows[start + 1..]
            .iter()
            .position(|&(_, below)| below <= depth)
            .map_or(self.rows.len(), |offset| start + 1 + offset);
        start..end
    }

    /// Open or close the object at `index` and every object under it.
    pub(super) fn set_branch_collapsed(&mut self, index: usize, collapsed: bool) {
        let rows = self.branch_rows(index);
        self.set_rows_collapsed(rows, collapsed);
    }

    /// Expand All and Collapse All.
    pub(super) fn set_tree_collapsed(&mut self, collapsed: bool) {
        self.set_rows_collapsed(0..self.rows.len(), collapsed);
    }

    fn set_rows_collapsed(&mut self, rows: std::ops::Range<usize>, collapsed: bool) {
        let objects = &self.session.scene().objects;
        for row in rows {
            let (index, depth) = self.rows[row];
            let id = &objects[index].id;
            if !collapsed {
                self.collapsed_objects.remove(id);
            } else if self
                .rows
                .get(row + 1)
                .is_some_and(|&(_, below)| below > depth)
            {
                self.collapsed_objects.insert(id.clone());
            }
        }
        self.refresh_disclosure();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::workspace::{Action, Workspace};
    use eframe::egui;
    use rot_scene::component_scene::{ComponentScene, ComponentSession, ObjectNode};
    use rot_scene::{Scene, Session};

    /// a > b > c, a > d, e > f: three levels under a.
    fn tree(path: &std::path::Path) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("tree")).unwrap()).unwrap();
        for (id, parent) in [
            ("a", None),
            ("b", Some("a")),
            ("c", Some("b")),
            ("d", Some("a")),
            ("e", None),
            ("f", Some("e")),
        ] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.to_uppercase(),
                parent: parent.map(str::to_owned),
                transform: Default::default(),
                enabled: true,
                components: Vec::new(),
            });
        }
        scene.save_new(path).unwrap();
        scene
    }

    fn visible(editor: &ComponentWorkspace) -> Vec<&str> {
        let objects = &editor.session.scene().objects;
        (0..editor.visible_row_count())
            .map(|row| objects[editor.row_at(row).0].id.as_str())
            .collect()
    }

    /// Alt+Right and Alt+Left on the focused row open and close the whole
    /// branch; a plain arrow still opens one level.
    #[test]
    fn alt_arrows_open_and_close_a_whole_branch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = tree(&path);
        let disk = std::fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(directory.path().join("editor.json")));
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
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
                    editor.show_workspace(ui, false);
                },
            );
            output.textures_delta.clear();
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        editor.command(Action::CollapseAll);
        assert_eq!(visible(&editor), ["a", "e"]);
        editor.hierarchy_focus = Some((0, false));
        frame(&mut editor, vec![]);
        frame(
            &mut editor,
            vec![key(egui::Key::ArrowRight, egui::Modifiers::ALT)],
        );
        assert_eq!(visible(&editor), ["a", "b", "c", "d", "e"]);
        frame(
            &mut editor,
            vec![key(egui::Key::ArrowLeft, egui::Modifiers::ALT)],
        );
        assert_eq!(visible(&editor), ["a", "e"]);
        // A plain arrow opens one level: b stays closed under a.
        frame(
            &mut editor,
            vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)],
        );
        assert_eq!(visible(&editor), ["a", "b", "d", "e"]);
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert!(!editor.session.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), disk);
    }

    /// What Alt+click on an arrow and the context menu call, and Expand All
    /// and Collapse All through the action dispatch.
    #[test]
    fn branch_and_tree_disclosure_keep_the_scene() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene = tree(&path);
        let disk = std::fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        assert_eq!(editor.visible_row_count(), 6);
        editor.set_branch_collapsed(0, true);
        assert_eq!(visible(&editor), ["a", "e", "f"]);
        // A leaf has nothing to close.
        editor.set_branch_collapsed(5, true);
        assert_eq!(visible(&editor), ["a", "e", "f"]);
        editor.toggle_disclosure(0);
        assert_eq!(visible(&editor), ["a", "b", "d", "e", "f"]);
        editor.set_branch_collapsed(0, false);
        assert_eq!(editor.visible_row_count(), 6);
        // A branch inside another: only b and below.
        editor.set_branch_collapsed(1, true);
        assert_eq!(visible(&editor), ["a", "b", "d", "e", "f"]);

        editor.command(Action::CollapseAll);
        assert_eq!(visible(&editor), ["a", "e"]);
        editor.command(Action::ExpandAll);
        assert_eq!(editor.visible_row_count(), 6);
        assert!(editor.collapsed_objects.is_empty());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert!(!editor.session.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), disk);
    }
}
