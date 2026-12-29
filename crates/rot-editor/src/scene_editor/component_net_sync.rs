//! Inspector fields for the Net Sync component.
use super::component_field;
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::net_sync::{NetSync, SendTo};

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, value: &mut NetSync) {
    ui_kit::property_row_with_label(ui, Text::NetSendRate.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut value.send_rate,
            Text::NetSendRate,
            0.1,
            NetSync::MIN_SEND_RATE..=NetSync::MAX_SEND_RATE,
        )
        .labelled_by(id)
        .on_hover_text(Text::NetSendRateHelp.plain());
    });
    crate::ui_kit::checkbox_row(ui, &mut value.interpolate, Text::NetInterpolate.plain())
        .on_hover_text(Text::NetInterpolateHelp.plain());
    crate::ui_kit::checkbox_row(ui, &mut value.sync_animator, Text::NetSyncAnimator.plain())
        .on_hover_text(Text::NetSyncAnimatorHelp.plain());
    crate::ui_kit::checkbox_row(ui, &mut value.host_decides, Text::NetHostDecides.plain())
        .on_hover_text(Text::NetHostDecidesHelp.plain());
    send_to_row(ui, value);
    if value.send_to == SendTo::Near {
        ui_kit::property_row_with_label(ui, Text::NetNearDistance.plain(), |ui, id| {
            component_field::number(
                ui,
                &mut value.near_distance,
                Text::NetNearDistance,
                0.5,
                NetSync::MIN_NEAR_DISTANCE..=NetSync::MAX_NEAR_DISTANCE,
            )
            .labelled_by(id)
            .on_hover_text(Text::NetNearDistanceHelp.plain());
        });
    }
}

/// Which games are sent the object.
fn send_to_row(ui: &mut egui::Ui, value: &mut NetSync) {
    let name = |choice| match choice {
        SendTo::Everyone => Text::NetSendToEveryone,
        SendTo::Near => Text::NetSendToNear,
        SendTo::OwnerOnly => Text::NetSendToOwnerOnly,
    };
    ui_kit::property_row_with_label(ui, Text::NetSendTo.plain(), |ui, label_id| {
        let salt = "net-send-to";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(name(value.send_to).plain())
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for choice in [SendTo::Everyone, SendTo::Near, SendTo::OwnerOnly] {
                    if ui
                        .selectable_value(&mut value.send_to, choice, name(choice).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(Text::NetSendToHelp.plain());
        focus.restore(ui, &response, chosen);
        if chosen {
            // The distance only means something for Near, and is not kept
            // in the file for the others.
            if value.send_to != SendTo::Near {
                value.near_distance = NetSync::DEFAULT_NEAR_DISTANCE;
            }
            component_field::note(ui, Text::NetSendTo);
        }
    });
}

/// Who sends this object's pose in the running game, shown in Play Values.
pub(in crate::scene_editor) fn owner_row(ui: &mut egui::Ui, owner: Option<(u32, bool)>) {
    let text = match owner {
        None => Text::NetOffline.plain().to_owned(),
        Some((peer, true)) => format!(
            "{} ({} {peer})",
            Text::NetThisGame.plain(),
            Text::NetPeer.plain()
        ),
        Some((peer, false)) => format!("{} {peer}", Text::NetPeer.plain()),
    };
    ui_kit::property_row_with_label(ui, Text::NetControlledBy.plain(), |ui, id| {
        ui.label(text)
            .labelled_by(id)
            .on_hover_text(Text::NetControlledByHelp.plain());
    });
}

/// One Net Sync per object.
pub(in crate::scene_editor) fn can_add(owner: &ObjectNode) -> bool {
    !owner
        .components
        .iter()
        .any(|component| matches!(component.kind, Component::NetSync(_)))
}

#[cfg(test)]
mod tests {
    use super::super::ComponentWorkspace;
    use crate::workspace::Action;
    use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
    use rot_scene::net_sync::{NetSync, SendTo};
    use rot_scene::{Scene, Session};
    use serde_json::json;

    #[test]
    fn net_sync_is_added_and_edited_through_mcp_with_undo() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("sync")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let created = editor.ai_command(
            "session",
            "scene_create",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"runner",
                "name":"Runner",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let before = editor.session.scene().clone();
        let edit = |editor: &mut ComponentWorkspace, edits: serde_json::Value| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":edits,
                }),
            )
        };
        let sync = |operation: &str, id: &str, value: serde_json::Value| {
            let mut component = json!({"id":id, "enabled":true, "type":"net_sync"});
            component
                .as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            json!([{"operation":operation, "object_id":"runner", "component":component}])
        };
        let stored = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::NetSync(sync) => Some(sync.clone()),
                    _ => None,
                })
        };
        let added = edit(&mut editor, sync("add", "runner-sync", json!({})));
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(stored(&editor), Some(NetSync::default()));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);

        let changed = edit(
            &mut editor,
            sync(
                "replace",
                "runner-sync",
                json!({"send_rate":30, "interpolate":false}),
            ),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"runner", "component_id":"runner-sync"}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "net_sync", "{inspected}");
        assert_eq!(
            (&component["send_rate"], &component["interpolate"]),
            (&json!(30), &json!(false))
        );
        let near = edit(
            &mut editor,
            sync(
                "replace",
                "runner-sync",
                json!({"send_to":"near", "near_distance":30.0, "host_decides":true}),
            ),
        );
        assert_eq!(near["ok"], true, "{near}");
        let kept = stored(&editor).unwrap();
        assert_eq!((kept.send_to, kept.near_distance), (SendTo::Near, 30.0));
        assert!(kept.host_decides);
        let revision = editor.session.revision();
        for invalid in [
            json!({"send_rate":0}),
            json!({"send_rate":61}),
            json!({"send_to":"near", "near_distance":0.0}),
            json!({"send_to":"nobody"}),
        ] {
            let refused = edit(&mut editor, sync("replace", "runner-sync", invalid));
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let second = edit(&mut editor, sync("add", "runner-sync-2", json!({})));
        assert_eq!(second["ok"], false, "one Net Sync per object: {second}");
        assert_eq!(editor.session.revision(), revision);
        let dynamic = editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[{"operation":"add", "object_id":"runner", "component":{
                    "id":"runner-body", "enabled":true, "type":"rigid_body",
                    "body_type":"dynamic", "mass":1.0}}],
            }),
        );
        assert_eq!(dynamic["ok"], true, "beside a Dynamic body: {dynamic}");
        // Add Component hides a second Net Sync.
        let runner = |editor: &ComponentWorkspace| {
            editor
                .session
                .scene()
                .objects
                .iter()
                .find(|object| object.id == "runner")
                .unwrap()
                .clone()
        };
        assert!(!super::can_add(&runner(&editor)));
        let mut bare = runner(&editor);
        bare.components.clear();
        assert!(super::can_add(&bare));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }
}
