use super::{egui, AddComponent, ComponentPicker, ObjectNode, Text};

use egui::{vec2, Event, Modifiers, Pos2, Rect};

struct PickerFrames {
    size: egui::Vec2,
    anchor_y: f32,
    anchor_id: Option<egui::accesskit::NodeId>,
    menu: bool,
    project: tempfile::TempDir,
    assets: rot_assets::AssetStore,
    owner: ObjectNode,
    picker: ComponentPicker,
    ctx: egui::Context,
    shapes: Vec<egui::epaint::ClippedShape>,
    added: Vec<AddComponent>,
}

impl PickerFrames {
    fn new(scripts: &[(&str, &str)]) -> Self {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&root).unwrap();
        let project = tempfile::tempdir_in(root).unwrap();
        std::fs::create_dir(project.path().join("Assets")).unwrap();
        let mut assets = rot_assets::AssetStore::open(project.path()).unwrap();
        for &(id, source) in scripts {
            let path = project.path().join(source);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "return {}").unwrap();
            assets.import(id, source).unwrap();
        }
        Self {
            size: vec2(1440., 900.),
            anchor_y: 0.,
            anchor_id: None,
            menu: false,
            project,
            assets,
            owner: ObjectNode {
                id: "player".into(),
                name: "Player".into(),
                enabled: true,
                parent: None,
                transform: Default::default(),
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                components: vec![AddComponent::MeshRenderer.instance("mesh".into())],
            },
            picker: ComponentPicker::default(),
            ctx: egui::Context::default(),
            shapes: Vec::new(),
            added: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |ui| {
                if self.menu {
                    egui::MenuBar::new().ui(ui, |ui| {
                        self.added.extend(self.picker.show_with_label(
                            ui,
                            Text::ComponentMenu,
                            &self.owner,
                            Some(&self.assets),
                        ));
                    });
                } else {
                    ui.add_space(self.anchor_y);
                    self.added
                        .extend(self.picker.show(ui, &self.owner, Some(&self.assets)));
                }
            },
        );
        if let Some(tree) = output.platform_output.accesskit_update {
            if let Some((id, _)) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(Text::ComponentAdd.plain()))
            {
                self.anchor_id = Some(*id);
            }
        }
        output.textures_delta.clear();
        self.shapes = output.shapes;
    }

    fn text_center(&self, label: &str) -> Option<egui::Pos2> {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        self.shapes.iter().find_map(|shape| {
            let egui::epaint::Shape::Text(text) = &shape.shape else {
                return None;
            };
            let bounds = Rect::from_min_size(text.pos, text.galley.size());
            (text.galley.job.text == label
                && screen.intersect(shape.clip_rect).contains_rect(bounds))
            .then(|| bounds.center())
        })
    }

    fn open(&mut self) {
        self.frame(vec![]);
        let label = if self.menu {
            Text::ComponentMenu
        } else {
            Text::ComponentAdd
        };
        let pos = self.text_center(label.plain()).unwrap();
        self.frame(click(pos));
        self.frame(vec![]);
    }

    fn type_text(&mut self, value: &str) {
        self.frame(vec![egui::Event::Text(value.into())]);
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

    fn enter_script_page(&mut self) {
        self.type_text("sCrIpT");
        assert!(self.text_center(Text::ComponentScript.plain()).is_some());
        assert!(self
            .text_center(Text::ComponentMeshRenderer.plain())
            .is_none());
        self.key(egui::Key::Enter);
        assert!(self.added.is_empty());
    }
}

const WEST_WALK: &str = "Assets/West/Walk.lua";
const EAST_WALK: &str = "Assets/East/Walk.lua";

#[test]
fn search_typing_carries_into_scripts_and_enter_attaches_the_filtered_asset_once() {
    let mut frames = PickerFrames::new(&[("a-west", WEST_WALK), ("b-east", EAST_WALK)]);
    frames.open();
    assert!(frames
        .text_center(Text::ComponentMeshRenderer.plain())
        .is_some());
    frames.enter_script_page();

    // Type in the very next frame without clicking or waiting for focus.
    frames.type_text("eAsT/");
    assert!(frames.text_center(EAST_WALK).is_some());
    assert!(frames.text_center(WEST_WALK).is_none());
    frames.key(egui::Key::Enter);
    frames.frame(vec![]);
    assert!(frames.text_center(Text::ChooseScript.plain()).is_none());
    frames.key(egui::Key::Enter);
    assert!(
        matches!(frames.added.as_slice(), [AddComponent::Script { source, owner }]
        if source == "b-east" && owner == "player")
    );
}

#[test]
fn no_match_submits_nothing_and_escape_reopens_on_the_unfiltered_component_page() {
    let mut frames = PickerFrames::new(&[("west", WEST_WALK), ("east", EAST_WALK)]);
    frames.open();
    frames.enter_script_page();
    frames.type_text("west!");
    assert!(frames
        .text_center(Text::ComponentNoScriptFiles.plain())
        .is_some());
    frames.key(egui::Key::Enter);
    assert!(frames.added.is_empty());
    assert!(frames.text_center(Text::ChooseScript.plain()).is_some());
    frames.key(egui::Key::Backspace);
    assert!(frames.text_center(WEST_WALK).is_some());
    assert!(frames.text_center(EAST_WALK).is_none());

    frames.key(egui::Key::Escape);
    frames.frame(vec![]);
    assert!(frames.text_center(Text::ChooseScript.plain()).is_none());
    assert!(frames
        .text_center(Text::ComponentMeshRenderer.plain())
        .is_none());
    assert!(frames.added.is_empty());

    frames.open();
    assert!(frames.text_center(Text::ChooseScript.plain()).is_none());
    assert!(frames
        .text_center(Text::ComponentMeshRenderer.plain())
        .is_some());
    frames.enter_script_page();
    frames.type_text("walk");
    assert!(frames.text_center(WEST_WALK).is_some());
    assert!(frames.text_center(EAST_WALK).is_some());
}

#[test]
fn a_script_with_a_missing_source_cannot_be_attached() {
    let mut frames = PickerFrames::new(&[("west", WEST_WALK)]);
    std::fs::remove_file(frames.project.path().join(WEST_WALK)).unwrap();
    assert!(frames.assets.refresh("west").is_err());
    assert!(frames
        .assets
        .infos()
        .any(|info| { info.id == "west" && info.status == rot_assets::AssetStatus::Missing }));

    frames.open();
    frames.enter_script_page();
    frames.frame(vec![]);
    assert!(frames
        .text_center(Text::ComponentNoScriptFiles.plain())
        .is_some());
    frames.key(egui::Key::Enter);
    assert!(frames.added.is_empty());
}

#[test]
fn long_script_names_match_text_beyond_the_visible_prefix() {
    let name = format!("{}Waterfall.lua", "LongScriptName".repeat(12));
    let path = format!("Assets/{name}");
    let mut frames = PickerFrames::new(&[("west", WEST_WALK), ("long", &path)]);
    frames.open();
    frames.enter_script_page();
    frames.type_text("waterfall");
    assert!(frames.text_center(&name).is_some());
    assert!(frames.text_center("Walk.lua").is_none());
    frames.key(egui::Key::Enter);
    assert!(
        matches!(frames.added.as_slice(), [AddComponent::Script { source, owner }]
        if source == "long" && owner == "player")
    );
}

#[test]
fn search_cannot_add_another_copy_of_a_single_instance_component() {
    let mut frames = PickerFrames::new(&[]);
    let mut body = AddComponent::RigidBody.instance("body".into());
    body.enabled = false;
    frames
        .owner
        .components
        .extend([body, AddComponent::Foliage.instance("foliage".into())]);

    for label in [Text::ComponentRigidBody, Text::ComponentFoliage] {
        frames.open();
        frames.type_text(&label.plain().to_ascii_lowercase());
        assert!(frames.text_center(label.plain()).is_none());
        frames.key(egui::Key::Enter);
        assert!(frames.added.is_empty());
        frames.key(egui::Key::Escape);
    }
}

#[test]
fn arrow_navigation_scrolls_to_script_and_enter_opens_its_page() {
    let mut frames = PickerFrames::new(&[("walker", WEST_WALK)]);
    frames.open();
    frames.key(egui::Key::ArrowUp);
    for _ in 0..28 {
        frames.frame(vec![]);
    }
    assert!(frames.text_center(Text::ComponentScript.plain()).is_some());
    frames.key(egui::Key::Enter);
    frames.frame(vec![]);
    assert!(frames.text_center(Text::ChooseScript.plain()).is_some());
    assert!(frames.added.is_empty());
    frames.type_text("walk");
    frames.key(egui::Key::Enter);
    assert!(
        matches!(frames.added.as_slice(), [AddComponent::Script {source, ..}] if source=="walker")
    );
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

fn wheel(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., -2000.),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn wheel_reaches_the_last_row_of_both_picker_pages() {
    let scripts: Vec<_> = (0..18)
        .map(|i| (format!("walk{i:02}"), format!("Assets/Walk{i:02}.lua")))
        .collect();
    let sources: Vec<_> = scripts
        .iter()
        .map(|(id, path)| (id.as_str(), path.as_str()))
        .collect();
    for (menu, size, y) in [
        (false, vec2(1440., 900.), 710.),
        (false, vec2(1024., 768.), 579.),
        (true, vec2(960., 540.), 0.),
    ] {
        let mut frames = PickerFrames::new(&sources);
        frames.menu = menu;
        frames.size = size;
        frames.anchor_y = y;
        frames
            .ctx
            .global_style_mut(|s| s.spacing.interact_size.y = 26.);
        frames.open();
        for (search, last) in [
            (Text::ComponentSearch, Text::ComponentScript.plain()),
            (Text::ComponentSearchScripts, "Walk17.lua"),
        ] {
            for _ in 0..3 {
                frames.frame(vec![]);
            }
            let field = frames
                .text_center(search.plain())
                .expect("Search should be visible");
            frames.frame(wheel(field + vec2(0., 37.)));
            for _ in 0..35 {
                frames.frame(vec![]);
            }
            let end = frames
                .text_center(last)
                .unwrap_or_else(|| panic!("unreachable {last} at {size:?}"));
            assert_eq!(
                frames.text_center(search.plain()),
                Some(field),
                "the field scrolled away"
            );
            assert!(frames.added.is_empty());
            frames.frame(click(end));
        }
        assert!(
            matches!(frames.added.as_slice(), [AddComponent::Script { source, owner }]
            if source == "walk17" && owner == "player")
        );
    }
}

#[test]
fn pointer_script_choice_keeps_picker_open_until_attach_or_dismiss() {
    let mut frames = PickerFrames::new(&[("walk", WEST_WALK)]);
    let choose = Text::ChooseScript.plain();
    for exit in ["escape", "outside", "attach"] {
        frames.open();
        frames.type_text("Script");
        frames.frame(click(
            frames.text_center(Text::ComponentScript.plain()).unwrap(),
        ));
        frames.frame(vec![]);
        assert!(
            frames.text_center(choose).is_some(),
            "Script chooser was dismissed"
        );
        match exit {
            "escape" => frames.key(egui::Key::Escape),
            "outside" => frames.frame(click(egui::pos2(1100., 800.))),
            _ => frames.frame(click(frames.text_center("Walk.lua").unwrap())),
        }
        if exit == "attach" {
            assert!(
                matches!(frames.added.as_slice(), [AddComponent::Script { source, owner }]
                if source == "walk" && owner == "player")
            );
        } else {
            assert!(frames.added.is_empty());
        }
        frames.frame(vec![]);
        assert!(
            frames.text_center(choose).is_none(),
            "{exit} left the chooser open"
        );
    }
}

#[test]
fn a_new_script_cannot_inherit_focus_from_another_row() {
    let mut frames = PickerFrames::new(&[("b", WEST_WALK), ("c", EAST_WALK)]);
    frames.open();
    frames.enter_script_page();
    frames.frame(vec![]);
    frames.key(egui::Key::ArrowUp);
    frames.frame(vec![]);
    // A background import sorts before the focused, last item.
    let path = "Assets/Another.lua";
    std::fs::write(frames.project.path().join(path), "return {}").unwrap();
    frames.assets.import("a", path).unwrap();
    frames.frame(vec![]);
    frames.key(egui::Key::Enter);
    let [AddComponent::Script { source, .. }] = frames.added.as_slice() else {
        panic!("expected one script");
    };
    assert_eq!(source, "c");
}

#[test]
fn filter_change_drops_in_flight_scroll_to_the_old_last_item() {
    let mut frames = PickerFrames::new(&[]);
    frames.size = vec2(1024., 640.);
    frames.open();
    frames.key(egui::Key::ArrowUp);
    frames.frame(vec![]);
    frames.frame(vec![]);
    let field = frames.text_center(Text::ComponentSearch.plain()).unwrap();
    frames.frame(click(field));
    frames.type_text("e");
    for _ in 0..32 {
        frames.frame(vec![]);
        assert!(
            frames
                .text_center(Text::ComponentMeshRenderer.plain())
                .is_some(),
            "old scroll target moved the first filtered entry out of view"
        );
    }
    assert!(frames.text_center(Text::ComponentScript.plain()).is_none());
}

#[test]
fn escape_and_immediate_accessibility_reopen_start_with_all_components() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let mut frames = PickerFrames::new(&[("c", EAST_WALK)]);
    frames.ctx.enable_accesskit();
    frames.open();
    frames.enter_script_page();
    frames.type_text("east");
    frames.key(egui::Key::Escape);
    frames.frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: frames.anchor_id.unwrap(),
        data: None,
    })]);
    frames.frame(vec![]);
    assert!(frames.text_center(Text::ChooseScript.plain()).is_none());
    assert!(frames
        .text_center(Text::ComponentMeshRenderer.plain())
        .is_some());
    frames.enter_script_page();
    frames.type_text("walk");
    assert!(frames.text_center("Walk.lua").is_some());
    assert!(frames.added.is_empty());
}

#[test]
fn keyboard_focus_reveals_distinct_paths_for_truncated_duplicate_names() {
    let base = "Assets/VeryLongDirectoryWithLotsOfCommonText/AnotherLongDirectory";
    let east = format!("{base}/East/Walk.lua");
    let west = format!("{base}/West/Walk.lua");
    let mut frames = PickerFrames::new(&[("a", &east), ("b", &west)]);
    frames.open();
    frames.enter_script_page();
    frames.frame(vec![]);
    for path in [&east, &west] {
        assert!(frames.shapes.iter().any(|s| matches!(&s.shape,
            egui::epaint::Shape::Text(t) if t.galley.job.text == *path && t.galley.elided)));
    }
    for path in [&east, &west] {
        frames.key(egui::Key::ArrowDown);
        for _ in 0..4 {
            frames.frame(vec![]);
        }
        assert!(
            frames.shapes.iter().any(|s| matches!(&s.shape,
            egui::epaint::Shape::Text(t) if t.galley.job.text == *path && !t.galley.elided)),
            "missing focused path {path}"
        );
    }
}

#[test]
fn keyboard_path_preview_does_not_block_a_pointer_choice_on_the_next_row() {
    let mut frames = PickerFrames::new(&[("a", EAST_WALK), ("b", WEST_WALK)]);
    frames.open();
    frames.enter_script_page();
    frames.frame(vec![]);
    frames.key(egui::Key::ArrowDown);
    for _ in 0..5 {
        frames.frame(vec![]);
    }
    let next = frames.text_center(WEST_WALK).unwrap();
    frames.frame(click(next));
    assert!(matches!(frames.added.as_slice(),
        [AddComponent::Script { source, .. }] if source == "b"));
}
