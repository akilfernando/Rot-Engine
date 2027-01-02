use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "component_asset_scripts_tests.rs"]
mod import_scripts;
#[path = "component_asset_keys_tests.rs"]
mod keys;

const WAIT: Duration = Duration::from_secs(60);

fn png(shade: u8, size: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&vec![shade; (size * size * 3) as usize])
        .unwrap();
    bytes
}

/// An open project whose Assets pane or asset Inspector is drawn on its own.
struct Rig {
    dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    nodes: Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>,
    patience: Duration,
}

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Assets,
    Details,
    Address,
    /// The whole editor window, with its shortcuts and menus.
    Window,
}

impl Rig {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        Self::patient(files, WAIT)
    }

    /// A project whose steps may each take up to `patience`.
    fn patient(files: &[(&str, Vec<u8>)], patience: Duration) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("labels")).unwrap(),
        )
        .unwrap()
        .save_new(&path)
        .unwrap();
        fs::create_dir(dir.path().join("Assets")).unwrap();
        for (source, bytes) in files {
            let file = dir.path().join(source);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
            path.with_extension("editor.json"),
        ));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut rig = Self {
            dir,
            editor,
            ctx,
            nodes: Vec::new(),
            patience,
        };
        rig.until("the first import", |editor| editor.assets.is_some());
        rig
    }

    fn textures(count: u8) -> Self {
        let files: Vec<_> = (0..count)
            .map(|index| (format!("Assets/wall{index:03}.png"), png(index, 64)))
            .collect();
        let files: Vec<_> = files
            .iter()
            .map(|(source, bytes)| (source.as_str(), bytes.clone()))
            .collect();
        Self::new(&files)
    }

    fn poll(&mut self) {
        self.editor.poll_asset_write(&self.ctx, false);
        self.editor.poll_import_edits(&self.ctx);
        self.editor.poll_assets(&self.ctx);
        self.editor.asset_import_frame(&self.ctx, false);
    }

    fn until(&mut self, what: &str, done: impl Fn(&ComponentWorkspace) -> bool) {
        let limit = Instant::now() + self.patience;
        loop {
            self.poll();
            if done(&self.editor) {
                return;
            }
            assert!(
                Instant::now() < limit,
                "waiting for {what}: {:?} {:?}",
                self.editor.asset_import_error,
                self.editor.error
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn settle(&mut self) {
        self.until("the batch", |editor| !editor.asset_worker_busy());
    }

    fn frame(&mut self, pane: Pane, mut events: Vec<egui::Event>) {
        let modifiers = events
            .iter()
            .find_map(|event| match event {
                egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ui| match pane {
                Pane::Assets => editor.assets_panel(ui, false),
                Pane::Address => editor.asset_address_controls(ui, false),
                Pane::Details if editor.asset_browser.has_several() => {
                    editor.several_assets_inspector(ui, false)
                }
                Pane::Details => editor.asset_label_controls(ui, false),
                Pane::Window => {
                    editor.show_workspace(ui, true);
                }
            },
        );
        output.textures_delta.clear();
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
    }

    fn find(&mut self, pane: Pane, name: &str) -> Option<(egui::accesskit::NodeId, egui::Rect)> {
        self.frame(pane, Vec::new());
        let named: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.label().or(node.value()) == Some(name))
            .collect();
        // The name of a field stands for the control it names.
        let field = self.nodes.iter().find(|(_, node)| {
            let names = node.labelled_by();
            named.iter().any(|(id, _)| names.contains(id))
        });
        let (id, node) = field.or_else(|| named.first().copied())?;
        let bounds = node.bounds()?;
        Some((
            *id,
            egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            ),
        ))
    }

    fn click(&mut self, pane: Pane, name: &str, modifiers: egui::Modifiers) {
        self.press(pane, name, egui::PointerButton::Primary, modifiers);
    }

    fn press(
        &mut self,
        pane: Pane,
        name: &str,
        button: egui::PointerButton,
        modifiers: egui::Modifiers,
    ) {
        let (_, rect) = self.find(pane, name).unwrap_or_else(|| {
            let names: Vec<_> = self
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or(node.value()))
                .collect();
            panic!("no {name} to click in {names:?}")
        });
        let pos = rect.center();
        self.frame(pane, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(
                pane,
                vec![egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                }],
            );
        }
    }

    fn id(&self, source: &str) -> String {
        self.editor.asset_browser.row_id_for(source).unwrap()
    }

    fn select(&mut self, source: &str) {
        self.editor.asset_browser.selected = Some(self.id(source));
    }

    fn labels(&self, source: &str) -> Vec<String> {
        self.editor
            .asset_browser
            .labels_of(&self.id(source))
            .to_vec()
    }

    /// Type a label for the selection and press Enter.
    fn type_label(&mut self, label: &str) {
        self.click(Pane::Details, "Add Label", egui::Modifiers::NONE);
        self.frame(Pane::Details, vec![egui::Event::Text(label.to_owned())]);
        self.frame(
            Pane::Details,
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec(),
        );
    }

    fn undo(&mut self, undo: bool) {
        let action = if undo {
            crate::workspace::Action::Undo
        } else {
            crate::workspace::Action::Redo
        };
        self.editor.command(action);
        self.settle();
        assert_eq!(self.editor.error, None);
    }

    fn visible(&self) -> Vec<String> {
        self.editor.asset_browser.visible_sources()
    }

    fn sidecars(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(folder: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, files);
                } else if path.extension().is_none_or(|end| end != "png") {
                    files.insert(
                        path.to_string_lossy().into_owned(),
                        fs::read(&path).unwrap(),
                    );
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(&self.dir.path().join("Assets"), &mut files);
        files
    }
}

#[test]
fn details_add_suggest_and_remove_labels_with_undo() {
    let mut rig = Rig::textures(2);
    let (first, second) = ("Assets/wall000.png", "Assets/wall001.png");
    let plain = rig.sidecars();
    let revision = rig.editor.assets.as_ref().unwrap().revision();
    rig.select(first);
    rig.type_label(" Enemy ");
    rig.settle();
    assert_eq!(rig.labels(first), ["Enemy"]);
    assert!(rig.editor.asset_browser.label_draft_text().is_empty());
    assert_eq!(rig.editor.session.history_label(true), Some("Labels"));
    assert!(!rig.editor.session.is_dirty());
    // The same label in another case is already there: no edit, no step.
    let steps = rig.editor.session.history_position();
    rig.type_label("ENEMY");
    rig.settle();
    assert_eq!(rig.labels(first), ["Enemy"]);
    assert_eq!(rig.editor.session.history_position(), steps);

    // The project's label is suggested for the other asset.
    rig.select(second);
    rig.click(Pane::Details, "Add label Enemy", egui::Modifiers::NONE);
    rig.settle();
    assert_eq!(rig.labels(second), ["Enemy"]);
    assert!(rig.find(Pane::Details, "Add label Enemy").is_none());
    let labelled = rig.sidecars();
    rig.click(Pane::Details, "Remove label Enemy", egui::Modifiers::NONE);
    rig.settle();
    assert!(rig.labels(second).is_empty());

    rig.undo(true);
    assert_eq!(rig.sidecars(), labelled);
    rig.undo(true);
    rig.undo(true);
    assert_eq!(rig.sidecars(), plain);
    assert!(rig.labels(first).is_empty());
    rig.undo(false);
    assert_eq!(rig.labels(first), ["Enemy"]);
    // No label edit imported an asset again.
    assert_eq!(rig.editor.assets.as_ref().unwrap().revision(), revision);
}

#[test]
fn details_refuse_a_ninth_label_and_a_bad_one() {
    let mut rig = Rig::textures(1);
    let source = "Assets/wall000.png";
    let id = rig.id(source);
    let eight: Vec<_> = (0..8).map(|index| format!("tag {index}")).collect();
    rig.editor.queue_import_edits(
        Text::AssetLabels,
        vec![ImportEdit {
            id,
            source: source.into(),
            before: ImportValue::Labels(Vec::new()),
            after: ImportValue::Labels(eight.clone()),
        }],
    );
    rig.settle();
    assert_eq!(rig.labels(source), eight);
    rig.select(source);
    let before = rig.sidecars();
    rig.type_label("one more");
    assert_eq!(
        rig.editor.asset_browser.label_draft_error(),
        Some("wall000.png already has 8 labels.")
    );
    // The text stays, so it can be corrected.
    assert_eq!(rig.editor.asset_browser.label_draft_text(), "one more");
    rig.type_label("\"");
    assert!(rig.editor.asset_browser.label_draft_error().is_some());
    assert!(!rig.editor.asset_worker_busy());
    assert_eq!(rig.sidecars(), before);
}

#[test]
fn search_and_the_label_filter_find_labels_in_every_folder() {
    let mut rig = Rig::new(&[
        ("Assets/crate.png", png(1, 4)),
        ("Assets/Deep/crate.png", png(2, 4)),
        ("Assets/Deep/enemy.png", png(3, 4)),
        ("Assets/Deep/run.lua", b"return nil".to_vec()),
    ]);
    let edits = [
        ("Assets/Deep/crate.png", vec!["Enemy", "Red Brick"]),
        ("Assets/Deep/run.lua", vec!["enemy"]),
    ]
    .map(|(source, labels)| ImportEdit {
        id: rig.id(source),
        source: source.into(),
        before: ImportValue::Labels(Vec::new()),
        after: ImportValue::Labels(labels.into_iter().map(str::to_owned).collect()),
    });
    rig.editor
        .queue_import_edits(Text::AssetLabels, edits.to_vec());
    rig.settle();
    let search = |rig: &mut Rig, text: &str| {
        rig.editor.asset_browser.search_for(text);
        rig.visible()
    };
    let both = ["Assets/Deep/crate.png", "Assets/Deep/run.lua"];
    // A plain search is what it was: names, not labels.
    assert_eq!(search(&mut rig, "enemy"), ["Assets/Deep/enemy.png"]);
    assert_eq!(search(&mut rig, "label:enemy"), both);
    assert_eq!(search(&mut rig, "crate label:ENEMY"), [both[0]]);
    assert_eq!(search(&mut rig, "label:\"red brick\""), [both[0]]);
    assert!(search(&mut rig, "label:tree").is_empty());

    // The filter lists the labels in use, and works with the search field.
    search(&mut rig, "");
    assert_eq!(rig.visible(), ["Assets/crate.png"]);
    rig.click(Pane::Assets, "Label", egui::Modifiers::NONE);
    rig.click(Pane::Assets, "Enemy", egui::Modifiers::NONE);
    assert_eq!(rig.visible(), both);
    assert_eq!(search(&mut rig, "crate"), [both[0]]);
    // Opening a folder shows the folder.
    search(&mut rig, "");
    rig.click(Pane::Assets, "Deep", egui::Modifiers::NONE);
    assert_eq!(rig.visible().len(), 3);
    assert_eq!(rig.editor.asset_browser.label_filter, None);
}

const CTRL: egui::Modifiers = egui::Modifiers::COMMAND;
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

impl Rig {
    fn selected(&self) -> Vec<String> {
        self.editor
            .asset_browser
            .selected_ids()
            .iter()
            .map(|id| self.editor.asset_browser.row_source_for(id).unwrap())
            .collect()
    }

    fn primary(&self) -> Option<String> {
        let id = self.editor.asset_browser.selected.as_ref()?;
        self.editor.asset_browser.row_source_for(id)
    }
}

fn walls(range: impl IntoIterator<Item = usize>) -> Vec<String> {
    range
        .into_iter()
        .map(|index| format!("Assets/wall{index:03}.png"))
        .collect()
}

#[test]
fn ctrl_and_shift_select_several_and_a_plain_click_selects_one() {
    let mut rig = Rig::textures(8);
    let click = |rig: &mut Rig, index: usize, modifiers| {
        rig.click(Pane::Assets, &format!("wall{index:03}.png"), modifiers);
    };
    let plain = egui::Modifiers::NONE;
    click(&mut rig, 1, plain);
    assert_eq!(rig.selected(), walls([1]));
    click(&mut rig, 4, CTRL);
    assert_eq!(rig.selected(), walls([1, 4]));
    // The asset clicked last is the primary one.
    assert_eq!(rig.primary(), walls([4]).pop());
    // Shift takes the range from the last click, and only that.
    click(&mut rig, 6, SHIFT);
    assert_eq!(rig.selected(), walls(4..=6));
    // The range starts from the same tile again, the other way.
    click(&mut rig, 2, SHIFT);
    assert_eq!(rig.selected(), walls(2..=4));
    // With Ctrl it adds to what is selected.
    click(&mut rig, 7, CTRL);
    click(&mut rig, 6, CTRL | SHIFT);
    assert_eq!(rig.selected(), walls([2, 3, 4, 6, 7]));
    // Ctrl removes one; removing the primary one leaves another.
    click(&mut rig, 6, CTRL);
    assert_eq!(rig.selected(), walls([2, 3, 4, 7]));
    assert!(rig.selected().contains(&rig.primary().unwrap()));
    click(&mut rig, 3, plain);
    assert_eq!(rig.selected(), walls([3]));
    click(&mut rig, 3, CTRL);
    assert!(rig.selected().is_empty());
    assert_eq!(rig.primary(), None);
}

#[test]
fn select_all_takes_the_shown_assets_after_an_asset_click() {
    let mut rig = Rig::new(&[
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        ("Assets/Deep/c.png", png(3, 4)),
        ("Assets/run.lua", b"return nil".to_vec()),
    ]);
    let select_all = crate::workspace::Action::SelectAll;
    rig.frame(Pane::Assets, Vec::new());
    // Nothing in Assets was selected: the Hierarchy's own command.
    rig.editor.command(select_all);
    assert!(rig.selected().is_empty());
    rig.click(Pane::Assets, "b.png", egui::Modifiers::NONE);
    rig.editor.command(select_all);
    assert_eq!(
        rig.selected(),
        ["Assets/a.png", "Assets/b.png", "Assets/run.lua"]
    );
    assert_eq!(rig.primary().as_deref(), Some("Assets/b.png"));
    // A filter leaves only what it shows selected.
    rig.editor.asset_browser.search_for("b.png");
    assert_eq!(rig.selected(), ["Assets/b.png"]);
    rig.editor.asset_browser.search_for(".png");
    rig.editor.command(select_all);
    assert_eq!(rig.selected().len(), 3);

    // Showing one asset, or selecting an object, ends it.
    let id = rig.id("Assets/a.png");
    assert!(rig.editor.asset_browser.reveal(&id));
    assert_eq!(rig.selected(), ["Assets/a.png"]);
    rig.editor.command(select_all);
    assert_eq!(rig.selected().len(), 3);
    rig.editor.asset_browser.selected = None;
    rig.frame(Pane::Assets, Vec::new());
    rig.editor.asset_browser.selected = Some(id);
    assert_eq!(rig.selected(), ["Assets/a.png"]);
}

#[test]
fn commands_for_one_asset_act_on_none_of_several() {
    let mut rig = Rig::new(&[
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        (
            "Assets/Rust.material.json",
            br#"{"format":"rot-material","format_version":1,"material":{"name":"Rust","tint":[0.7,0.2,0.1]}}"#
                .to_vec(),
        ),
    ]);
    // An object stays selected in the Hierarchy beside the assets.
    rig.editor.command(crate::workspace::Action::CreateEmpty);
    let objects = rig.editor.session.scene().clone();
    assert_eq!(rig.editor.selection.len(), 1);
    let tile = "Rust.material.json";
    let drag = |rig: &mut Rig| {
        let pos = rig.find(Pane::Assets, tile).unwrap().1.center();
        let button = |pressed, pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        rig.frame(Pane::Assets, vec![egui::Event::PointerMoved(pos)]);
        rig.frame(Pane::Assets, vec![button(true, pos)]);
        let away = pos + egui::vec2(40.0, 0.0);
        rig.frame(Pane::Assets, vec![egui::Event::PointerMoved(away)]);
        rig.frame(Pane::Assets, Vec::new());
        let carried = egui::DragAndDrop::has_payload_of_type::<super::super::asset_panel::AssetDrag>(
            &rig.ctx,
        );
        rig.frame(Pane::Assets, vec![button(false, away)]);
        carried
    };
    rig.click(Pane::Assets, tile, egui::Modifiers::NONE);
    assert!(rig.editor.selected_uses_asset().is_some());
    assert!(rig.editor.selected_material_file().is_some());
    assert!(drag(&mut rig));

    rig.click(Pane::Assets, "a.png", CTRL);
    rig.click(Pane::Assets, tile, CTRL);
    rig.click(Pane::Assets, tile, CTRL);
    assert_eq!(rig.selected().len(), 2);
    assert_eq!(rig.primary().as_deref(), Some("Assets/Rust.material.json"));
    assert!(rig.editor.selected_uses_asset().is_none());
    assert!(rig.editor.selected_material_file().is_none());
    assert!(rig.editor.asset_browser.selected_agent_asset().is_none());
    assert!(rig.editor.asset_browser.terrain_image().is_none());
    for action in [
        crate::workspace::Action::Delete,
        crate::workspace::Action::Duplicate,
        crate::workspace::Action::Cut,
        crate::workspace::Action::Rename,
    ] {
        rig.editor.error = None;
        rig.editor.command(action);
        assert!(rig.editor.error.is_some(), "{action:?}");
        assert_eq!(rig.editor.session.scene(), &objects, "{action:?}");
    }
    assert_eq!(rig.editor.selection.len(), 1);
    // A drag from one of them carries nothing and keeps them selected.
    let before = rig.selected();
    assert!(!drag(&mut rig));
    assert_eq!(rig.selected(), before);
}

#[test]
fn labels_go_on_every_selected_asset_as_one_step() {
    let mut rig = Rig::new(&[
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        ("Assets/run.lua", b"return nil".to_vec()),
    ]);
    let plain = rig.sidecars();
    rig.select("Assets/a.png");
    rig.type_label("Tree");
    rig.settle();
    rig.frame(Pane::Assets, Vec::new());
    rig.editor.command(crate::workspace::Action::SelectAll);
    assert_eq!(rig.selected().len(), 3);
    // One of three has it: shown as such, and it can go on the others.
    assert!(rig.find(Pane::Details, "Tree · 1 of 3").is_some());
    let steps = rig.editor.session.history_position().0;
    rig.type_label("enemy");
    rig.settle();
    assert_eq!(rig.labels("Assets/a.png"), ["enemy", "Tree"]);
    assert_eq!(rig.labels("Assets/run.lua"), ["enemy"]);
    assert_eq!(rig.editor.session.history_position().0, steps + 1);
    rig.click(Pane::Details, "Add label Tree", egui::Modifiers::NONE);
    rig.settle();
    assert_eq!(rig.labels("Assets/run.lua"), ["enemy", "Tree"]);
    rig.click(Pane::Details, "Remove label enemy", egui::Modifiers::NONE);
    rig.settle();
    assert_eq!(rig.labels("Assets/b.png"), ["Tree"]);
    // Undo puts back each asset's own labels.
    for _ in 0..3 {
        rig.undo(true);
    }
    assert_eq!(rig.labels("Assets/a.png"), ["Tree"]);
    assert!(rig.labels("Assets/b.png").is_empty());
    rig.undo(true);
    assert_eq!(rig.sidecars(), plain);
}

impl Rig {
    fn sidecar(&self, source: &str) -> std::path::PathBuf {
        self.dir.path().join(format!("{source}.rotmeta"))
    }

    fn max_sizes(&self) -> BTreeMap<String, Option<u32>> {
        self.editor
            .assets
            .as_ref()
            .unwrap()
            .infos()
            .map(|info| (info.source.clone(), info.texture_settings.max_size))
            .collect()
    }

    fn select_all(&mut self) {
        self.frame(Pane::Assets, Vec::new());
        self.editor.asset_browser.select_all_shown();
    }

    /// Open one of the Inspector's combos and pick `option`.
    fn pick(&mut self, field: &str, option: &str) {
        self.click(Pane::Details, field, egui::Modifiers::NONE);
        self.click(Pane::Details, option, egui::Modifiers::NONE);
    }

    /// Two batches back to back would race; each test starts one itself.
    fn change_max_size(&mut self, size: u32) {
        let edits = self
            .editor
            .assets
            .as_ref()
            .unwrap()
            .infos()
            .map(|info| ImportEdit {
                id: info.id.clone(),
                source: info.source.clone(),
                before: ImportValue::Texture(info.texture_settings),
                after: ImportValue::Texture(rot_assets::TextureImportSettings {
                    max_size: Some(size),
                    ..info.texture_settings
                }),
            })
            .collect();
        self.editor
            .queue_import_edits(Text::AssetImportSettings, edits);
    }
}

#[test]
fn a_mixed_setting_shows_mixed_and_a_choice_changes_only_that_setting() {
    let mut rig = Rig::textures(3);
    let one = "Assets/wall001.png";
    let id = rig.id(one);
    let own = rot_assets::TextureImportSettings {
        max_size: Some(32),
        filter: rot_assets::TextureFilterMode::Pixel,
        ..Default::default()
    };
    rig.editor.queue_texture_settings(id.clone(), own);
    rig.until("the first setting", |editor| {
        !editor.sound_settings_busy()
            && editor
                .assets
                .as_ref()
                .and_then(|store| store.asset_info(&id))
                .is_some_and(|info| info.texture_settings == own)
    });
    let before = rig.sidecars();
    rig.select_all();
    rig.frame(Pane::Details, Vec::new());
    let mixed = rig
        .nodes
        .iter()
        .filter(|(_, node)| node.value() == Some("Mixed"))
        .count();
    // Max Size and Filter differ; Compression and Edges do not.
    assert_eq!(mixed, 2, "{:?}", rig.nodes);

    let steps = rig.editor.session.history_position().0;
    rig.pick("Max Size", "64");
    rig.settle();
    assert_eq!(rig.editor.asset_import_error, None);
    assert!(rig.max_sizes().values().all(|size| *size == Some(64)));
    let store = rig.editor.assets.as_ref().unwrap();
    // The other settings stay each texture's own.
    assert_eq!(
        store.asset_info(&id).unwrap().texture_settings.filter,
        rot_assets::TextureFilterMode::Pixel
    );
    assert_eq!(store.texture(&id).unwrap().width, 64);
    assert_eq!(rig.editor.session.history_position().0, steps + 1);

    rig.undo(true);
    assert_eq!(rig.sidecars(), before);
    assert_eq!(rig.max_sizes()[one], Some(32));
    assert_eq!(rig.max_sizes()["Assets/wall000.png"], None);
    rig.undo(false);
    assert!(rig.max_sizes().values().all(|size| *size == Some(64)));
}

#[test]
fn sounds_change_together_and_mixed_kinds_offer_only_labels() {
    // A tenth of a second of silence, 16-bit mono at 8 kHz.
    let wav = {
        let data = vec![0u8; 1600];
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + data.len() as u32).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend([1, 0, 1, 0]);
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
        bytes
    };
    let mut rig = Rig::new(&[
        ("Assets/hit.wav", wav.clone()),
        ("Assets/step.wav", wav),
        ("Assets/wall.png", png(1, 4)),
    ]);
    rig.select_all();
    assert!(rig.find(Pane::Details, "Load Type").is_none());
    assert!(rig.find(Pane::Details, "Max Size").is_none());
    assert!(rig.find(Pane::Details, "Add Label").is_some());

    rig.editor.asset_browser.search_for(".wav");
    rig.select_all();
    rig.pick("Compression", "FLAC");
    rig.settle();
    rig.pick("Load Type", "Streaming");
    rig.settle();
    let store = rig.editor.assets.as_ref().unwrap();
    for info in store
        .infos()
        .filter(|info| info.kind == rot_assets::AssetKind::Sound)
    {
        let settings = info.sound_settings();
        assert_eq!(settings.encoding, rot_assets::SoundEncoding::FlacHigh);
        assert_eq!(
            settings.load_type,
            Some(rot_assets::SoundLoadType::Streaming)
        );
    }
    rig.undo(true);
    rig.undo(true);
    assert!(rig
        .editor
        .assets
        .as_ref()
        .unwrap()
        .infos()
        .all(|info| info.sound_settings() == rot_assets::SoundImportSettings::default()));
}

#[test]
fn two_hundred_textures_are_one_step_and_undo_as_one() {
    let mut rig = Rig::textures(200);
    let before = rig.sidecars();
    let started = Instant::now();
    rig.change_max_size(32);
    let queued = started.elapsed();
    rig.settle();
    let done = started.elapsed();
    assert_eq!(rig.editor.asset_import_error, None);
    assert!(rig.max_sizes().values().all(|size| *size == Some(32)));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    let undo = Instant::now();
    rig.undo(true);
    eprintln!(
        "200 textures: UI thread {queued:?}, done after {done:?}, undone after {:?}",
        undo.elapsed()
    );
    assert_eq!(rig.sidecars(), before);
    assert!(rig.max_sizes().values().all(Option::is_none));
    // History takes several steps in one go, too.
    rig.undo(false);
    rig.change_max_size(64);
    rig.settle();
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    rig.editor.navigate_history(0);
    rig.until("both steps", |editor| {
        !editor.asset_worker_busy() && editor.session.history_position().0 == 0
    });
    assert_eq!(rig.sidecars(), before);
}

#[test]
fn a_file_changed_since_refuses_the_change_and_its_undo_as_one() {
    let mut rig = Rig::textures(12);
    let sidecar = rig.sidecar("Assets/wall007.png");
    let original = fs::read(&sidecar).unwrap();
    // The editor still shows what the file held a moment ago.
    let id = rig.id("Assets/wall007.png");
    let edited = format!(r#"{{"id":"{id}","texture_edges":"clamp"}}"#);
    let edits: Vec<_> = rig
        .editor
        .assets
        .as_ref()
        .unwrap()
        .infos()
        .map(|info| ImportEdit {
            id: info.id.clone(),
            source: info.source.clone(),
            before: ImportValue::Texture(info.texture_settings),
            after: ImportValue::Texture(rot_assets::TextureImportSettings {
                max_size: Some(32),
                ..info.texture_settings
            }),
        })
        .collect();
    fs::write(&sidecar, &edited).unwrap();
    let before = rig.sidecars();
    rig.editor
        .queue_import_edits(Text::AssetImportSettings, edits);
    rig.settle();
    let error = rig.editor.asset_import_error.clone().unwrap();
    assert!(error.contains("Assets/wall007.png"), "{error}");
    assert_eq!(rig.sidecars(), before);
    assert_eq!(rig.editor.session.history_position(), (0, 0));

    fs::write(&sidecar, original).unwrap();
    rig.until("the file to be read again", |editor| {
        editor
            .assets
            .as_ref()
            .and_then(|store| store.asset_info(&id))
            .is_some_and(|info| info.texture_settings.is_default())
    });
    rig.change_max_size(32);
    rig.settle();
    assert_eq!(rig.editor.asset_import_error, None);
    fs::write(&sidecar, &edited).unwrap();
    let before = rig.sidecars();
    rig.editor.command(crate::workspace::Action::Undo);
    rig.settle();
    let error = rig.editor.error.clone().unwrap();
    assert!(error.contains("Assets/wall007.png"), "{error}");
    assert_eq!(rig.sidecars(), before);
    // The step is still there to undo once the file is put right.
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

#[test]
fn a_cancel_puts_every_file_back_and_adds_no_step() {
    let mut rig = Rig::textures(60);
    let before = rig.sidecars();
    rig.change_max_size(32);
    // Cancel once some of the files have been imported again.
    let limit = Instant::now() + WAIT;
    loop {
        let pending = rig.editor.asset_batch.as_ref().unwrap();
        if pending.progress.done.load(Ordering::Acquire) >= 3 {
            assert!(
                pending.status().ends_with("of 60 files"),
                "{}",
                pending.status()
            );
            pending.cancel.store(true, Ordering::Release);
            break;
        }
        assert!(Instant::now() < limit, "the batch never started");
        std::thread::yield_now();
    }
    rig.settle();
    assert_eq!(rig.sidecars(), before);
    assert_eq!(rig.editor.asset_import_error, None);
    assert_eq!(rig.editor.session.history_position(), (0, 0));
    assert!(rig.max_sizes().values().all(Option::is_none));
}

#[test]
fn an_edit_made_during_an_undo_leaves_history_and_files_in_step() {
    let mut rig = Rig::textures(8);
    let before = rig.sidecars();
    rig.change_max_size(32);
    rig.settle();
    let changed = rig.sidecars();
    rig.editor.command(crate::workspace::Action::Undo);
    assert!(rig.editor.asset_worker_busy());
    // A scene edit lands while the worker puts the files back.
    let revision = rig.editor.session.revision();
    rig.editor
        .session
        .label_edit(revision, "nothing to label yet");
    rig.editor
        .session
        .edit_project_player(
            revision,
            "Other",
            ProjectPlayerEdit {
                before: b"{}".to_vec().into(),
                after: b"{\"other\":1}".to_vec().into(),
            },
            || Ok(()),
        )
        .unwrap();
    rig.settle();
    assert_eq!(rig.editor.error, None);
    assert_eq!(rig.sidecars(), before);
    // The files changed back as a step of their own, which undoes.
    assert_eq!(rig.editor.session.history_position(), (3, 3));
    rig.undo(true);
    assert_eq!(rig.sidecars(), changed);
}

/// Set `TMPDIR` to a folder on the disk to measure. Nothing is asserted
/// about time: the figures depend on the machine and its load.
#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn benchmark_a_bulk_change_and_a_pane_of_five_thousand_assets() {
    let median = |rig: &mut Rig, pane: Pane| {
        for _ in 0..10 {
            rig.frame(pane, Vec::new());
        }
        let mut times: Vec<_> = (0..101)
            .map(|_| {
                let start = Instant::now();
                rig.frame(pane, Vec::new());
                start.elapsed()
            })
            .collect();
        times.sort();
        (times[50], times[95])
    };
    for small in [0, 4800] {
        let files: Vec<_> = (0..small)
            .map(|index| (format!("small{index:04}"), (index % 256) as u8, 4))
            .chain((0..200).map(|index| (format!("wall{index:03}"), 9, 512)))
            .map(|(name, shade, edge)| (format!("Assets/{name}.png"), png(shade, edge)))
            .collect();
        let files: Vec<_> = files
            .iter()
            .map(|(source, bytes)| (source.as_str(), bytes.clone()))
            .collect();
        let start = Instant::now();
        let mut rig = Rig::patient(&files, Duration::from_secs(1800));
        eprintln!("{} assets: imported in {:?}", files.len(), start.elapsed());
        let one = median(&mut rig, Pane::Assets);
        rig.select_all();
        eprintln!(
            "  frame, median and 95th of 101: Assets {one:?}, all selected {:?}, Inspector {:?}",
            median(&mut rig, Pane::Assets),
            median(&mut rig, Pane::Details),
        );
        let start = Instant::now();
        rig.type_label("bench");
        rig.settle();
        eprintln!("  one label on all of them in {:?}", start.elapsed());

        rig.editor.asset_browser.search_for("wall");
        rig.select_all();
        let start = Instant::now();
        rig.pick("Max Size", "256");
        let started = start.elapsed();
        let mut slowest = Duration::ZERO;
        while rig.editor.asset_worker_busy() {
            let frame = Instant::now();
            rig.poll();
            rig.frame(Pane::Assets, Vec::new());
            slowest = slowest.max(frame.elapsed());
        }
        let done = start.elapsed();
        let undo = Instant::now();
        rig.undo(true);
        eprintln!(
            "  200 textures of 512 pixels: started in {started:?}, done in {done:?}, slowest \
             frame meanwhile {slowest:?}, undone in {:?}",
            undo.elapsed()
        );
    }
}

/// One `asset_texture_settings` request, answered.
#[cfg(target_os = "linux")]
fn texture_settings_call(rig: &mut Rig, change: serde_json::Value) -> serde_json::Value {
    asset_call(rig, "asset_texture_settings", change)
}

#[cfg(target_os = "linux")]
fn asset_call(rig: &mut Rig, op: &str, change: serde_json::Value) -> serde_json::Value {
    let mut args = serde_json::json!({
        "expected_session_token": "test-token",
        "expected_revision": rig.editor.session.revision().to_string(),
        "expected_asset_revision": rig.editor.assets.as_ref().unwrap().revision().to_string(),
    });
    args.as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(60));
    rig.editor
        .dispatch_asset_write("test-token", op, &args, lease);
    let limit = Instant::now() + WAIT;
    loop {
        rig.poll();
        if let Some(result) = reply() {
            return result;
        }
        assert!(Instant::now() < limit, "waiting for a reply");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[cfg(target_os = "linux")]
fn an_app_changes_several_assets_and_reads_their_labels() {
    use serde_json::json;
    let mut rig = Rig::new(&[
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        ("Assets/run.lua", b"return nil".to_vec()),
        (
            "Assets/Rust.material.json",
            br#"{"format":"rot-material","format_version":1,"material":{"name":"Rust","tint":[0.7,0.2,0.1]}}"#
                .to_vec(),
        ),
    ]);
    let (a, b) = (rig.id("Assets/a.png"), rig.id("Assets/b.png"));
    let (script, material) = (
        rig.id("Assets/run.lua"),
        rig.id("Assets/Rust.material.json"),
    );
    let before = rig.sidecars();
    let done = texture_settings_call(
        &mut rig,
        json!({"asset_ids": [a, b], "max_size": 32, "add_labels": ["wall"]}),
    );
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["result"]["changed"], 2, "{done}");
    assert_eq!(rig.labels("Assets/a.png"), ["wall"]);
    assert_eq!(rig.max_sizes()["Assets/b.png"], Some(32));
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    // A label edit leaves the asset revision alone, and takes any kind.
    let revision = rig.editor.assets.as_ref().unwrap().revision().to_string();
    let done = texture_settings_call(
        &mut rig,
        json!({"asset_ids": [script, material], "labels": ["Enemy", "a"]}),
    );
    assert_eq!(done["result"]["asset_revision"], revision, "{done}");
    let done = texture_settings_call(
        &mut rig,
        json!({"asset_id": script, "remove_labels": ["enemy"]}),
    );
    assert_eq!(done["result"]["changed"], 1, "{done}");
    // Nothing to change: no step.
    let steps = rig.editor.session.history_position();
    let done = texture_settings_call(&mut rig, json!({"asset_id": script, "labels": ["a"]}));
    assert_eq!(done["result"]["changed"], 0, "{done}");
    assert_eq!(rig.editor.session.history_position(), steps);

    let page = rig
        .editor
        .ai_command("test-token", "asset_inspect", &json!({}));
    let row = |list: &str, id: &str| {
        page["result"][list]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row("assets", &a)["labels"], json!(["wall"]));
    assert_eq!(row("assets", &script)["labels"], json!(["a"]));
    assert_eq!(row("materials", &material)["labels"], json!(["a", "Enemy"]));

    // One that cannot take the change refuses all of them.
    let held = rig.sidecars();
    for (change, code) in [
        (
            json!({"asset_ids": [a, script], "max_size": 64}),
            "invalid_arguments",
        ),
        (
            json!({"asset_ids": [a, "asset-none"], "max_size": 64}),
            "asset_not_found",
        ),
        (
            json!({"asset_ids": [a, a], "max_size": 64}),
            "invalid_arguments",
        ),
        (json!({"asset_ids": [a, b]}), "invalid_arguments"),
        (
            json!({"asset_ids": [a, b], "labels": ["say \"hi\""]}),
            "invalid_arguments",
        ),
    ] {
        let refused = texture_settings_call(&mut rig, change);
        assert_eq!(refused["error"]["code"], code, "{refused}");
    }
    assert_eq!(rig.sidecars(), held);

    while rig.editor.session.history_position().0 > 0 {
        rig.undo(true);
    }
    assert_eq!(rig.sidecars(), before);
    let page = rig
        .editor
        .ai_command("test-token", "asset_inspect", &json!({}));
    assert!(!page.to_string().contains("\"labels\""), "{page}");
}

fn type_address(rig: &mut Rig, text: &str) {
    let press = |key, modifiers| {
        [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
    };
    rig.click(Pane::Address, "Address", egui::Modifiers::NONE);
    let all = press(egui::Key::A, egui::Modifiers::COMMAND);
    rig.frame(Pane::Address, all.to_vec());
    let typed = match text {
        "" => press(egui::Key::Delete, egui::Modifiers::NONE).to_vec(),
        text => vec![egui::Event::Text(text.to_owned())],
    };
    rig.frame(Pane::Address, typed);
    let enter = press(egui::Key::Enter, egui::Modifiers::NONE);
    rig.frame(Pane::Address, enter.to_vec());
}

#[test]
fn an_address_is_typed_kept_unique_and_undone() {
    let mut rig = Rig::new(&[
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        ("Assets/run.lua", b"return nil".to_vec()),
    ]);
    let before = rig.sidecars();
    let revision = rig.editor.assets.as_ref().unwrap().revision();
    let address = |rig: &Rig, source: &str| {
        let id = rig.id(source);
        rig.editor.asset_browser.address_of(&id).to_owned()
    };
    rig.select("Assets/a.png");
    type_address(&mut rig, " walls/Brick ");
    rig.settle();
    assert_eq!(address(&rig, "Assets/a.png"), "walls/Brick");
    assert_eq!(rig.editor.assets.as_ref().unwrap().revision(), revision);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    // Another asset cannot take it, and the message names the one that has it.
    rig.select("Assets/b.png");
    type_address(&mut rig, "WALLS/brick");
    assert_eq!(
        rig.editor.asset_browser.address_error(),
        Some("Assets/a.png has this address.")
    );
    type_address(&mut rig, "walls//stone");
    assert!(rig.editor.asset_browser.address_error().is_some());
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    type_address(&mut rig, "stone");
    rig.settle();
    assert_eq!(address(&rig, "Assets/b.png"), "stone");
    type_address(&mut rig, "");
    rig.settle();
    assert_eq!(address(&rig, "Assets/b.png"), "");
    rig.undo(true);
    assert_eq!(address(&rig, "Assets/b.png"), "stone");

    // A script is loaded by its object, not by an address.
    rig.select("Assets/run.lua");
    assert!(rig.find(Pane::Address, "Address").is_none());

    // A file changed on disk while the editor is open is read, and a clash
    // is told once with both paths.
    rig.select("Assets/a.png");
    let sidecar = rig.dir.path().join("Assets/b.png.rotmeta");
    let text = fs::read_to_string(&sidecar).unwrap();
    fs::write(&sidecar, text.replace("stone", "walls/BRICK")).unwrap();
    rig.until("the clash", |editor| {
        !editor.asset_browser.addresses.problems.is_empty()
    });
    let problem = rig.editor.asset_browser.addresses.problems["walls/brick"].clone();
    assert!(problem.contains("Assets/a.png") && problem.contains("Assets/b.png"));
    assert!(rig.find(Pane::Address, &problem).is_some());
    let told = rig.editor.console.entries();
    assert_eq!(told.filter(|entry| entry.text == problem).count(), 1);
    fs::write(&sidecar, &text).unwrap();
    rig.until("the repair", |editor| {
        editor.asset_browser.addresses.problems.is_empty()
    });
    while rig.editor.session.history_position().0 > 0 {
        rig.undo(true);
    }
    assert_eq!(rig.sidecars(), before);
}

#[test]
#[cfg(target_os = "linux")]
fn an_app_gives_an_address() {
    use serde_json::json;
    let mut rig = Rig::new(&[("Assets/a.png", png(1, 4)), ("Assets/b.png", png(2, 4))]);
    let (a, b) = (rig.id("Assets/a.png"), rig.id("Assets/b.png"));
    let done = texture_settings_call(&mut rig, json!({"asset_id": a, "address": "wall"}));
    assert_eq!(done["result"]["changed"], 1, "{done}");
    for change in [
        json!({"asset_ids": [a, b], "address": "wall"}),
        json!({"asset_id": b, "address": "a//b"}),
        json!({"asset_id": b, "address": 3}),
    ] {
        let refused = texture_settings_call(&mut rig, change);
        assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
    }
    let taken = texture_settings_call(&mut rig, json!({"asset_id": b, "address": "Wall"}));
    let message = taken["error"]["message"].as_str().unwrap();
    assert!(message.contains("Assets/a.png"), "{taken}");
    let command = "asset_inspect";
    let page = rig.editor.ai_command("test-token", command, &json!({}));
    assert_eq!(page.to_string().matches("\"address\"").count(), 1, "{page}");
}
