//! Save Data in Project Settings: each edit is one Undo step, and a Play
//! started from the editor follows it.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::project_settings::ProjectPage;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_support::save_data::SaveSettings;

fn saves(rig: &Rig) -> SaveSettings {
    let observed = rig.editor.startup_project.as_ref().unwrap().observe();
    observed.unwrap().player_window().unwrap().saves.clone()
}

fn open(rig: &mut Rig) {
    rig.editor.project_settings = Some(ProjectPage::Player);
    rig.frame(vec![]);
    rig.frame(vec![]);
}

fn type_and_enter(rig: &mut Rig, field: Text, typed: &str) {
    rig.type_in(field, typed);
    if typed.is_empty() {
        // Typing nothing leaves the selected text; delete it.
        rig.key(egui::Key::Backspace);
    }
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn save_version_is_set_in_project_settings_one_undo_step_at_a_time() {
    let mut rig = Rig::new(|_| {});
    open(&mut rig);
    assert!(saves(&rig).is_default());
    type_and_enter(&mut rig, Text::PlayerSaveVersion, "3");
    assert_eq!(saves(&rig).version, 3);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerSaveVersion.plain())
    );
    // Not a version: refused, and nothing changes.
    type_and_enter(&mut rig, Text::PlayerSaveVersion, "0");
    assert_eq!(saves(&rig).version, 3);
    assert_eq!(rig.editor.session.revision(), 1);
    // An empty field is the default, which the project file leaves out.
    type_and_enter(&mut rig, Text::PlayerSaveVersion, "");
    assert!(saves(&rig).is_default());
    rig.editor.command(Action::Undo);
    assert_eq!(saves(&rig).version, 3);
    rig.editor.command(Action::Undo);
    assert!(saves(&rig).is_default());
}

#[test]
fn notice_edited_saves_turns_on_the_save_key() {
    let mut rig = Rig::new(|_| {});
    open(&mut rig);
    let toggle = component_field::test_field(&rig.ctx, Text::PlayerNoticeEdits).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(toggle));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert!(saves(&rig).notice_edits);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerNoticeEdits.plain())
    );
    type_and_enter(&mut rig, Text::PlayerSaveKey, "blue door");
    assert_eq!(saves(&rig).key, "blue door");
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerSaveKey.plain())
    );
    rig.editor.command(Action::Undo);
    assert_eq!(saves(&rig).key, "");
    rig.editor.command(Action::Undo);
    assert!(saves(&rig).is_default());
}
