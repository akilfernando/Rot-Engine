//! Folders of the Hierarchy through the panel, the commands and Undo.
use super::component_hierarchy_runtime::Row;
use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::ComponentScene;
use rot_scene::{Scene, Session};

struct Rig {
    directory: tempfile::TempDir,
    path: std::path::PathBuf,
    ctx: egui::Context,
}

impl Rig {
    /// Lamp, Tree, Rock with a Moss child, Sun: in this order, no folders.
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("garden")).unwrap()).unwrap();
        for (name, parent) in [
            ("Lamp", None),
            ("Tree", None),
            ("Rock", None),
            ("Moss", Some("rock")),
            ("Sun", None),
        ] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: name.to_lowercase(),
                name: name.into(),
                parent: parent.map(str::to_owned),
                transform: Default::default(),
                enabled: true,
                components: Vec::new(),
            });
        }
        scene.save_new(&path).unwrap();
        Self {
            directory,
            path,
            ctx: egui::Context::default(),
        }
    }

    fn editor(&self) -> ComponentWorkspace {
        let session = ComponentSession::open(&self.path).unwrap();
        let mut editor = ComponentWorkspace::new(self.path.clone(), session);
        let settings = self.directory.path().join("editor.json");
        editor.adopt_workspace(Workspace::at_for_test(settings));
        editor
    }

    fn frame(&self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut output = self.ctx.run_ui(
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
    }

    /// Where the text `label` is drawn, first from the top.
    fn locate(&self, editor: &mut ComponentWorkspace, label: &str) -> egui::Pos2 {
        let output = self.frame(editor, vec![]);
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                // The Inspector, at the other side, has the name too.
                egui::epaint::Shape::Text(text)
                    if text.galley.job.text == label && text.pos.x < 400.0 =>
                {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("{label} is not shown"))
    }

    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(&self, editor: &mut ComponentWorkspace, label: &str) {
        let at = self.locate(editor, label);
        self.frame(editor, vec![egui::Event::PointerMoved(at)]);
        self.frame(editor, vec![Self::pointer(at, true)]);
        self.frame(editor, vec![Self::pointer(at, false)]);
        self.frame(editor, vec![]);
    }

    fn drag(&self, editor: &mut ComponentWorkspace, from: &str, to: &str, dy: f32) {
        let start = self.locate(editor, from);
        let end = self.locate(editor, to) + egui::vec2(0.0, dy);
        self.frame(editor, vec![egui::Event::PointerMoved(start)]);
        self.frame(editor, vec![Self::pointer(start, true)]);
        self.frame(editor, vec![egui::Event::PointerMoved(end)]);
        self.frame(editor, vec![Self::pointer(end, false)]);
        self.frame(editor, vec![]);
    }

    fn key(&self, editor: &mut ComponentWorkspace, key: egui::Key) {
        self.key_with(editor, key, egui::Modifiers::NONE);
    }

    fn key_with(
        &self,
        editor: &mut ComponentWorkspace,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) {
        let event = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        self.frame(editor, vec![event]);
        self.frame(editor, vec![]);
    }
}

/// What the list shows: `Folder/count` and object names, a dot for each
/// step in.
fn listed(editor: &ComponentWorkspace) -> String {
    let scene = editor.session.scene();
    let rows = &editor.runtime_rows;
    (0..rows.count(editor.visible_row_count()))
        .map(|display| match rows.row(display) {
            Row::Folder(row) => {
                let row = editor.arranged.folders[row];
                let name = &scene.folders.list[row.folder].name;
                format!("{}{name}/{}", ".".repeat(row.depth), row.count)
            }
            Row::Authored(row) => {
                let (index, depth) = editor.row_at(row);
                let deeper = editor.arranged.deeper.get(row).copied().unwrap_or(0);
                format!(
                    "{}{}",
                    ".".repeat(depth + deeper),
                    scene.objects[index].name
                )
            }
            Row::Runtime(shown) => {
                let depth = rows.shown[shown].depth;
                format!(
                    "{}<{}>",
                    ".".repeat(depth),
                    rows.object(shown).unwrap().name
                )
            }
            Row::More => "more".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn at(editor: &ComponentWorkspace, id: &str) -> usize {
    let mut objects = editor.session.scene().objects.iter();
    objects.position(|object| object.id == id).unwrap()
}

fn order(editor: &ComponentWorkspace) -> Vec<&str> {
    let objects = &editor.session.scene().objects;
    objects.iter().map(|object| object.name.as_str()).collect()
}

fn selected(editor: &ComponentWorkspace) -> Vec<String> {
    let mut ids: Vec<_> = editor.selection.iter().cloned().collect();
    ids.sort_unstable();
    ids
}

fn named(editor: &ComponentWorkspace, name: &str) -> String {
    let list = &editor.session.scene().folders.list;
    let folder = list.iter().find(|folder| folder.name == name);
    folder.expect("the folder").id.clone()
}

/// Make a folder with `objects` in it and give it a name.
fn folder(rig: &Rig, editor: &mut ComponentWorkspace, name: &str, objects: &[&str]) {
    editor.select(None);
    editor.selection = objects.iter().map(|&id| id.to_owned()).collect();
    editor.rebuild_draft();
    editor.command(if objects.is_empty() {
        Action::NewFolder
    } else {
        Action::FolderFromSelection
    });
    assert_eq!(editor.error, None);
    let mut draft = editor.hierarchy_rename.take().expect("naming it");
    assert!(draft.folder);
    name.clone_into(&mut draft.name);
    editor.commit_hierarchy_rename(&draft).unwrap();
    rig.frame(editor, vec![]);
}

const ORDER: [&str; 5] = ["Lamp", "Tree", "Rock", "Moss", "Sun"];

#[test]
fn commands_make_rename_and_delete_folders_in_one_step_each() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "Lamp Tree Rock .Moss Sun");
    assert!(!editor.runtime_rows.mixed(), "nothing new without folders");
    let steps = |editor: &ComponentWorkspace| editor.session.history_position().0;

    editor.selection = ["lamp", "sun"].map(str::to_owned).into();
    editor.command(Action::FolderFromSelection);
    assert_eq!(steps(&editor), 1);
    assert_eq!(
        editor.session.history_label(true),
        Some(Text::LabelFolderFromSelection.plain())
    );
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "New Folder/2 .Lamp .Sun Tree Rock .Moss");
    // Its name is open to type over.
    rig.frame(&mut editor, vec![egui::Event::Text("Lights".into())]);
    rig.key(&mut editor, egui::Key::Enter);
    assert_eq!(steps(&editor), 2);
    assert_eq!(listed(&editor), "Lights/2 .Lamp .Sun Tree Rock .Moss");
    assert_eq!(order(&editor), ORDER);

    // New Folder with a folder chosen is in it.
    rig.click(&mut editor, "Lights");
    assert_eq!(editor.folder(), Some(named(&editor, "Lights").as_str()));
    editor.command(Action::NewFolder);
    rig.frame(&mut editor, vec![]);
    assert_eq!(
        listed(&editor),
        "Lights/2 .New Folder/0 .Lamp .Sun Tree Rock .Moss"
    );
    rig.key(&mut editor, egui::Key::Escape);
    assert!(editor.hierarchy_rename.is_none());

    // Delete with a folder chosen leaves the objects.
    rig.click(&mut editor, "Lights");
    assert_eq!(selected(&editor), ["lamp", "sun"]);
    editor.command(Action::Delete);
    assert_eq!(steps(&editor), 4);
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "New Folder/0 Lamp Tree Rock .Moss Sun");
    let deleted = editor.session.scene().clone();

    for expected in [
        "Lights/2 .New Folder/0 .Lamp .Sun Tree Rock .Moss",
        "Lights/2 .Lamp .Sun Tree Rock .Moss",
        "New Folder/2 .Lamp .Sun Tree Rock .Moss",
        "Lamp Tree Rock .Moss Sun",
    ] {
        editor.command(Action::Undo);
        rig.frame(&mut editor, vec![]);
        assert_eq!(listed(&editor), expected);
    }
    assert!(!editor.session.is_dirty());
    for _ in 0..4 {
        editor.command(Action::Redo);
    }
    assert_eq!(editor.session.scene(), &deleted);
}

#[test]
fn a_child_is_not_taken_from_its_parent_by_folder_from_selection() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    editor.selection = ["lamp", "moss"].map(str::to_owned).into();
    editor.command(Action::FolderFromSelection);
    assert_eq!(
        editor.error.as_deref(),
        Some("Moss has a parent. Only objects at the top go in a folder.")
    );
    assert_eq!(editor.session.revision(), 0);
}

#[test]
fn dragging_puts_objects_and_folders_in_and_out() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Lights", &["lamp"]);
    folder(&rig, &mut editor, "Plants", &["tree"]);
    assert_eq!(
        listed(&editor),
        "Lights/1 .Lamp Plants/1 .Tree Rock .Moss Sun"
    );
    let start = editor.session.history_position().0;
    // The whole selection goes along.
    rig.click(&mut editor, "Sun");
    rig.drag(&mut editor, "Sun", "Lights", 0.0);
    assert_eq!(
        listed(&editor),
        "Lights/2 .Lamp .Sun Plants/1 .Tree Rock .Moss"
    );
    // A child leaves its parent for the folder.
    rig.drag(&mut editor, "Moss", "Plants", 7.0);
    assert_eq!(
        listed(&editor),
        "Lights/2 .Lamp .Sun Plants/2 .Tree .Moss Rock"
    );
    assert_eq!(order(&editor), ORDER);
    // A folder into a folder, beside one, and out by the scene's row.
    rig.drag(&mut editor, "Plants", "Lights", 0.0);
    assert_eq!(
        listed(&editor),
        "Lights/4 .Plants/2 ..Tree ..Moss .Lamp .Sun Rock"
    );
    // A folder cannot go into one that is in it.
    let revision = editor.session.revision();
    rig.drag(&mut editor, "Lights", "Plants", 0.0);
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(
        editor.error.take().as_deref(),
        Some("Lights cannot go inside itself.")
    );
    let root = Text::ComponentSceneRoot.plain();
    rig.drag(&mut editor, "Plants", root, 0.0);
    assert_eq!(
        listed(&editor),
        "Lights/2 .Lamp .Sun Plants/2 .Tree .Moss Rock"
    );
    rig.drag(&mut editor, "Plants", "Lights", -8.0);
    assert_eq!(
        listed(&editor),
        "Plants/2 .Tree .Moss Lights/2 .Lamp .Sun Rock"
    );
    assert_eq!(order(&editor), ORDER, "no drop on a folder moved an object");
    // An object dropped on the scene's row leaves its folder.
    rig.drag(&mut editor, "Lamp", root, 0.0);
    assert_eq!(
        listed(&editor),
        "Plants/2 .Tree .Moss Lights/1 .Sun Lamp Rock"
    );
    assert_eq!(order(&editor), ORDER);
    // Beside an object in a folder: there, and moved in the scene.
    rig.drag(&mut editor, "Rock", "Sun", 8.0);
    assert_eq!(
        listed(&editor),
        "Plants/2 .Tree .Moss Lights/2 .Sun .Rock Lamp"
    );
    assert_eq!(order(&editor), ["Lamp", "Tree", "Moss", "Sun", "Rock"]);
    // Onto an object: its child, in its folder.
    rig.drag(&mut editor, "Lamp", "Tree", 0.0);
    assert_eq!(
        listed(&editor),
        "Plants/2 .Tree ..Lamp .Moss Lights/2 .Sun .Rock"
    );
    let steps = editor.session.history_position().0 - start;
    assert_eq!(steps, 8, "one step for each drop that did something");
    let last = editor.session.scene().clone();
    for _ in 0..steps {
        editor.command(Action::Undo);
        editor.session.scene().validate().unwrap();
    }
    rig.frame(&mut editor, vec![]);
    assert_eq!(
        listed(&editor),
        "Lights/1 .Lamp Plants/1 .Tree Rock .Moss Sun"
    );
    for _ in 0..steps {
        editor.command(Action::Redo);
    }
    assert_eq!(editor.session.scene(), &last);
}

#[test]
fn a_click_selects_what_is_inside_and_another_choice_ends_it() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    folder(&rig, &mut editor, "Lights", &["lamp"]);
    let (lights, stones) = (named(&editor, "Lights"), named(&editor, "Stones"));
    editor.move_folder(&stones, &FolderPlace::In(Some(lights.clone())));
    rig.click(&mut editor, "Lights");
    assert_eq!(selected(&editor), ["lamp", "rock"]);
    // The one object of a folder is not the folder.
    rig.click(&mut editor, "Stones");
    assert_eq!(selected(&editor), ["rock"]);
    assert_eq!(editor.folder(), Some(stones.as_str()));
    rig.click(&mut editor, "Rock");
    assert_eq!(selected(&editor), ["rock"]);
    assert_eq!(editor.folder(), None);
    editor.command(Action::Rename);
    assert!(!editor.hierarchy_rename.take().unwrap().folder);
    // Ctrl adds what is inside.
    editor.select(Some("sun".into()));
    editor.select_folder(lights.clone(), true);
    assert_eq!(selected(&editor), ["lamp", "rock", "sun"]);
    assert_eq!(editor.folder(), None);
    // What changes the folder's objects ends the choice.
    editor.select_folder(lights.clone(), false);
    editor.put_in_folder(&["sun".into()], Some(&lights));
    assert_eq!(editor.folder(), None);
    // Deleting the last object leaves the folder, and Undo brings it back
    // into it.
    editor.select(Some("rock".into()));
    editor.command(Action::Delete);
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "Lights/2 .Stones/0 .Lamp .Sun Tree");
    rig.click(&mut editor, "Stones");
    assert!(editor.selection.is_empty());
    assert_eq!(editor.folder(), Some(stones.as_str()));
    editor.command(Action::Undo);
    rig.frame(&mut editor, vec![]);
    assert_eq!(
        listed(&editor),
        "Lights/3 .Stones/1 ..Rock ...Moss .Lamp .Sun Tree"
    );
}

#[test]
fn eye_and_lock_reach_everything_below_and_what_is_added_later() {
    let rig = Rig::new();
    let disk = std::fs::read(&rig.path).unwrap();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    folder(&rig, &mut editor, "All", &[]);
    let (all, stones) = (named(&editor, "All"), named(&editor, "Stones"));
    editor.move_folder(&stones, &FolderPlace::In(Some(all.clone())));
    let revision = editor.session.revision();
    let flags = |editor: &ComponentWorkspace, id: &str| {
        let index = at(editor, id);
        let flags = editor.view_flags.get(index).copied().unwrap_or_default();
        (flags.eye, flags.hidden, flags.locked)
    };
    editor.set_folder_flag(Flag::Hidden, true, all.clone());
    assert_eq!(flags(&editor, "rock"), (true, true, false));
    assert_eq!(flags(&editor, "moss"), (true, true, false));
    assert_eq!(flags(&editor, "lamp"), (false, false, false));
    editor.set_folder_flag(Flag::Locked, true, stones.clone());
    assert_eq!(flags(&editor, "moss"), (true, true, true));
    assert_eq!(editor.session.revision(), revision, "not the scene's");
    // Added later: hidden and locked with the rest, and not when taken out.
    editor.put_in_folder(&["lamp".into()], Some(&stones));
    assert_eq!(flags(&editor, "lamp"), (true, true, true));
    editor.put_in_folder(&["lamp".into()], None);
    assert_eq!(flags(&editor, "lamp"), (false, false, false));
    // Grouping refuses what is locked, by its folder too.
    editor.selection = ["rock", "lamp"].map(str::to_owned).into();
    editor.command(Action::GroupSelection);
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::GroupSelectionLocked.plain())
    );
    editor.set_folders_closed(vec![stones.clone()], true);
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "All/1 .Stones/1 Lamp Tree Sun");
    // Kept with the editor's settings for this scene, not in the scene.
    assert!(editor.save());
    let saved = std::fs::read(&rig.path).unwrap();
    assert_ne!(saved, disk);
    let saved = String::from_utf8(saved).unwrap();
    assert!(!saved.contains("closed") && !saved.contains("locked"));
    drop(editor);
    let mut editor = rig.editor();
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "All/1 .Stones/1 Lamp Tree Sun");
    assert_eq!(flags(&editor, "moss"), (true, true, true));
    editor.set_folder_flag(Flag::Hidden, false, all);
    assert_eq!(flags(&editor, "moss"), (false, false, true));
    // Showing what is selected opens the folder it is in.
    let rock = at(&editor, "rock");
    editor.reveal_hierarchy_ancestors(rock);
    rig.frame(&mut editor, vec![]);
    assert_eq!(
        listed(&editor),
        "All/1 .Stones/1 ..Rock ...Moss Lamp Tree Sun"
    );
}

#[test]
fn arrow_keys_walk_through_folders() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    rig.click(&mut editor, "Stones");
    let stones = named(&editor, "Stones");
    let is_folder = |editor: &ComponentWorkspace| editor.folder() == Some(stones.as_str());
    assert!(is_folder(&editor));
    rig.key(&mut editor, egui::Key::ArrowLeft);
    assert_eq!(listed(&editor), "Stones/1 Lamp Tree Sun");
    rig.key(&mut editor, egui::Key::ArrowDown);
    assert_eq!(selected(&editor), ["lamp"]);
    rig.key(&mut editor, egui::Key::ArrowUp);
    assert!(is_folder(&editor));
    rig.key(&mut editor, egui::Key::ArrowRight);
    assert_eq!(listed(&editor), "Stones/1 .Rock ..Moss Lamp Tree Sun");
    rig.key(&mut editor, egui::Key::ArrowRight);
    assert_eq!(selected(&editor), ["rock"]);
    assert!(!is_folder(&editor));
    rig.key(&mut editor, egui::Key::ArrowDown);
    assert_eq!(selected(&editor), ["moss"]);
    rig.key(&mut editor, egui::Key::ArrowLeft);
    assert_eq!(selected(&editor), ["rock"]);
    // Close Rock, then on to the folder it is in.
    rig.key(&mut editor, egui::Key::ArrowLeft);
    assert_eq!(listed(&editor), "Stones/1 .Rock Lamp Tree Sun");
    rig.key(&mut editor, egui::Key::ArrowLeft);
    assert!(is_folder(&editor));
    rig.key(&mut editor, egui::Key::F2);
    assert!(editor.hierarchy_rename.as_ref().unwrap().folder);
}

#[test]
fn name_order_sorts_folders_first_and_keeps_the_scene() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "b10", &["sun", "lamp"]);
    folder(&rig, &mut editor, "b2", &["rock"]);
    let scene = editor.session.scene().clone();
    assert_eq!(listed(&editor), "b10/2 .Lamp .Sun b2/1 .Rock ..Moss Tree");
    editor.set_hierarchy_by_name(true);
    rig.frame(&mut editor, vec![]);
    assert_eq!(listed(&editor), "b2/1 .Rock ..Moss b10/2 .Lamp .Sun Tree");
    assert_eq!(editor.session.scene(), &scene);
    // Between two folders is no place while sorted: the drop is into one.
    rig.drag(&mut editor, "b2", "b10", -8.0);
    assert_eq!(
        listed(&editor),
        "b10/3 .b2/1 ..Rock ...Moss .Lamp .Sun Tree"
    );
}

/// Move Up goes past the objects of other folders to the one before it in
/// the list.
#[test]
fn move_up_stays_among_the_objects_of_one_folder() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Lights", &["lamp", "sun"]);
    let scene = editor.session.scene().clone();
    let sun = at(&editor, "sun");
    let lamp = at(&editor, "lamp");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let enabled = |index: usize| {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let _ = sibling_move_items(ui, &scene, index, &HashSet::new(), false);
        });
        output.textures_delta.clear();
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        [Text::ComponentMoveUp, Text::ComponentMoveDown].map(|label| {
            let named = |node: &&egui::accesskit::Node| node.label() == Some(label.plain());
            let mut nodes = nodes.iter().map(|(_, node)| node);
            !nodes.find(named).expect("Move button").is_disabled()
        })
    };
    assert_eq!(enabled(sun), [true, false]);
    assert_eq!(enabled(lamp), [false, true]);
}

#[test]
fn long_chains_of_folders_are_listed_without_deep_calls() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    let mut scene = editor.session.scene().clone();
    const DEPTH: usize = 5_000;
    scene.folders.list = (0..DEPTH)
        .rev()
        .map(|n| SceneFolder {
            id: format!("f{n}"),
            name: "F".into(),
            parent: n.checked_sub(1).map(|above| format!("f{above}")),
        })
        .collect();
    let deepest = format!("f{}", DEPTH - 1);
    scene.folders.objects.insert("rock".into(), deepest);
    editor.session = ComponentSession::new(scene).unwrap();
    editor.scene_view.locked_folders.insert("f0".into());
    editor.refresh();
    editor.select_folder("f0".into(), false);
    assert_eq!(selected(&editor), ["rock"]);
    rig.frame(&mut editor, vec![]);
    assert_eq!(editor.arranged.folders.len(), DEPTH);
    assert_eq!(editor.arranged.deeper[0], DEPTH);
    let rock = at(&editor, "rock");
    assert!(editor.view_flags[rock].locked);
}

#[test]
fn a_locked_folder_with_no_object_does_not_stop_a_group() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Empty", &[]);
    let empty = named(&editor, "Empty");
    editor.set_folder_flag(Flag::Locked, true, empty);
    editor.selection = ["lamp", "tree"].map(str::to_owned).into();
    editor.command(Action::GroupSelection);
    assert_eq!(editor.error, None);
    assert_eq!(editor.session.scene().objects.len(), 6);
}

/// Selecting the same objects by other means is not choosing the folder.
#[test]
fn a_new_selection_of_the_same_objects_ends_the_choice_of_a_folder() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock", "lamp"]);
    let stones = named(&editor, "Stones");
    editor.select_folder(stones.clone(), false);
    let both = vec!["rock".to_owned(), "lamp".into()];
    editor.apply_panel_selection(&rig.ctx, DeferredSelection::Objects(both));
    assert_eq!(editor.folder(), None);
    editor.command(Action::Delete);
    assert_eq!(order(&editor), ["Tree", "Sun"]);
    assert_eq!(editor.session.scene().folders.list.len(), 1);
    editor.command(Action::Undo);
    // All that is listed is what the folder holds.
    let all: Vec<String> = ["tree", "sun"].map(str::to_owned).into();
    editor.put_in_folder(&all, Some(&stones));
    let rock = at(&editor, "rock");
    editor.set_branch_collapsed(rock, true);
    editor.select_folder(stones, false);
    editor.command(Action::SelectAll);
    assert_eq!(editor.folder(), None);
}

#[test]
fn shift_and_an_arrow_go_past_a_folder_and_keep_the_range() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "A", &["lamp", "tree"]);
    folder(&rig, &mut editor, "B", &["sun"]);
    rig.click(&mut editor, "Tree");
    for _ in 0..2 {
        rig.key_with(&mut editor, egui::Key::ArrowDown, egui::Modifiers::SHIFT);
    }
    assert_eq!(selected(&editor), ["sun", "tree"]);
}

#[test]
fn folder_from_selection_stays_in_the_folder_when_a_child_is_selected_too() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    let stones = named(&editor, "Stones");
    editor.selection = ["rock", "moss"].map(str::to_owned).into();
    editor.command(Action::FolderFromSelection);
    assert_eq!(editor.error, None);
    let folders = &editor.session.scene().folders;
    assert_eq!(folders.list.len(), 2);
    let made = folders.list.iter().find(|folder| folder.id != stones);
    assert_eq!(made.unwrap().parent, Some(stones));
}

/// The Edit menu offers for a chosen folder what F2 and Delete do, however
/// many objects are in it.
#[test]
fn the_edit_menu_renames_and_deletes_a_chosen_folder() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    rig.ctx.enable_accesskit();
    for objects in [&["rock", "lamp"][..], &[]] {
        folder(&rig, &mut editor, "Stones", objects);
        let stones = named(&editor, "Stones");
        editor.select_folder(stones, false);
        rig.click(&mut editor, "Edit");
        let output = rig.frame(&mut editor, vec![]);
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        let item = |name: &str| {
            let mut nodes = nodes.iter().map(|(_, node)| node);
            nodes
                .find(|node| node.label().is_some_and(|label| label.starts_with(name)))
                .unwrap_or_else(|| panic!("no {name}"))
                .is_disabled()
        };
        assert!(!item("Rename"));
        assert!(item("Duplicate"));
        rig.click(&mut editor, "Delete");
        assert!(editor.session.scene().folders.list.is_empty());
        assert_eq!(editor.session.scene().objects.len(), 5);
    }
}

/// The eye, the lock and the arrow of a folder change no scene, so they work
/// while an edit is open, as those of an object do.
#[test]
fn a_folder_folds_while_an_edit_is_open() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    let stones = named(&editor, "Stones");
    editor.begin_display();
    assert!(editor.authored_edit_pending());
    let revision = editor.session.revision();
    editor.apply_folder_action(&rig.ctx, FolderAction::Fold(stones.clone(), true));
    assert!(editor.scene_view.closed_folders.contains(&stones));
    let hide = FolderAction::Flag(Flag::Hidden, true, stones.clone());
    editor.apply_folder_action(&rig.ctx, hide);
    assert!(editor.scene_view.hidden_folders.contains(&stones));
    editor.apply_folder_action(&rig.ctx, FolderAction::Delete(stones));
    assert_eq!(editor.session.revision(), revision);
}

#[test]
fn copies_go_where_the_folder_says() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    folder(&rig, &mut editor, "All", &["lamp"]);
    let (all, stones) = (named(&editor, "All"), named(&editor, "Stones"));
    editor.move_folder(&stones, &FolderPlace::In(Some(all.clone())));
    editor.select(Some("sun".into()));
    editor.command(Action::Copy);
    // Chosen folder: there, not in the inner one its last object is in.
    editor.select_folder(all, false);
    editor.command(Action::Paste);
    assert_eq!(editor.error, None);
    rig.frame(&mut editor, vec![]);
    assert_eq!(
        listed(&editor),
        "All/3 .Stones/1 ..Rock ...Moss .Lamp .Sun Tree Sun"
    );
    // An empty folder too.
    folder(&rig, &mut editor, "New", &[]);
    let empty = named(&editor, "New");
    editor.select_folder(empty, false);
    editor.command(Action::Paste);
    rig.frame(&mut editor, vec![]);
    assert!(listed(&editor).contains("New/1 .Sun"));
    // Duplicate stays beside the original.
    editor.select(Some("rock".into()));
    editor.command(Action::Duplicate);
    rig.frame(&mut editor, vec![]);
    assert!(listed(&editor).contains(".Stones/2 ..Rock ...Moss ..Rock ...Moss .Lamp"));
}

#[test]
fn search_finds_folders_and_names_the_folder_of_a_hit() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    folder(&rig, &mut editor, "Old Stones", &["sun"]);
    let (stones, old) = (named(&editor, "Stones"), named(&editor, "Old Stones"));
    editor.move_folder(&stones, &FolderPlace::In(Some(old.clone())));
    editor.set_folders_closed(vec![old.clone(), stones.clone()], true);
    editor.select(None);
    rig.ctx.enable_accesskit();
    let results = |editor: &mut ComponentWorkspace, query: &str| -> Vec<String> {
        query.clone_into(&mut editor.hierarchy_search.query);
        rig.frame(editor, vec![]);
        let output = rig.frame(editor, vec![]);
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .filter(|label| label.contains(" · ") && !label.contains("Lock"))
            .map(str::to_owned)
            .collect()
    };
    let found = results(&mut editor, "ston");
    assert!(
        found.contains(&"Old Stones · Scene Root · Folder".to_owned()),
        "{found:?}"
    );
    assert!(found.contains(&"Stones · Old Stones · Folder".to_owned()));
    let found = results(&mut editor, "moss");
    assert_eq!(found, ["Moss · moss · Old Stones / Stones / Rock"]);
    assert!(results(&mut editor, "t:light ston").is_empty());
    // A chosen folder is shown with what is in it selected.
    results(&mut editor, "ston");
    let at = rig.locate(&mut editor, "Stones");
    rig.frame(&mut editor, vec![egui::Event::PointerMoved(at)]);
    rig.frame(&mut editor, vec![Rig::pointer(at, true)]);
    rig.frame(&mut editor, vec![Rig::pointer(at, false)]);
    rig.frame(&mut editor, vec![]);
    assert!(!editor.hierarchy_search.is_active());
    assert_eq!(editor.folder(), Some(stones.as_str()));
    assert_eq!(listed(&editor), "Old Stones/2 .Stones/1 .Sun Lamp Tree");
}

#[test]
fn an_app_reads_and_edits_folders_with_one_step_each() {
    let rig = Rig::new();
    let mut editor = rig.editor();
    let call = |editor: &mut ComponentWorkspace, op: &str, mut args: serde_json::Value| {
        args["expected_session_token"] = "app".into();
        args["expected_revision"] = editor.session.revision().to_string().into();
        editor.ai_command("app", op, &args)
    };
    let edit = |editor: &mut ComponentWorkspace, args: serde_json::Value| {
        let steps = editor.session.history_position().0;
        let result = call(editor, "scene_folder_edit", args);
        assert_eq!(result["result"]["changed"], true, "{result}");
        assert_eq!(editor.session.history_position().0, steps + 1);
        result["result"]["folder_id"].as_str().map(str::to_owned)
    };
    use serde_json::json;
    let lights = edit(
        &mut editor,
        json!({"action":"create","name":"Lights","object_ids":["lamp","sun"]}),
    )
    .unwrap();
    let inner = edit(
        &mut editor,
        json!({"action":"create","name":"Inner","parent_id":lights}),
    )
    .unwrap();
    edit(
        &mut editor,
        json!({"action":"put","folder_id":inner,"object_ids":["rock"]}),
    );
    edit(
        &mut editor,
        json!({"action":"rename","folder_id":inner,"name":"Stones"}),
    );
    let page = editor.ai_command("app", "scene_inspect", &json!({}));
    let page = &page["result"];
    assert_eq!(page["folder_count"], 2);
    assert_eq!(
        page["folders"][1],
        json!({"id":inner,"name":"Stones","parent_id":lights})
    );
    assert_eq!(page["object_count"], 5);
    let of = |index: usize| page["objects"][index]["folder_id"].clone();
    assert_eq!([of(0), of(2)], [json!(lights), json!(inner)]);
    assert!(page["objects"][1].get("folder_id").is_none());
    assert!(page["objects"][3].get("folder_id").is_none(), "a child");
    let found = editor.ai_command("app", "scene_inspect", &json!({"search":"moss"}));
    let found = &found["result"]["objects"][0];
    assert_eq!(found["folder_path"], json!(["Lights", "Stones"]));
    assert_eq!(found["parent_path"], json!(["Rock"]));
    let found = editor.ai_command("app", "scene_inspect", &json!({"search":"STON"}));
    assert_eq!(found["result"]["folders"][0]["id"], json!(inner));
    assert_eq!(found["result"]["match_count"], 0);

    // To the top, where it is, changes nothing: it stays in its folder.
    let same = call(
        &mut editor,
        "scene_reparent",
        json!({"object_id":"rock","parent_id":null}),
    );
    assert_eq!(same["result"]["changed"], false, "{same}");
    call(
        &mut editor,
        "scene_reparent",
        json!({"object_id":"tree","after_id":"lamp"}),
    );
    assert_eq!(editor.session.scene().folder_of("tree"), Some(&*lights));
    call(
        &mut editor,
        "scene_reparent",
        json!({"object_id":"tree","parent_id":"rock"}),
    );
    assert_eq!(editor.session.scene().folders.folder_of("tree"), None);
    let revision = editor.session.revision();
    for (args, message) in [
        (
            json!({"action":"move","folder_id":lights,"parent_id":inner}),
            "Lights cannot go inside itself.",
        ),
        (
            json!({"action":"delete","folder_id":"none"}),
            "Folder none was not found.",
        ),
    ] {
        let refused = call(&mut editor, "scene_folder_edit", args);
        assert_eq!(refused["error"]["message"], message, "{refused}");
    }
    for args in [
        json!({"action":"open"}),
        json!({"action":"create","name":"A","folder_id":"b"}),
        json!({"action":"move","folder_id":lights}),
        json!({"action":"put","folder_id":7,"object_ids":["lamp"]}),
        json!({"action":"put","folder_id":null,"object_ids":["gone"]}),
        json!({"action":"rename","folder_id":lights,"name":""}),
    ] {
        let refused = call(&mut editor, "scene_folder_edit", args.clone());
        assert!(refused["error"].is_object(), "{args}: {refused}");
    }
    assert_eq!(editor.session.revision(), revision);
    edit(
        &mut editor,
        json!({"action":"move","folder_id":inner,"before_id":lights}),
    );
    edit(&mut editor, json!({"action":"delete","folder_id":lights}));
    edit(
        &mut editor,
        json!({"action":"put","folder_id":null,"object_ids":["rock"]}),
    );
    assert_eq!(editor.session.scene().folders.list.len(), 1);
    assert!(editor.session.scene().folders.objects.is_empty());
}

/// A prefab made of an object in a folder has none and its instance stays
/// where it is. An exported package copies a scene as it is on disk.
#[test]
fn a_prefab_has_no_folder_and_a_package_copies_the_scene_whole() {
    use crate::scene_editor::asset_packages;
    let rig = Rig::new();
    let mut editor = rig.editor();
    folder(&rig, &mut editor, "Stones", &["rock"]);
    let before = editor.session.scene().clone();
    editor.select(Some("rock".into()));
    editor.command(Action::SaveAsPrefab);
    assert_eq!(editor.error, None);
    let scene = editor.session.scene();
    assert_eq!(scene.prefabs.len(), 1);
    assert_eq!(scene.folders, before.folders);
    assert_eq!(listed(&editor), "Stones/1 .Rock ..Moss Lamp Tree Sun");
    let prefabs = serde_json::to_value(&scene.prefabs).unwrap();
    assert!(!prefabs.to_string().contains("folders"));
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);

    let root = rig.directory.path();
    let (from, to) = (root.join("from"), root.join("to"));
    std::fs::create_dir_all(from.join("Assets/Rooms")).unwrap();
    std::fs::create_dir_all(to.join("Assets")).unwrap();
    let file = from.join("Assets/Rooms/room.scene.json");
    before.save_new(&file).unwrap();
    let package = root.join("rooms.rotpackage");
    let rooms = std::path::Path::new("Assets/Rooms");
    asset_packages::export(&from, rooms, &package).unwrap();
    asset_packages::import(&to, &package).unwrap();
    let copy = to.join("Assets/Rooms/room.scene.json");
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&file).unwrap());
    let copy = ComponentSession::open(&copy).unwrap();
    assert_eq!(copy.scene().folders, before.folders);
}

/// Play starts from the scene without its folders. The Hierarchy still shows
/// them, with what the game makes under its own parents.
#[test]
fn play_has_no_folders_and_the_list_keeps_them() {
    let mut play = component_hierarchy_runtime::tests::Play::new();
    let editor = &mut play.editor;
    let revision = editor.session.revision();
    editor
        .session
        .create_folder(revision, "f", "Set", None, &["fence", "crate"])
        .unwrap();
    editor.refresh();
    let before = editor.session.scene().clone();
    play.step_to(2);
    let editor = &mut play.editor;
    let running = editor.runtime_rows.scene().expect("a running scene");
    assert!(running.folders.is_empty());
    assert!(running.objects.len() > before.objects.len());
    let shown = listed(editor);
    assert_eq!(
        shown,
        "Set/2 .Crate ..Lid .Fence Spawner .<Crate> ..<Lid> .<Crate> ..<Lid>"
    );
    // Sorting while the game runs does not start it again.
    let tick_of = |editor: &ComponentWorkspace| editor.live_inspector_frame().unwrap().tick;
    let tick = tick_of(editor);
    editor.put_in_folder(&["spawner".into()], Some("f"));
    assert_eq!(editor.error, None);
    play.frame(vec![]);
    play.step_to(tick + 1);
    let editor = &mut play.editor;
    assert_eq!(tick_of(editor), tick + 1);
    assert!(listed(editor).starts_with("Set/3 .Spawner ..<Crate> ...<Lid> ..<Crate>"));
    // With no folder left the runtime rows are as before.
    editor.delete_folder("f");
    play.frame(vec![]);
    assert!(listed(&play.editor).starts_with("Spawner .<Crate> ..<Lid> .<Crate>"));
}

/// Each of two open scenes has its own folders, of the same name and here
/// even the same ID.
#[test]
fn two_open_scenes_keep_their_own_folders() {
    use open_scenes::tests::{beside, hierarchy, project};
    let (_folder, mut editor) = project(&["town.scene.json", "park.scene.json"]);
    beside(&mut editor, "park.scene.json");
    let number = editor.open_scenes.others[0].number();
    let make = |editor: &mut ComponentWorkspace, name: &str, objects: &[&str]| {
        let revision = editor.session.revision();
        editor
            .session
            .create_folder(revision, "f", name, None, objects)
            .unwrap();
        editor.refresh();
    };
    make(&mut editor, "Lights", &["own"]);
    editor.set_folder_flag(Flag::Locked, true, "f".into());
    editor.activate_scene(number, None).unwrap();
    make(&mut editor, "Lights", &[]);
    assert!(editor.folder_flags.iter().all(|flags| !flags.locked));
    // Town, beside, lists its folder and what is in it, still locked.
    let said = hierarchy(&mut editor);
    let lights = said.iter().filter(|line| line.as_str() == "Lights");
    assert_eq!(lights.count(), 2, "{said:?}");
    let own = "Object of town.scene.json";
    assert!(said.iter().any(|line| line == own), "{said:?}");
    editor.fold_folder_beside(0, "f");
    let said = hierarchy(&mut editor);
    assert!(said.iter().all(|line| line != own), "{said:?}");
    let town = editor.open_scenes.others[0].number();
    // Moved there, an object joins the folder of the same name.
    editor.put_in_folder(&["own".into()], Some("f"));
    editor.move_to_scene(town, Some("own"));
    assert_eq!(editor.error, None);
    assert!(editor.session.scene().folders.objects.is_empty());
    let there = editor.open_scenes.others[0].document.session.scene();
    assert_eq!(there.folders.list.len(), 1);
    assert_eq!(there.folders.objects.len(), 2);
    editor.command(Action::Undo);
    let there = editor.open_scenes.others[0].document.session.scene();
    assert_eq!(there.folders.objects.len(), 1);
    assert_eq!(editor.session.scene().folder_of("own"), Some("f"));
    editor.activate_scene(town, None).unwrap();
    let own = at(&editor, "own");
    assert!(editor.view_flags[own].locked);
    assert_eq!(editor.arranged.folders.len(), 1);
}

/// A frame of the Hierarchy and a drop, with 10,000 objects in 200 folders
/// and in none. As built and run; not asserted.
#[test]
#[ignore = "benchmark: cargo test -p rot-editor benchmark_hierarchy_folders -- --ignored --nocapture"]
fn benchmark_hierarchy_folders() {
    use std::time::Instant;
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("load {}", load().trim());
    // The first pass of each warms up the process; read the second.
    for folders in [0, 200, 0, 200] {
        let rig = Rig::new();
        let mut editor = rig.editor();
        let mut scene = editor.session.scene().clone();
        scene.objects = (0..10_000)
            .map(|n| component_hierarchy_runtime::tests::node(&format!("o{n}"), "Prop", None))
            .collect();
        for (n, object) in scene.objects.iter_mut().enumerate() {
            object.name = format!("Prop {n}");
            object.transform.translation = [(n % 100) as f32, 0.0, (n / 100) as f32];
        }
        for n in 0..folders {
            scene.folders.list.push(SceneFolder {
                id: format!("f{n}"),
                name: format!("Folder {n}"),
                // Every tenth holds the nine after it.
                parent: (n % 10 != 0).then(|| format!("f{}", n / 10 * 10)),
            });
        }
        if folders > 0 {
            for n in 0..10_000 {
                let folder = format!("f{}", n % folders);
                scene.folders.objects.insert(format!("o{n}"), folder);
            }
        }
        editor.session = ComponentSession::new(scene).unwrap();
        editor.refresh();
        let median = |mut times: Vec<f64>| {
            times.sort_by(f64::total_cmp);
            (times[times.len() / 2], times[times.len() * 95 / 100])
        };
        let mut frames = Vec::new();
        for frame in 0..130 {
            let start = Instant::now();
            let output = rig.frame(&mut editor, vec![]);
            std::hint::black_box(rig.ctx.tessellate(output.shapes, output.pixels_per_point));
            if frame >= 10 {
                frames.push(start.elapsed().as_secs_f64() * 1_000.0);
            }
        }
        // The drop: the edit, Undo's inverse, validation and the rows.
        let mut place = Vec::new();
        let mut sort = Vec::new();
        for n in 0..20 {
            let start = Instant::now();
            editor.move_in_hierarchy(
                Some(&format!("o{}", 9_000 + n)),
                HierarchyDestination::Sibling {
                    id: format!("o{n}"),
                    before: true,
                },
            );
            rig.frame(&mut editor, vec![]);
            place.push(start.elapsed().as_secs_f64() * 1_000.0);
            assert_eq!(editor.error, None);
            if folders > 0 {
                let start = Instant::now();
                let to = format!("f{}", (n * 7 + 3) % folders);
                editor.put_in_folder(&[format!("o{}", 5_000 + n)], Some(&to));
                rig.frame(&mut editor, vec![]);
                sort.push(start.elapsed().as_secs_f64() * 1_000.0);
                assert_eq!(editor.error, None);
            }
        }
        let (frame, late) = median(frames);
        let (drop, _) = median(place);
        println!("bench {folders} folders · frame p50 {frame:.2} ms p95 {late:.2} ms · drop beside an object and the next frame p50 {drop:.1} ms");
        if !sort.is_empty() {
            let (sort, _) = median(sort);
            println!(
                "bench {folders} folders · drop on a folder and the next frame p50 {sort:.1} ms"
            );
        }
    }
    println!("load {}", load().trim());
}
