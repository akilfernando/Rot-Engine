use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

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
}

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Assets,
    Details,
}

impl Rig {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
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
        let limit = Instant::now() + WAIT;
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
                Pane::Details => editor.asset_label_controls(ui, false),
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
                    button: egui::PointerButton::Primary,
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
