//! Project Settings → Build: build configurations through the page's controls.
use super::component_inspector_commit_tests::Rig;
use super::{ProjectPage, Text};
use crate::scene_editor::project_startup::{
    configurations::{Configuration, Configurations},
    ProjectDirectory,
};
use crate::workspace::Action;
use eframe::egui;
use egui::accesskit::{Action as Access, ActionRequest, NodeId, TreeId};
use std::path::PathBuf;

struct Page {
    rig: Rig,
    project: ProjectDirectory,
}

impl Page {
    fn open() -> Self {
        let mut rig = Rig::new(|_| {});
        rig.ctx.enable_accesskit();
        let project = rig.editor.startup_project.as_ref().unwrap().clone();
        let id = rig.editor.session.scene().id.clone();
        project
            .edit_build_scenes(vec![("scene.json".into(), id)])
            .unwrap();
        rig.editor.project_settings = Some(ProjectPage::Build);
        let mut page = Self { rig, project };
        page.settle();
        page
    }

    fn settle(&mut self) -> egui::FullOutput {
        self.rig.frame(vec![]);
        self.rig.frame_output(vec![])
    }

    fn file(&self) -> PathBuf {
        self.project.root().join(".rot-project.json")
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(self.file()).unwrap()
    }

    fn all(&self) -> Configurations {
        self.project.observe().unwrap().configurations().unwrap()
    }

    fn chosen(&self) -> Option<String> {
        self.all()
            .chosen()
            .map(Configuration::name)
            .map(str::to_owned)
    }

    /// The control whose tip is `tip`, wherever the page has scrolled.
    fn find(&mut self, tip: &str) -> Option<(NodeId, bool)> {
        let output = self.settle();
        let tree = output.platform_output.accesskit_update.unwrap();
        tree.nodes
            .iter()
            .find(|(_, node)| node.description() == Some(tip) && node.role() != egui::Role::Label)
            .map(|(id, node)| (*id, node.is_disabled()))
    }

    fn click(&mut self, tip: &str) {
        let (target_node, disabled) = self.find(tip).unwrap_or_else(|| panic!("no {tip}"));
        assert!(!disabled, "{tip} is disabled");
        self.rig
            .frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Access::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })]);
        self.settle();
    }

    fn label(&self, undo: bool) -> Option<&str> {
        self.rig.editor.session.history_label(undo)
    }

    fn undo(&mut self) {
        self.rig.editor.command(Action::Undo);
        assert_eq!(self.rig.editor.error, None);
        self.settle();
    }

    fn redo(&mut self) {
        self.rig.editor.command(Action::Redo);
        assert_eq!(self.rig.editor.error, None);
        self.settle();
    }

    fn page_error(&self) -> Option<&str> {
        let state = self.rig.editor.build_scenes_settings.as_ref()?;
        state.as_ref().unwrap().error.as_deref()
    }
}

fn using(name: &str) -> String {
    Text::BuildConfigurationUse.plain().replace("{name}", name)
}

#[test]
fn every_change_to_the_list_is_one_step_that_undo_reverses() {
    let mut page = Page::open();
    let first = page.bytes();
    let mut steps = vec![first.clone()];
    let mut labels = Vec::new();
    let mut step = |page: &Page, label: Text| {
        assert_eq!(page.label(true), Some(label.plain()));
        labels.push(label);
        steps.push(page.bytes());
    };

    page.click(Text::BuildConfigurationAddTip.plain());
    assert_eq!(page.chosen().as_deref(), Some("Configuration 2"));
    step(&page, Text::BuildConfigurationAddEdit);

    page.click(Text::BuildConfigurationRenameTip.plain());
    page.rig.type_in(Text::BuildConfigurationName, "Demo");
    page.rig.key(egui::Key::Enter);
    page.settle();
    assert_eq!(page.chosen().as_deref(), Some("Demo"));
    step(&page, Text::BuildConfigurationRenameEdit);

    page.rig
        .type_in(Text::BuildConfigurationOutput, "../builds/demo");
    page.rig.key(egui::Key::Enter);
    page.settle();
    assert_eq!(page.all().output(Some("Demo")), Some("../builds/demo"));
    step(&page, Text::BuildConfigurationOptions);

    page.click(Text::BuildDevelopmentHint.plain());
    assert!(page.all().chosen().unwrap().preferences().development);
    step(&page, Text::BuildConfigurationOptions);

    page.click(Text::BuildConfigurationDuplicateTip.plain());
    assert_eq!(page.chosen().as_deref(), Some("Demo Copy"));
    assert_eq!(page.all().output(Some("Demo Copy")), None);
    step(&page, Text::BuildConfigurationDuplicateEdit);

    page.click(&using("Demo"));
    assert_eq!(page.chosen().as_deref(), Some("Demo"));
    step(&page, Text::BuildConfigurationChooseEdit);

    page.click(Text::BuildConfigurationDeleteTip.plain());
    assert_eq!(page.chosen(), None);
    assert_eq!(page.all().names(), ["Default", "Demo Copy"]);
    step(&page, Text::BuildConfigurationDeleteEdit);

    let edits = labels.len();
    assert_eq!(
        page.rig.editor.session.history_position(),
        (edits, edits),
        "one step each"
    );
    for before in steps[..edits].iter().rev() {
        page.undo();
        assert_eq!(&page.bytes(), before);
    }
    assert_eq!(page.bytes(), first);
    for after in &steps[1..] {
        page.redo();
        assert_eq!(&page.bytes(), after);
    }
}

#[test]
fn the_scene_list_edits_the_chosen_configuration_only() {
    let mut page = Page::open();
    let scene = std::fs::read_to_string(page.project.root().join("scene.json")).unwrap();
    let default = page.project.observe().unwrap().play_scene_list().unwrap();
    page.click(Text::BuildConfigurationAddTip.plain());
    let remove = Text::BuildScenesRemove
        .plain()
        .replace("{scene}", "scene.json");
    page.click(&remove);
    let chosen = page.project.observe_chosen().unwrap();
    assert!(chosen.play_scene_list().unwrap().is_empty());
    assert_eq!(page.label(true), Some(Text::BuildScenesEdit.plain()));
    let observed = page.project.observe().unwrap();
    assert_eq!(observed.play_scene_list().unwrap(), default);
    page.undo();
    let chosen = page.project.observe_chosen().unwrap();
    assert_eq!(chosen.play_scene_list().unwrap(), default);

    // A listed scene whose file is gone is marked, and can be removed.
    std::fs::remove_file(page.project.root().join("scene.json")).unwrap();
    page.rig.editor.build_scenes_settings = None;
    let missing = Text::BuildSceneMissing
        .plain()
        .replace("{scene}", "scene.json");
    let shown = |page: &mut Page| {
        let tree = page.settle().platform_output.accesskit_update.unwrap();
        tree.nodes.iter().any(|(_, node)| {
            [node.label(), node.value()]
                .into_iter()
                .flatten()
                .any(|text| text.contains(missing.as_str()))
        })
    };
    assert!(shown(&mut page));
    page.click(&remove);
    assert!(!shown(&mut page));
    std::fs::write(page.project.root().join("scene.json"), scene).unwrap();
}

#[test]
fn defaults_options_undo_after_the_build_dialog_changed_them() {
    let mut page = Page::open();
    page.click(Text::BuildDevelopmentHint.plain());
    let options = |page: &Page| {
        page.project
            .observe()
            .unwrap()
            .build_preferences()
            .unwrap()
            .development
    };
    assert!(options(&page));
    // The dialog writes the same options without a step.
    let observed = page.project.observe().unwrap();
    observed.set_build_preferences(Default::default()).unwrap();
    let observed = page.project.observe().unwrap();
    let mut other = observed.build_preferences().unwrap();
    other.development = true;
    observed.set_build_preferences(other).unwrap();
    page.undo();
    assert!(!options(&page));
    page.redo();
    assert!(options(&page));
}

#[test]
fn a_refused_name_or_folder_changes_nothing_and_says_why() {
    let mut page = Page::open();
    let rename = Text::BuildConfigurationRenameTip.plain();
    let (_, disabled) = page.find(rename).expect("Rename and Delete on Default");
    assert!(disabled);
    page.click(Text::BuildConfigurationAddTip.plain());
    let before = page.bytes();
    let position = page.rig.editor.session.history_position();

    page.click(Text::BuildConfigurationRenameTip.plain());
    page.rig.type_in(Text::BuildConfigurationName, "default");
    page.rig.key(egui::Key::Enter);
    page.settle();
    assert!(page.page_error().unwrap().contains("Use another name"));

    page.click(Text::BuildConfigurationRenameTip.plain());
    page.rig.type_in(Text::BuildConfigurationName, "Cancelled");
    page.rig.key(egui::Key::Escape);
    page.settle();
    assert_eq!(
        page.rig.editor.project_settings,
        Some(ProjectPage::Build),
        "Escape cancels the name and leaves the window open"
    );

    page.rig
        .type_in(Text::BuildConfigurationOutput, "Assets/demo");
    page.rig.key(egui::Key::Enter);
    page.settle();
    assert!(page.page_error().unwrap().contains("Assets"));
    assert_eq!(page.bytes(), before);
    assert_eq!(page.rig.editor.session.history_position(), position);
}
