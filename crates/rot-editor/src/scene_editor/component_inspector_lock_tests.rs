//! The Inspector lock (P5B-181): the Inspector stays on the locked objects
//! while the selection, the Hierarchy highlight and MCP follow clicks.
use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use rot_scene::component_scene::ComponentScene;
use rot_scene::PropertyValue;

struct Rig {
    _dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(build: impl FnOnce(&mut ComponentScene)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        for object in &mut scene.objects {
            object.components.clear();
        }
        build(&mut scene);
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1080.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                self.editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    fn ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.editor.selection.iter().cloned().collect();
        ids.sort();
        ids
    }

    fn select(&mut self, ids: &[&str]) {
        self.editor.select(None);
        self.editor.selection = ids.iter().map(|id| (*id).to_owned()).collect();
        self.editor.rebuild_draft();
        self.frame(vec![]);
    }

    fn click(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    /// The centre of the first text shape that reads `label` and passes `keep`.
    fn find(&mut self, label: &str, keep: impl Fn(egui::Pos2) -> bool) -> Option<egui::Pos2> {
        self.frame(vec![])
            .into_iter()
            .find_map(|shape| match shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5).filter(|pos| keep(*pos))
                }
                _ => None,
            })
    }

    /// Click the Hierarchy row with this name.
    fn click_row(&mut self, name: &str) {
        let row = self
            .find(name, |pos| pos.x < 350.0)
            .unwrap_or_else(|| panic!("Hierarchy row {name}"));
        self.click(row);
    }

    /// How many text shapes right of the Hierarchy read `label`.
    fn count_right(&mut self, label: &str) -> usize {
        self.frame(vec![])
            .into_iter()
            .filter(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => {
                    text.galley.text() == label && text.pos.x > 350.0
                }
                _ => false,
            })
            .count()
    }

    fn toggle_lock(&mut self) {
        self.frame(vec![]);
        let rect: egui::Rect = self
            .ctx
            .data(|data| data.get_temp(egui::Id::unique(inspector_lock::LOCK_BUTTON)))
            .expect("the Inspector draws its lock row");
        self.click(rect.center());
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect(),
        );
    }

    fn type_in(&mut self, field: Text, value: &str) {
        let id = component_field::test_field(&self.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.frame(vec![]);
        let modifiers = egui::Modifiers::COMMAND;
        self.frame(vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Text(value.into()),
        ]);
        self.key(egui::Key::Enter);
        self.frame(vec![]);
    }

    fn object(&self, id: &str) -> &ObjectNode {
        self.editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == id)
            .unwrap()
    }

    fn active_object(&mut self) -> serde_json::Value {
        let reply = self
            .editor
            .ai_command("session", "scene_inspect", &serde_json::json!({}));
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"]["active_object_id"].clone()
    }

    fn inspected_name(&self) -> Option<&str> {
        self.editor.draft.as_ref().map(|draft| draft.name.as_str())
    }
}

#[test]
fn locked_inspector_stays_on_its_object_while_the_selection_follows_clicks() {
    let mut rig = Rig::new();
    rig.select(&["left"]);
    rig.toggle_lock();
    assert!(rig.editor.inspector_locked());
    rig.click_row("center");
    assert_eq!(rig.ids(), ["center"]);
    assert_eq!(rig.active_object(), "center");
    assert_eq!(rig.inspected_name(), Some("left"));
    // The lock row and the Name field both name the locked object.
    assert_eq!(rig.count_right("left"), 2);
    assert_eq!(rig.count_right("center"), 0);
    rig.toggle_lock();
    assert!(!rig.editor.inspector_locked());
    assert_eq!(rig.inspected_name(), Some("center"));
    assert_eq!(rig.count_right("center"), 2);
}

#[test]
fn an_edit_made_while_locked_is_one_undo_step_on_the_locked_object() {
    let mut rig = Rig::new();
    rig.select(&["left"]);
    rig.toggle_lock();
    rig.click_row("center");
    let before = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    rig.type_in(Text::ComponentName, "Locked Rename");
    assert_eq!(rig.editor.session.revision(), revision + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ComponentName.plain())
    );
    assert_eq!(rig.object("left").name, "Locked Rename");
    let center = before.objects.iter().find(|o| o.id == "center").unwrap();
    assert_eq!(
        rig.object("center"),
        center,
        "the selected object is untouched"
    );
    assert_eq!(rig.ids(), ["center"]);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(rig.editor.inspector_locked());
}

#[test]
fn a_multi_edit_while_locked_changes_the_two_locked_objects() {
    let mut rig = Rig::new();
    rig.select(&["left", "right"]);
    rig.toggle_lock();
    rig.click_row("center");
    assert_eq!(rig.ids(), ["center"]);
    assert!(rig.editor.multi_draft.is_some());
    let before = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    // The last Position field is Z.
    rig.type_in(Text::ComponentPosition, "7");
    assert_eq!(rig.editor.session.revision(), revision + 1);
    assert_eq!(rig.object("left").transform.translation[2], 7.0);
    assert_eq!(rig.object("right").transform.translation[2], 7.0);
    let center = before.objects.iter().find(|o| o.id == "center").unwrap();
    assert_eq!(
        rig.object("center").transform,
        center.transform,
        "the selected object is untouched"
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn a_scene_tool_in_a_locked_inspector_waits_for_the_selection() {
    let mut rig = Rig::with(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Collider.instance("box".into()));
    });
    let owner = rig.editor.session.scene().objects[0].id.clone();
    rig.select(&[owner.as_str()]);
    let reason = |rig: &Rig| {
        let state = rig.editor.collider_inspector_state();
        assert_eq!(state.entries.len(), 1);
        state.entries[0].1
    };
    assert_eq!(reason(&rig), None);
    rig.toggle_lock();
    assert_eq!(reason(&rig), None, "locked to the selection itself");
    let other = rig.editor.session.scene().objects[1].id.clone();
    rig.select(&[other.as_str()]);
    assert_eq!(reason(&rig), Some(Text::InspectorLockedTool));
    let button = rig
        .find(Text::EditCollider.plain(), |pos| pos.x > 350.0)
        .expect("the locked object's Edit Collider button");
    rig.click(button);
    assert!(
        rig.editor.collider_tool.mode().is_none(),
        "the button is off"
    );
    rig.select(&[owner.as_str()]);
    assert_eq!(reason(&rig), None);
}

#[test]
fn deleting_or_undoing_the_locked_object_unlocks() {
    let mut rig = Rig::new();
    rig.select(&["right"]);
    assert!(rig.editor.set_inspector_lock(true));
    rig.select(&["center"]);
    rig.editor.command(Action::Delete);
    assert!(rig.editor.inspector_locked(), "another object was deleted");
    rig.select(&["right"]);
    rig.editor.command(Action::Delete);
    assert!(!rig.editor.inspector_locked());
    assert!(rig.editor.draft.is_none());

    let mut rig = Rig::new();
    rig.editor.command(Action::CreateEmpty);
    let created = rig.editor.draft.as_ref().unwrap().id.clone();
    assert!(rig.editor.set_inspector_lock(true));
    rig.select(&["left"]);
    assert_eq!(rig.editor.draft.as_ref().unwrap().id, created);
    rig.editor.command(Action::Undo);
    assert!(!rig.editor.inspector_locked());
    assert_eq!(rig.inspected_name(), Some("left"));
}

#[test]
fn a_locked_reference_field_takes_a_hierarchy_drop_and_keeps_out_asset_clicks() {
    let directory = tempfile::tempdir().unwrap();
    let assets = directory.path().join("Assets");
    std::fs::create_dir(&assets).unwrap();
    std::fs::write(
        assets.join("Fields.lua"),
        r#"return {
            properties = { target = "object" },
            on_update = function() end,
        }"#,
    )
    .unwrap();
    let path = directory.path().join("scene.json");
    ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("scene")).unwrap(),
    )
    .unwrap()
    .save_new(&path)
    .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let mut ids = Vec::new();
    for name in ["Turret", "Drag Target", "Bystander"] {
        editor.select(None);
        editor.command(Action::CreateEmpty);
        let mut object = editor.draft.as_ref().unwrap().clone();
        object.name = name.into();
        editor
            .session
            .put_object(editor.session.revision(), object.clone())
            .unwrap();
        editor.refresh();
        ids.push(object.id);
    }
    let [turret, target, bystander] = [&ids[0], &ids[1], &ids[2]];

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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let script = loop {
        draw(&mut editor, vec![]);
        if let Some(id) = editor.assets.as_ref().and_then(|assets| {
            assets.infos().find_map(|info| {
                (info.source == "Assets/Fields.lua" && assets.ready_script(&info.id).is_some())
                    .then(|| info.id.clone())
            })
        }) {
            break id;
        }
        assert!(std::time::Instant::now() < deadline, "script asset loads");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    editor.select(Some(turret.clone()));
    editor.add_component(AddComponent::Script {
        source: script,
        owner: turret.clone(),
    });
    let property = |editor: &ComponentWorkspace| {
        let object = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == *turret)
            .unwrap();
        let Component::Script { binding, .. } = &object.components[0].kind else {
            panic!("expected Script")
        };
        binding.properties.get("target").cloned()
    };
    assert!(editor.set_inspector_lock(true));
    editor.select(Some(bystander.clone()));

    let locate = |output: &egui::FullOutput, label: &str, keep: &dyn Fn(egui::Pos2) -> bool| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.pos + text.galley.size() / 2.0).filter(|pos| keep(*pos))
            }
            _ => None,
        })
    };
    let output = draw(&mut editor, vec![]);
    let field = locate(&output, Text::ScriptNoneObject.plain(), &|_| true)
        .expect("the locked object's reference field");
    let start = locate(&output, "Drag Target", &|pos| pos.x < 350.0).expect("Hierarchy row");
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
    let selection: Vec<_> = editor.selection.iter().cloned().collect();
    assert_eq!(
        selection,
        [bystander.clone()],
        "the drop leaves the selection"
    );
    assert_eq!(editor.draft.as_ref().unwrap().id, *turret);

    // Clicking an asset highlights it but leaves the locked Inspector alone.
    let output = draw(&mut editor, vec![]);
    let tile = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text)
                if text.galley.job.text.starts_with("Fields") && text.pos.x > 350.0 =>
            {
                Some(text.pos + text.galley.size() / 2.0)
            }
            _ => None,
        })
        .expect("the script's Assets tile");
    draw(&mut editor, vec![egui::Event::PointerMoved(tile)]);
    draw(&mut editor, vec![button(tile, true)]);
    draw(&mut editor, vec![button(tile, false)]);
    let output = draw(&mut editor, vec![]);
    assert!(
        editor.asset_browser.selected.is_some(),
        "the asset is selected"
    );
    assert_eq!(editor.draft.as_ref().unwrap().id, *turret);
    let turret_texts = |output: &egui::FullOutput| {
        output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::epaint::Shape::Text(text)
                    if text.galley.job.text == "Turret" && text.pos.x > 350.0)
            })
            .count()
    };
    // The lock row and the locked object's Name field, not the asset.
    assert_eq!(turret_texts(&output), 2);
    assert!(editor.set_inspector_lock(false));
    let output = draw(&mut editor, vec![]);
    assert_eq!(
        turret_texts(&output),
        0,
        "unlocked, the asset takes the Inspector"
    );
}
