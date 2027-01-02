use super::super::component_workspace::component_game_ui::{
    anchor_grid, apply_preset, texture_field,
};
use super::{
    component_field, egui, ui_kit, Component, Field, Number, SceneError, Text, TransformEdit,
};
use rot_assets::AssetStore;
use rot_scene::game_ui::{UiAlignX, UiAlignY, UiFillDirection, UiImageDrawAs};

#[derive(Clone)]
pub(super) enum Fields {
    Button {
        interactable: Field<bool>,
        colors: [Field<[f32; 4]>; 4],
    },
    Canvas {
        sort: Field<i32>,
        height: Number,
    },
    Rect {
        anchors: Field<[[f32; 2]; 2]>,
    },
    Text {
        content: Field<String>,
        size: Number,
        color: Field<[f32; 4]>,
        horizontal: Field<UiAlignX>,
        vertical: Field<UiAlignY>,
        wrap: Field<bool>,
    },
    Image {
        color: Field<[f32; 4]>,
        fill: Number,
        direction: Field<UiFillDirection>,
        texture: Box<Field<Option<String>>>,
        draw_as: Field<UiImageDrawAs>,
        fill_center: Field<bool>,
    },
}

impl Fields {
    pub(super) fn new(kind: &Component) -> Option<Self> {
        Some(match kind {
            Component::UiButton(button) => Self::Button {
                interactable: Field::new(button.interactable),
                colors: [
                    button.normal,
                    button.highlighted,
                    button.pressed,
                    button.disabled,
                ]
                .map(Field::new),
            },
            Component::UiCanvas(canvas) => Self::Canvas {
                sort: Field::new(canvas.sort_order),
                height: Number::new(canvas.reference_height).within(1.0..=16384.0),
            },
            Component::UiRect(rect) => Self::Rect {
                anchors: Field::new([rect.anchor_min, rect.anchor_max]),
            },
            Component::UiText(text) => Self::Text {
                content: Field::new(text.text.clone()),
                size: Number::new(text.font_size).within(1.0..=1024.0),
                color: Field::new(text.color),
                horizontal: Field::new(text.align_x),
                vertical: Field::new(text.align_y),
                wrap: Field::new(text.wrap),
            },
            Component::UiImage(image) => Self::Image {
                color: Field::new(image.color),
                fill: Number::new(image.fill).within(0.0..=1.0),
                direction: Field::new(image.fill_direction),
                texture: Box::new(Field::new(image.texture.clone())),
                draw_as: Field::new(image.draw_as),
                fill_center: Field::new(image.fill_center),
            },
            _ => return None,
        })
    }

    pub(super) fn observe(&mut self, kind: &Component) {
        match (self, kind) {
            (
                Self::Button {
                    interactable,
                    colors,
                },
                Component::UiButton(button),
            ) => {
                interactable.observe(&button.interactable);
                for (field, color) in colors.iter_mut().zip([
                    button.normal,
                    button.highlighted,
                    button.pressed,
                    button.disabled,
                ]) {
                    field.observe(&color);
                }
            }
            (Self::Canvas { sort, height }, Component::UiCanvas(canvas)) => {
                sort.observe(&canvas.sort_order);
                height.observe(canvas.reference_height);
            }
            (Self::Rect { anchors }, Component::UiRect(rect)) => {
                anchors.observe(&[rect.anchor_min, rect.anchor_max]);
            }
            (
                Self::Text {
                    content,
                    size,
                    color,
                    horizontal,
                    vertical,
                    wrap,
                },
                Component::UiText(text),
            ) => {
                content.observe(&text.text);
                size.observe(text.font_size);
                color.observe(&text.color);
                horizontal.observe(&text.align_x);
                vertical.observe(&text.align_y);
                wrap.observe(&text.wrap);
            }
            (
                Self::Image {
                    color,
                    fill,
                    direction,
                    texture,
                    draw_as,
                    fill_center,
                },
                Component::UiImage(image),
            ) => {
                color.observe(&image.color);
                fill.observe(image.fill);
                direction.observe(&image.fill_direction);
                texture.observe(&image.texture);
                draw_as.observe(&image.draw_as);
                fill_center.observe(&image.fill_center);
            }
            _ => {}
        }
    }

    pub(super) fn dirty(&self) -> bool {
        match self {
            Self::Button {
                interactable,
                colors,
            } => interactable.edit.is_some() || colors.iter().any(|field| field.edit.is_some()),
            Self::Canvas { sort, height } => sort.edit.is_some() || height.dirty(),
            Self::Rect { anchors } => anchors.edit.is_some(),
            Self::Text {
                content,
                size,
                color,
                horizontal,
                vertical,
                wrap,
            } => {
                content.edit.is_some()
                    || size.dirty()
                    || color.edit.is_some()
                    || horizontal.edit.is_some()
                    || vertical.edit.is_some()
                    || wrap.edit.is_some()
            }
            Self::Image {
                color,
                fill,
                direction,
                texture,
                draw_as,
                fill_center,
            } => {
                color.edit.is_some()
                    || fill.dirty()
                    || direction.edit.is_some()
                    || texture.edit.is_some()
                    || draw_as.edit.is_some()
                    || fill_center.edit.is_some()
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        assets: Option<&AssetStore>,
        edit: &mut TransformEdit,
    ) -> bool {
        match self {
            Self::Button {
                interactable,
                colors,
            } => {
                interactable.checkbox(ui, Text::UiInteractable.plain());
                for (label, color) in [
                    Text::UiNormalTint,
                    Text::UiHighlightedTint,
                    Text::UiPressedTint,
                    Text::UiDisabledTint,
                ]
                .into_iter()
                .zip(colors)
                {
                    show_color(ui, label, color);
                }
                false
            }
            Self::Canvas { sort, height } => {
                ui_kit::property_row(ui, Text::UiSortOrder.plain(), |ui| {
                    let before = sort.current().copied().unwrap_or_default();
                    let mut value = before;
                    component_field::number(
                        ui,
                        &mut value,
                        Text::UiSortOrder,
                        1.0,
                        i32::MIN..=i32::MAX,
                    );
                    if value != before {
                        sort.set(value);
                    }
                    if sort.current().is_none() {
                        ui.label(Text::ComponentMixed.plain());
                    }
                });
                number(ui, edit, Text::UiReferenceHeight, height, 1.0)
            }
            Self::Rect { anchors } => {
                let mut value = anchors.current().copied().unwrap_or([[-1.0; 2]; 2]);
                let before = value;
                anchor_grid(ui, &mut value);
                if before != value {
                    anchors.set(value);
                    component_field::note(ui, Text::UiAnchors);
                    return true;
                }
                false
            }
            Self::Text {
                content,
                size,
                color,
                horizontal,
                vertical,
                wrap,
            } => {
                let submit =
                    ui_kit::property_row_with_label(ui, Text::UiCaption.plain(), |ui, label| {
                        let mut text = content.current().cloned().unwrap_or_default();
                        let width = ui.available_width();
                        let response = component_field::text(ui, &mut text, |field| {
                            field
                                .desired_width(width)
                                .char_limit(rot_scene::game_ui::MAX_UI_TEXT_BYTES)
                                .hint_text(if content.current().is_none() {
                                    Text::ComponentMixed.plain()
                                } else {
                                    ""
                                })
                        })
                        .labelled_by(label);
                        if response.changed() {
                            content.set(text);
                            component_field::note(ui, Text::UiCaption);
                        }
                        response.changed()
                    });
                let size = number(ui, edit, Text::UiFontSize, size, 0.25);
                show_color(ui, Text::UiColor, color);
                horizontal.combo(
                    ui,
                    Text::UiHorizontalAlignment,
                    |value| {
                        match value {
                            UiAlignX::Left => Text::UiLeft,
                            UiAlignX::Center => Text::UiCenter,
                            UiAlignX::Right => Text::UiRight,
                            UiAlignX::Start => Text::UiLanguageStart,
                        }
                        .plain()
                        .to_owned()
                    },
                    [
                        UiAlignX::Left,
                        UiAlignX::Center,
                        UiAlignX::Right,
                        UiAlignX::Start,
                    ],
                );
                vertical.combo(
                    ui,
                    Text::UiVerticalAlignment,
                    |value| {
                        match value {
                            UiAlignY::Top => Text::UiTop,
                            UiAlignY::Center => Text::UiCenter,
                            UiAlignY::Bottom => Text::UiBottom,
                        }
                        .plain()
                        .to_owned()
                    },
                    [UiAlignY::Top, UiAlignY::Center, UiAlignY::Bottom],
                );
                wrap.checkbox(ui, Text::UiWrap.plain());
                submit || size
            }
            Self::Image {
                color,
                fill,
                direction,
                texture,
                draw_as,
                fill_center,
            } => {
                let mut chosen = texture.current().cloned().flatten();
                if texture_field(ui, &mut chosen, assets, texture.current().is_none()) {
                    texture.set(chosen);
                }
                show_color(ui, Text::UiColor, color);
                let submit = number(ui, edit, Text::UiFill, fill, 0.01);
                direction.combo(
                    ui,
                    Text::UiFillDirection,
                    |value| {
                        match value {
                            UiFillDirection::Left => Text::UiLeft,
                            UiFillDirection::Right => Text::UiRight,
                            UiFillDirection::Up => Text::UiUp,
                            UiFillDirection::Down => Text::UiDown,
                        }
                        .plain()
                        .to_owned()
                    },
                    [
                        UiFillDirection::Left,
                        UiFillDirection::Right,
                        UiFillDirection::Up,
                        UiFillDirection::Down,
                    ],
                );
                draw_as.combo_hint(
                    ui,
                    Text::UiDrawAs,
                    Text::UiDrawAsHint,
                    |value| {
                        match value {
                            UiImageDrawAs::Simple => Text::UiDrawSimple,
                            UiImageDrawAs::Sliced => Text::UiDrawSliced,
                        }
                        .plain()
                        .to_owned()
                    },
                    [UiImageDrawAs::Simple, UiImageDrawAs::Sliced],
                );
                if draw_as.current() == Some(&UiImageDrawAs::Sliced) {
                    fill_center.tick(ui, Text::UiFillCenter, Text::UiFillCenterHint);
                }
                submit
            }
        }
    }

    pub(super) fn write(&self, kind: &mut Component) -> Result<(), SceneError> {
        match (self, kind) {
            (
                Self::Button {
                    interactable,
                    colors,
                },
                Component::UiButton(button),
            ) => {
                interactable.write(&mut button.interactable);
                for (field, color) in colors.iter().zip([
                    &mut button.normal,
                    &mut button.highlighted,
                    &mut button.pressed,
                    &mut button.disabled,
                ]) {
                    field.write(color);
                }
            }
            (Self::Canvas { sort, height }, Component::UiCanvas(canvas)) => {
                sort.write(&mut canvas.sort_order);
                canvas.reference_height =
                    height.write(canvas.reference_height, Text::UiReferenceHeight)?;
            }
            (Self::Rect { anchors }, Component::UiRect(rect)) => {
                if let Some(value) = anchors.edit {
                    apply_preset(rect, value);
                }
            }
            (
                Self::Text {
                    content,
                    size,
                    color,
                    horizontal,
                    vertical,
                    wrap,
                },
                Component::UiText(text),
            ) => {
                content.write(&mut text.text);
                text.font_size = size.write(text.font_size, Text::UiFontSize)?;
                color.write(&mut text.color);
                horizontal.write(&mut text.align_x);
                vertical.write(&mut text.align_y);
                wrap.write(&mut text.wrap);
            }
            (
                Self::Image {
                    color,
                    fill,
                    direction,
                    texture,
                    draw_as,
                    fill_center,
                },
                Component::UiImage(image),
            ) => {
                color.write(&mut image.color);
                image.fill = fill.write(image.fill, Text::UiFill)?;
                direction.write(&mut image.fill_direction);
                texture.write(&mut image.texture);
                draw_as.write(&mut image.draw_as);
                fill_center.write(&mut image.fill_center);
            }
            _ => {}
        }
        Ok(())
    }
}

/// A row whose label scrubs the value. Returns whether it was typed in.
fn number(
    ui: &mut egui::Ui,
    edit: &mut TransformEdit,
    label: Text,
    value: &mut Number,
    step: f64,
) -> bool {
    let row = value.row(ui, label, label, step);
    let submit = row.submit;
    edit.merge(row);
    submit
}

fn show_color(ui: &mut egui::Ui, label: Text, value: &mut Field<[f32; 4]>) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let mut color = value.current().copied().unwrap_or([1.0; 4]);
        if ui
            .color_edit_button_rgba_unmultiplied(&mut color)
            .labelled_by(label_id)
            .changed()
        {
            value.set(color);
            component_field::note(ui, label);
        }
        if value.current().is_none() {
            ui.label(Text::ComponentMixed.plain());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::game_ui::UiImage;

    #[test]
    fn a_shared_fill_edit_preserves_each_image_color_and_texture() {
        let make_image = |asset: &str, color, fill| {
            Component::UiImage(UiImage {
                texture: Some(asset.into()),
                color,
                fill,
                ..Default::default()
            })
        };
        let mut first = make_image("first", [1.0, 0.0, 0.0, 1.0], 0.1);
        let mut second = make_image("second", [0.0, 1.0, 0.0, 1.0], 0.9);
        let mut fields = Fields::new(&first).unwrap();
        fields.observe(&second);
        let Fields::Image { fill, .. } = &mut fields else {
            unreachable!()
        };
        fill.text = "0.5".into();
        assert!(fields.dirty());
        fields.write(&mut first).unwrap();
        fields.write(&mut second).unwrap();
        assert_eq!(first, make_image("first", [1.0, 0.0, 0.0, 1.0], 0.5));
        assert_eq!(second, make_image("second", [0.0, 1.0, 0.0, 1.0], 0.5));
    }
}
