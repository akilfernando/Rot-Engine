//! Screen-space UI components and the immutable paint order shared by editor and player.
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy};
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const MAX_UI_TEXT_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiCanvas {
    pub sort_order: i32,
    pub reference_height: f32,
}

impl Default for UiCanvas {
    fn default() -> Self {
        Self {
            sort_order: 0,
            reference_height: 1080.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiRect {
    pub anchor_min: [f32; 2],
    pub anchor_max: [f32; 2],
    pub offset_min: [f32; 2],
    pub offset_max: [f32; 2],
}

impl Default for UiRect {
    fn default() -> Self {
        Self {
            anchor_min: [0.5; 2],
            anchor_max: [0.5; 2],
            offset_min: [-100.0, -30.0],
            offset_max: [100.0, 30.0],
        }
    }
}

impl UiRect {
    pub fn anchored(
        min: [f32; 2],
        max: [f32; 2],
        offset_min: [f32; 2],
        offset_max: [f32; 2],
    ) -> Self {
        Self {
            anchor_min: min,
            anchor_max: max,
            offset_min,
            offset_max,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAlignX {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAlignY {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiText {
    pub text: String,
    pub font_size: f32,
    pub color: [f32; 4],
    pub align_x: UiAlignX,
    pub align_y: UiAlignY,
    pub wrap: bool,
}

impl Default for UiText {
    fn default() -> Self {
        Self {
            text: "Text".into(),
            font_size: 24.0,
            color: [1.0; 4],
            align_x: UiAlignX::Center,
            align_y: UiAlignY::Center,
            wrap: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFillDirection {
    Left,
    #[default]
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiImage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    pub color: [f32; 4],
    pub fill: f32,
    pub fill_direction: UiFillDirection,
}

impl Default for UiImage {
    fn default() -> Self {
        Self {
            texture: None,
            color: [1.0; 4],
            fill: 1.0,
            fill_direction: UiFillDirection::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiButton {
    pub interactable: bool,
    pub normal: [f32; 4],
    pub highlighted: [f32; 4],
    pub pressed: [f32; 4],
    pub disabled: [f32; 4],
}

impl Default for UiButton {
    fn default() -> Self {
        Self {
            interactable: true,
            normal: [1.0; 4],
            highlighted: [245.0 / 255.0, 245.0 / 255.0, 245.0 / 255.0, 1.0],
            pressed: [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 1.0],
            disabled: [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 128.0 / 255.0],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiSession {
    pub paused: bool,
    pub menu_enabled: bool,
    pub focus: Option<(u64, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiEffect {
    pub start: bool,
    pub quit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiInput {
    Click(String),
    Menu,
    BindingChange,
    CancelCapture,
}

pub fn valid_color(color: [f32; 4]) -> bool {
    color.iter().all(|v| (0.0..=1.0).contains(v))
}

pub fn valid_text(text: &str) -> bool {
    text.len() <= MAX_UI_TEXT_BYTES && !text.contains('\0')
}

pub(crate) fn validate_ui(
    components: &[crate::component_scene::ComponentInstance],
    root: bool,
) -> Result<(), SceneError> {
    let mut kinds = [0usize; 5];
    for item in components {
        let (kind, valid) = match &item.kind {
            Component::UiCanvas(value) => {
                (0, root && (1.0..=16384.0).contains(&value.reference_height))
            }
            Component::UiRect(value) => (
                1,
                (0..2).all(|axis| {
                    (0.0..=value.anchor_max[axis]).contains(&value.anchor_min[axis])
                        && (0.0..=1.0).contains(&value.anchor_max[axis])
                }) && value
                    .offset_min
                    .iter()
                    .chain(&value.offset_max)
                    .all(|v| (-1e6..=1e6).contains(v)),
            ),
            Component::UiText(value) => (
                2,
                valid_text(&value.text)
                    && valid_color(value.color)
                    && (1.0..=1024.0).contains(&value.font_size),
            ),
            Component::UiImage(value) => {
                if let Some(id) = &value.texture {
                    validate_id(id)?;
                }
                (
                    3,
                    valid_color(value.color) && (0.0..=1.0).contains(&value.fill),
                )
            }
            Component::UiButton(value) => (
                4,
                [
                    value.normal,
                    value.highlighted,
                    value.pressed,
                    value.disabled,
                ]
                .into_iter()
                .all(valid_color),
            ),
            _ => continue,
        };
        if !valid {
            return Err(SceneError::Invalid(format!("Invalid UI fields on {}. Canvas needs a root object, and UI dimensions and colors must be in range.", item.id)));
        }
        kinds[kind] += 1;
    }
    if kinds[4] > 0 && kinds[1] == 0 {
        return Err(SceneError::Invalid(
            "A Button requires a Rect Transform on the same object.".into(),
        ));
    }
    if kinds.into_iter().any(|count| count > 1) {
        return Err(SceneError::Invalid(
            "An object accepts one of each UI component.".into(),
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiOverride {
    pub text: Option<Arc<str>>,
    pub color: Option<[f32; 4]>,
    pub fill: Option<f32>,
    pub interactable: Option<bool>,
}

#[derive(Clone, Debug)]
pub enum UiElement {
    Text { id: String, value: UiText },
    Image { id: String, value: UiImage },
}

#[derive(Clone, Debug)]
pub struct ButtonEntry {
    pub id: String,
    pub owner: String,
    pub style: UiButton,
}

#[derive(Clone, Debug)]
pub struct UiRow {
    pub parent: Option<usize>,
    pub rect: Option<UiRect>,
    pub elements: Vec<UiElement>,
    pub button: Option<ButtonEntry>,
}

#[derive(Clone, Debug)]
pub struct UiLayer {
    pub canvas: String,
    pub order: usize,
    pub reference_height: f32,
    pub rows: Vec<UiRow>,
}

#[derive(Clone, Debug)]
pub struct UiDrawPlan {
    pub layers: Vec<UiLayer>,
    pub has_buttons: bool,
}

impl UiDrawPlan {
    pub(crate) fn new(scene: &ComponentScene, hierarchy: &ObjectHierarchy) -> Option<Arc<Self>> {
        let mut roots: Vec<_> = scene
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| {
                if !object.enabled || object.parent.is_some() {
                    return None;
                }
                object
                    .components
                    .iter()
                    .find_map(|component| match &component.kind {
                        Component::UiCanvas(value) if component.enabled => Some((index, value)),
                        _ => None,
                    })
            })
            .collect();
        if roots.is_empty() {
            return None;
        }
        roots.sort_by_key(|(root, canvas)| (canvas.sort_order, *root));
        let mut children = vec![Vec::new(); scene.objects.len()];
        for (index, parent) in hierarchy.parents.iter().enumerate() {
            if let Some(parent) = parent {
                children[*parent].push(index);
            }
        }
        let mut layers = Vec::new();
        let mut has_buttons = false;
        for (index, canvas) in roots {
            let mut rows = Vec::new();
            let mut pending: Vec<_> = children[index]
                .iter()
                .rev()
                .map(|&child| (child, None))
                .collect();
            while let Some((child, parent)) = pending.pop() {
                let object = &scene.objects[child];
                if !object.enabled {
                    continue;
                }
                let mut rect = None;
                let mut elements = Vec::new();
                let mut button = None;
                for component in object
                    .components
                    .iter()
                    .filter(|component| component.enabled)
                {
                    match &component.kind {
                        Component::UiRect(value) => rect = Some(value.clone()),
                        Component::UiText(value) => elements.push(UiElement::Text {
                            id: component.id.clone(),
                            value: value.clone(),
                        }),
                        Component::UiImage(value) => elements.push(UiElement::Image {
                            id: component.id.clone(),
                            value: value.clone(),
                        }),
                        Component::UiButton(style) => {
                            button = Some(ButtonEntry {
                                id: component.id.clone(),
                                owner: object.id.clone(),
                                style: style.clone(),
                            });
                        }
                        _ => {}
                    }
                }
                let next_parent = if let Some(rect) = rect {
                    has_buttons |= button.is_some();
                    let row = rows.len();
                    rows.push(UiRow {
                        parent,
                        rect: Some(rect),
                        elements,
                        button,
                    });
                    Some(row)
                } else {
                    parent
                };
                pending.extend(
                    children[child]
                        .iter()
                        .rev()
                        .map(|&index| (index, next_parent)),
                );
            }
            if !rows.is_empty() {
                layers.push(UiLayer {
                    canvas: scene.objects[index].id.clone(),
                    order: index,
                    reference_height: canvas.reference_height,
                    rows,
                });
            }
        }
        (!layers.is_empty()).then(|| {
            Arc::new(Self {
                layers,
                has_buttons,
            })
        })
    }
}

#[derive(Clone, Debug)]
pub struct UiFrame {
    pub plan: Arc<UiDrawPlan>,
    pub overrides: Arc<BTreeMap<String, UiOverride>>,
}

impl UiFrame {
    pub fn interactable(&self, button: &ButtonEntry) -> bool {
        self.overrides
            .get(&button.id)
            .and_then(|change| change.interactable)
            .unwrap_or(button.style.interactable)
    }

    pub fn has_buttons(&self) -> bool {
        self.plan.has_buttons
    }

    pub fn button(&self, owner: &str) -> Option<&ButtonEntry> {
        self.plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .filter_map(|row| row.button.as_ref())
            .find(|button| button.owner == owner && self.interactable(button))
    }
}
