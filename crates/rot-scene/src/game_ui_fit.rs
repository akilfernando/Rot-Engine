//! Texts that size their Rect Transform. The plan is built here, without
//! fonts: whoever draws measures each fitted Text and hands back plain
//! numbers, and [`UiFrame::fit`] places the rows by them, Layout Groups
//! included. Nothing fitted is game state: scripts read the authored size.
use super::{UiDrawPlan, UiElement, UiFrame, UiLayout, UiRect, UiRow, UiText};
use crate::component_scene::{Component, ComponentScene};
use std::sync::Arc;

/// What a plan needs to place fitted rows again: each row's Layout Group,
/// for the layers that hold a fitted Text.
#[derive(Clone, Debug, PartialEq)]
pub struct UiFitPlan {
    /// Per layer of the draw plan, per row: its Layout Group. Empty for a
    /// layer without a fitted Text.
    layers: Vec<Vec<Option<UiLayout>>>,
}

/// One fitted Text to measure.
#[derive(Clone, Copy, Debug)]
pub struct UiMeasure<'a> {
    /// The Text component's ID.
    pub id: &'a str,
    pub style: &'a UiText,
    /// What it shows now.
    pub text: &'a str,
    /// Whether it reads tags now.
    pub rich: bool,
    /// The width it wraps at, in reference units; none for one line.
    pub wrap: Option<f32>,
    /// Points per reference unit on the Canvas it is drawn on.
    pub scale: f32,
}

/// Where fitted rows go, as found by [`UiFrame::fit`]. Equal results place
/// every row the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiFitted {
    /// Layer, row and its new rectangle, for each row that moved or grew.
    rects: Vec<(usize, usize, UiRect)>,
    /// Layer, row and how long its children now run, for scrolling groups.
    content: Vec<(usize, usize, f32)>,
    /// Rect Transforms whose script position and size are part of their
    /// fitted rectangle already.
    baked: Vec<String>,
}

fn fitted_text(row: &UiRow) -> Option<(&str, &UiText)> {
    row.elements.iter().find_map(|element| match element {
        UiElement::Text { id, value } if value.fits() => Some((id.as_str(), value)),
        _ => None,
    })
}

/// Left, bottom, right, top in reference units, Y up.
type Bounds = [f32; 4];

fn resolve(parent: Bounds, rect: &UiRect) -> Bounds {
    let width = parent[2] - parent[0];
    let height = parent[3] - parent[1];
    [
        parent[0] + width * rect.anchor_min[0] + rect.offset_min[0],
        parent[1] + height * rect.anchor_min[1] + rect.offset_min[1],
        parent[0] + width * rect.anchor_max[0] + rect.offset_max[0],
        parent[1] + height * rect.anchor_max[1] + rect.offset_max[1],
    ]
}

/// A free rectangle of this size, which a Layout Group places by its size.
fn sized(size: [f32; 2]) -> UiRect {
    UiRect::anchored(
        [0.5; 2],
        [0.5; 2],
        [-size[0] * 0.5, -size[1] * 0.5],
        [size[0] * 0.5, size[1] * 0.5],
    )
}

impl UiFitPlan {
    /// Present when an enabled Text in a drawn Canvas fits its rectangle.
    pub(crate) fn new(scene: &ComponentScene, plan: &UiDrawPlan) -> Option<Arc<Self>> {
        let fits = |rows: &[UiRow]| rows.iter().any(|row| fitted_text(row).is_some());
        if !plan.layers.iter().any(|layer| fits(&layer.rows)) {
            return None;
        }
        let layers = plan
            .layers
            .iter()
            .map(|layer| {
                if !fits(&layer.rows) {
                    return Vec::new();
                }
                layer
                    .rows
                    .iter()
                    .map(|row| {
                        scene.objects[row.owner_index]
                            .components
                            .iter()
                            .filter(|component| component.enabled)
                            .find_map(|component| match &component.kind {
                                Component::UiLayout(group) => Some(group.clone()),
                                _ => None,
                            })
                    })
                    .collect()
            })
            .collect();
        Some(Arc::new(Self { layers }))
    }
}

impl UiFrame {
    /// Measure each fitted Text with `measure` and place every row by the
    /// sizes, on a Game content `screen` points wide and high. A fitted axis
    /// takes the measured text plus its padding; a Layout Group places its
    /// children by their new sizes; a parent takes a `fit_parent` child's
    /// size. `measure` returns the text's width and height in reference
    /// units, without padding.
    pub fn fit(
        &self,
        plan: &UiFitPlan,
        screen: [f32; 2],
        measure: &mut dyn FnMut(UiMeasure<'_>) -> [f32; 2],
    ) -> UiFitted {
        let mut fitted = UiFitted::default();
        for (index, (layer, layouts)) in self.plan.layers.iter().zip(&plan.layers).enumerate() {
            if layouts.len() != layer.rows.len() || screen[1] <= 0.0 {
                continue;
            }
            let scale = screen[1] / layer.reference_height;
            let canvas = [0.0, 0.0, screen[0] / scale, layer.reference_height];
            let rows = &layer.rows;
            // The first fitted child asking for it sizes a parent without a
            // Layout Group.
            let mut parent_child = vec![None; rows.len()];
            for (row_index, row) in rows.iter().enumerate() {
                if let Some(parent) = row
                    .parent
                    .filter(|&parent| layouts[parent].is_none() && parent_child[parent].is_none())
                {
                    if fitted_text(row).is_some_and(|(_, text)| text.fit_parent) {
                        parent_child[parent] = Some(row_index);
                    }
                }
            }
            let mut bounds: Vec<Bounds> = Vec::with_capacity(rows.len());
            let mut offsets = vec![0.0f32; rows.len()];
            let mut targets: Vec<Option<[Option<f32>; 2]>> = vec![None; rows.len()];
            for (row_index, row) in rows.iter().enumerate() {
                let parent_bounds = row.parent.map_or(canvas, |parent| bounds[parent]);
                let group = row
                    .parent
                    .filter(|_| row.layout_controlled)
                    .and_then(|parent| Some((parent, layouts[parent].as_ref()?)));
                let current = if group.is_some() {
                    row.rect.clone()
                } else {
                    self.row_rect(row).map(std::borrow::Cow::into_owned)
                };
                let Some(current) = current else {
                    bounds.push(parent_bounds);
                    continue;
                };
                let own_size = current.size();
                // A Layout Group places a mirrored row as authored first.
                let placed = |rect: UiRect| {
                    if row.mirrored {
                        rect.mirrored()
                    } else {
                        rect
                    }
                };
                let tentative = match group {
                    Some((parent, group)) => {
                        placed(group.place(offsets[parent], &sized(own_size)).0)
                    }
                    None => current.clone(),
                };
                let width = {
                    let at = resolve(parent_bounds, &tentative);
                    at[2] - at[0]
                };
                let mut measure_text = |id: &str, text: &UiText, width: f32| {
                    let wrap = (!text.fit_width && text.wrap)
                        .then(|| (width - 2.0 * text.fit_padding[0]).max(0.0));
                    let shown = self.text(id, text);
                    let size = measure(UiMeasure {
                        id,
                        style: text,
                        text: &shown,
                        rich: self.rich_text(id, text),
                        wrap,
                        scale,
                    });
                    [
                        text.fit_width.then(|| size[0] + 2.0 * text.fit_padding[0]),
                        text.fit_height.then(|| size[1] + 2.0 * text.fit_padding[1]),
                    ]
                };
                let target = match fitted_text(row) {
                    Some((id, text)) => {
                        Some(targets[row_index].unwrap_or_else(|| measure_text(id, text, width)))
                    }
                    None => parent_child[row_index].and_then(|child| {
                        let (id, text) = fitted_text(&rows[child])?;
                        let target = measure_text(id, text, width);
                        // The child fills the size it gave, measured once.
                        targets[child] = Some(target);
                        Some(target)
                    }),
                };
                let rect = match (group, target) {
                    (Some((parent, group)), _) => {
                        let mut size = own_size;
                        for (axis, value) in target.into_iter().flatten().enumerate() {
                            if let Some(value) = value {
                                size[axis] = value;
                            }
                        }
                        let (rect, next) = group.place(offsets[parent], &sized(size));
                        offsets[parent] = next;
                        let mut rect = placed(rect);
                        rect.clip_children = current.clip_children;
                        rect
                    }
                    (None, Some(target)) => {
                        let span = [
                            parent_bounds[2] - parent_bounds[0],
                            parent_bounds[3] - parent_bounds[1],
                        ];
                        let mut size = own_size;
                        for axis in 0..2 {
                            if let Some(value) = target[axis] {
                                size[axis] = value
                                    - span[axis]
                                        * (current.anchor_max[axis] - current.anchor_min[axis]);
                            }
                        }
                        current.placed(current.position(), size)
                    }
                    (None, None) => current,
                };
                bounds.push(resolve(parent_bounds, &rect));
                // A fitted size wins over a script's: the script's position
                // and size are in the rectangle already.
                let baked = group.is_none()
                    && target.is_some()
                    && self
                        .overrides
                        .get(&row.rect_id)
                        .is_some_and(|change| change.anchored.is_some() || change.size.is_some());
                if baked {
                    fitted.baked.push(row.rect_id.clone());
                }
                let moves = group.is_some() || target.is_some();
                if baked || moves && row.rect.as_ref() != Some(&rect) {
                    fitted.rects.push((index, row_index, rect));
                }
            }
            for (row_index, row) in rows.iter().enumerate() {
                if let (Some(scroll), Some(group)) = (&row.scroll, &layouts[row_index]) {
                    let content = group.content_length(offsets[row_index]);
                    if content != scroll.content {
                        fitted.content.push((index, row_index, content));
                    }
                }
            }
        }
        fitted
    }

    /// This frame with its rows placed as `fitted` says, on `plan`, the
    /// result of [`UiDrawPlan::fitted`] for the same result.
    pub fn with_fitted(&self, fitted: &UiFitted, plan: Arc<UiDrawPlan>) -> Self {
        let mut overrides = Arc::clone(&self.overrides);
        for id in &fitted.baked {
            if let Some(change) = Arc::make_mut(&mut overrides).get_mut(id) {
                change.anchored = None;
                change.size = None;
            }
        }
        Self {
            plan,
            overrides,
            strings: Arc::clone(&self.strings),
            language: Arc::clone(&self.language),
            prompts: Arc::clone(&self.prompts),
            direction: self.direction.clone(),
        }
    }
}

impl UiFitted {
    /// Whether every row stays where the plan put it.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.content.is_empty() && self.baked.is_empty()
    }
}

impl UiDrawPlan {
    /// This plan with its rows placed as `fitted` says.
    pub fn fitted(&self, fitted: &UiFitted) -> Self {
        let mut plan = self.clone();
        for (layer, row, rect) in &fitted.rects {
            plan.layers[*layer].rows[*row].rect = Some(rect.clone());
        }
        for (layer, row, content) in &fitted.content {
            if let Some(scroll) = &mut plan.layers[*layer].rows[*row].scroll {
                scroll.content = *content;
            }
        }
        plan
    }
}

#[cfg(test)]
#[path = "game_ui_fit_tests.rs"]
mod tests;
