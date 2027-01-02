//! The Decal component: Inspector fields, which components may sit beside
//! it, and Object > 3D Object > Decal.
use super::component_field;
use super::component_game_ui::texture_field;
use super::ComponentWorkspace;
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::component_workspace::component_inspector::AddComponent;
use crate::workspace::Action;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, TextureRole};
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::decal::Decal;
use rot_scene::{SceneError, Transform};
use std::ops::RangeInclusive;

/// Texture, Color, the box, Fade and Sorting Order.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    value: &mut Decal,
    assets: Option<&AssetStore>,
    legacy_display: bool,
    layers: &rot_scene::sorting_layers::SortingLayers,
) {
    texture_field(ui, &mut value.texture, assets, false);
    ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, id| {
        let mut picked = value.color;
        if ui
            .color_edit_button_rgba_unmultiplied(&mut picked)
            .labelled_by(id)
            .on_hover_text(Text::UiColor.plain())
            .changed()
        {
            value.color = picked.map(|channel| channel.clamp(0.0, 1.0));
            component_field::note(ui, Text::UiColor);
        }
    });
    let [x, y, z] = &mut value.size;
    for (label, side) in [
        (Text::WaterSizeX, x),
        (Text::DecalSizeY, y),
        (Text::WaterSizeZ, z),
    ] {
        number(ui, label, side, 0.05, 0.01..=Decal::MAX_SIZE);
    }
    number(ui, Text::DecalFade, &mut value.fade, 0.01, 0.0..=1.0);
    crate::scene_editor::component_workspace::component_sorting_layers::sorting_layer_field(
        ui,
        &mut value.sorting_layer,
        layers,
    );
    number(
        ui,
        Text::SpriteSortingOrder,
        &mut value.sorting_order,
        0.05,
        Decal::SORTING_ORDER,
    );
    normal_map_field(ui, &mut value.normal_texture, assets);
    if value.normal_texture.is_some() {
        number_with_tip(
            ui,
            Text::DecalNormalStrength,
            Text::DecalNormalStrengthTip,
            &mut value.normal_strength,
            0.01,
            Decal::NORMAL_STRENGTH,
        );
    }
    number_with_tip(
        ui,
        Text::Roughness,
        Text::DecalRoughnessTip,
        &mut value.roughness,
        0.01,
        Decal::ROUGHNESS,
    );
    number_with_tip(
        ui,
        Text::Metallic,
        Text::DecalMetallicTip,
        &mut value.metallic,
        0.01,
        0.0..=1.0,
    );
    if legacy_display {
        ui.weak(Text::DecalSurfaceHdrOnly.plain());
    }
}

fn number<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
) {
    number_with_tip(ui, label, label, value, speed, range);
}

fn number_with_tip<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(tip.plain());
    });
}

/// Whether `id` names a texture imported as Linear data, the kind a decal's
/// Normal Map is read as. Without the project's assets nothing is known.
fn is_data(assets: Option<&AssetStore>, id: &str) -> Option<bool> {
    let store = assets?;
    store.asset_info(id)?;
    Some(
        store
            .texture(id)
            .is_some_and(|texture| texture.role == TextureRole::Data),
    )
}

/// The Normal Map picker: every ready texture, Linear data first, and a
/// note under it while the chosen one is not Linear data.
fn normal_map_field(ui: &mut egui::Ui, texture: &mut Option<String>, assets: Option<&AssetStore>) {
    let mut chosen = false;
    ui_kit::property_row_with_label(ui, Text::DecalNormalMap.plain(), |ui, label| {
        use super::{asset_panel::AssetDrag, component_declared_properties::ReferenceKind};
        let caption = texture
            .as_deref()
            .map(|id| {
                assets
                    .and_then(|store| store.asset_info(id))
                    .map_or(id, |info| {
                        info.source.rsplit('/').next().unwrap_or(&info.source)
                    })
            })
            .unwrap_or(Text::ComponentNoTexture.plain());
        let focus = ComboFocus::capture(ui, "decal-normal-map");
        let response = egui::ComboBox::from_id_salt("decal-normal-map")
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(texture.is_none(), Text::ComponentNoTexture.plain())
                    .clicked()
                {
                    *texture = None;
                    chosen = true;
                    ui.close();
                }
                let Some(store) = assets else {
                    return;
                };
                let mut listed: Vec<_> = store
                    .infos()
                    .filter(|info| {
                        info.kind == AssetKind::Texture && info.status == AssetStatus::Ready
                    })
                    .collect();
                listed.sort_by_key(|info| is_data(assets, &info.id) != Some(true));
                for info in listed {
                    if ui
                        .selectable_label(texture.as_ref() == Some(&info.id), &info.source)
                        .clicked()
                    {
                        *texture = Some(info.id.clone());
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::DecalNormalMapTip.plain());
        focus.restore(ui, &response, chosen);
        if let Some(drag) = response.dnd_hover_payload::<AssetDrag>() {
            if let Some(id) = drag
                .reference_id(assets, ReferenceKind::Asset)
                .filter(|id| assets.and_then(|store| store.texture(id)).is_some())
            {
                if AssetDrag::released(ui, &response).is_some() {
                    *texture = Some(id.to_owned());
                    chosen = true;
                }
            }
        }
    });
    if let Some(id) = texture.as_deref() {
        if is_data(assets, id) == Some(false) {
            ui.weak(Text::DecalNormalMapNotData.plain())
                .on_hover_text(Text::DecalNormalMapTip.plain());
        }
    }
    if chosen {
        component_field::note(ui, Text::DecalNormalMap);
    }
}

/// Add Component offers Decal only to an object without a renderer, Water
/// or another Decal, and none of those to an object with a Decal.
pub(in crate::scene_editor) fn can_add(kind: &AddComponent, owner: &ObjectNode) -> bool {
    let has = |test: fn(&Component) -> bool| owner.components.iter().any(|part| test(&part.kind));
    match kind {
        AddComponent::Decal => !has(|kind| {
            matches!(
                kind,
                Component::Decal(_)
                    | Component::Water(_)
                    | Component::MeshRenderer { .. }
                    | Component::SpriteRenderer(_)
            )
        }),
        AddComponent::MeshRenderer | AddComponent::SpriteRenderer | AddComponent::Water => {
            !has(|kind| matches!(kind, Component::Decal(_)))
        }
        _ => true,
    }
}

impl ComponentWorkspace {
    /// Object > 3D Object > Decal: a 1 by 1 by 1 box at the origin, one
    /// Undo step. `None` when `action` is another command.
    pub(super) fn create_decal(
        &mut self,
        action: Action,
        parent: Option<String>,
    ) -> Option<Result<String, SceneError>> {
        if action != Action::CreateDecal {
            return None;
        }
        let transform = self.at_view_focus(parent.as_deref(), Transform::default(), [0.0; 3]);
        Some(
            self.fresh_object_ids(None, "decal")
                .and_then(|(id, component_id)| {
                    self.insert_object(ObjectNode {
                        tags: Vec::new(),
                        layer: 0,
                        layer_generation: 0,
                        id,
                        name: action.label().into(),
                        enabled: true,
                        parent,
                        transform,
                        components: vec![AddComponent::Decal.instance(component_id)],
                    })
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::component_inspector::AddComponent;
    use super::super::component_inspector_commit_tests::Rig;
    use super::super::ComponentWorkspace;
    use crate::workspace::{Action, SceneIcon, Workspace};
    use eframe::egui;
    use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
    use rot_scene::decal::Decal;
    use rot_scene::{Scene, Session};
    use serde_json::json;

    fn editor(folder: &tempfile::TempDir) -> (ComponentWorkspace, std::path::PathBuf) {
        let path = folder.path().join("scene.scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("decal")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        (editor, path)
    }

    fn stored(editor: &ComponentWorkspace) -> Option<Decal> {
        editor
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Decal(decal) => Some(decal.clone()),
                _ => None,
            })
    }

    #[test]
    fn create_decal_is_one_undo_step_with_a_unit_box() {
        let folder = tempfile::tempdir().unwrap();
        let (mut editor, _) = editor(&folder);
        let before = editor.session.scene().clone();
        editor.command(Action::CreateDecal);
        let created = editor.session.scene().objects.last().unwrap().clone();
        assert_eq!(created.name, "Decal");
        assert_eq!(stored(&editor), Some(Decal::default()));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
    }

    /// A decal over empty space draws on nothing, so its icon selects it.
    #[test]
    fn the_icon_of_a_decal_over_empty_space_selects_it_until_hidden() {
        let mut rig = Rig::with_view(
            tempfile::tempdir().unwrap(),
            egui::vec2(1920.0, 1080.0),
            |scene| {
                scene.objects.truncate(1);
                let object = &mut scene.objects[0];
                object.parent = None;
                object.components = vec![AddComponent::Decal.instance("mark".into())];
            },
            |editor, ui| {
                editor.show_workspace(ui, true);
            },
        );
        let id = rig.editor.session.scene().objects[0].id.clone();
        let icon = |rig: &mut Rig| {
            let shapes = rig.frame(vec![]);
            let mut discs = shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Circle(disc) if disc.radius == 11.0 => Some(disc.center),
                _ => None,
            });
            let center = discs.next();
            assert!(discs.next().is_none(), "one icon");
            center
        };
        let click = |rig: &mut Rig, pos| {
            rig.editor.select(None);
            rig.frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                rig.frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            rig.frame(vec![]);
            rig.editor.selection.contains(&id)
        };
        let at = icon(&mut rig).expect("the decal's icon");
        assert!(click(&mut rig, at));
        rig.editor
            .workspace
            .prefs
            .scene_icons
            .set(SceneIcon::Decal, false);
        rig.frame(vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))]);
        assert_eq!(icon(&mut rig), None);
        assert!(!click(&mut rig, at));
    }

    #[test]
    fn decal_is_added_and_edited_through_mcp_with_undo() {
        let folder = tempfile::tempdir().unwrap();
        let (mut editor, path) = editor(&folder);
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255, 214, 40, 255])
            .unwrap();
        std::fs::write(folder.path().join("arrow.png"), png).unwrap();
        let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
        assets.import("arrow", "arrow.png").unwrap();
        editor.assets = Some(assets);
        let created = editor.ai_command(
            "session",
            "scene_group_create",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"mark",
                "name":"Mark",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let before = editor.session.scene().clone();
        let edit = |editor: &mut ComponentWorkspace, operation: &str, id: &str, value| {
            let mut component = json!({"id":id, "enabled":true, "type":"decal"});
            component
                .as_object_mut()
                .unwrap()
                .extend(serde_json::Value::as_object(&value).unwrap().clone());
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                    "edits":[{"operation":operation, "object_id":"mark", "component":component}],
                }),
            )
        };
        let added = edit(&mut editor, "add", "mark-decal", json!({}));
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(stored(&editor), Some(Decal::default()));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);

        let changed = edit(
            &mut editor,
            "replace",
            "mark-decal",
            json!({"texture":"arrow", "color":[1.0, 0.5, 0.25, 0.75],
                   "size":[2.0, 0.5, 3.0], "fade":0.1, "sorting_order":2}),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"mark", "component_id":"mark-decal"}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "decal", "{inspected}");
        assert_eq!(component["texture"], "arrow");
        assert_eq!(component["size"][2].as_f64().unwrap() as f32, 3.0);
        assert_eq!(component["fade"].as_f64().unwrap() as f32, 0.1);
        assert_eq!(component["sorting_order"], 2);
        assert_eq!(component["color"][3].as_f64().unwrap() as f32, 0.75);
        let revision = editor.session.revision();
        for invalid in [
            json!({"fade":2.0}),
            json!({"size":[0.0, 1.0, 1.0]}),
            json!({"color":[1.5, 1.0, 1.0, 1.0]}),
            json!({"sorting_order":40000}),
        ] {
            let refused = edit(&mut editor, "replace", "mark-decal", invalid);
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let second = edit(&mut editor, "add", "mark-decal-2", json!({}));
        assert_eq!(second["ok"], false, "one Decal per object: {second}");
        assert_eq!(editor.session.revision(), revision);
        let mark = editor.session.scene().objects[0].clone();
        use super::super::component_inspector::AddComponent;
        assert!(!super::can_add(&AddComponent::Decal, &mark));
        assert!(!super::can_add(&AddComponent::MeshRenderer, &mark));
        assert!(!super::can_add(&AddComponent::Water, &mark));
        assert!(super::can_add(&AddComponent::Collider, &mark));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }
}
