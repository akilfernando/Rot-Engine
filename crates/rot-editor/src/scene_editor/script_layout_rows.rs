//! A script's `layout` in the Inspector: headings that fold, notes and
//! labels, read-only properties and properties side by side. Each property
//! is drawn by the caller, so it edits and undoes as it does on its own.
use std::collections::BTreeMap;

use eframe::egui;
use rot_behavior::{LayoutItem, LayoutRow, PropertyLayout, ScriptProperties};
use rot_scene::PropertyValue;

/// Draws one property row.
pub(super) type DrawField<'a> =
    dyn FnMut(&mut egui::Ui, usize, &LayoutRow, &mut BTreeMap<String, PropertyValue>) + 'a;

/// Draw the layout's items in order. A heading owns the items up to the
/// next heading and is drawn while its own condition holds.
pub(super) fn show(
    ui: &mut egui::Ui,
    component: &str,
    declared: &ScriptProperties,
    layout: &PropertyLayout,
    properties: &mut BTreeMap<String, PropertyValue>,
    field: &mut DrawField<'_>,
) {
    let items = layout.items();
    let mut items = items.as_slice();
    while let Some(first) = items.first() {
        let Some(group) = first.group() else {
            item(ui, declared, first, properties, field);
            items = &items[1..];
            continue;
        };
        let owned = items
            .iter()
            .take_while(|item| item.group() == Some(group))
            .count();
        let (members, rest) = items.split_at(owned);
        items = rest;
        if !declared.group_shown(group, properties) {
            continue;
        }
        let heading = &layout.groups[group];
        egui::CollapsingHeader::new(egui::RichText::new(&heading.heading).strong())
            .id_salt(("script-layout-group", component, &heading.heading))
            .default_open(heading.open)
            .show(ui, |ui| {
                for member in members {
                    item(ui, declared, member, properties, field);
                }
            });
    }
}

fn item(
    ui: &mut egui::Ui,
    declared: &ScriptProperties,
    item: &LayoutItem<'_>,
    properties: &mut BTreeMap<String, PropertyValue>,
    field: &mut DrawField<'_>,
) {
    match item {
        LayoutItem::Text(text) => {
            if !declared.text_shown(text, properties) {
                return;
            }
            // Plain text, never markup: a label is one line, a note wraps.
            if text.note {
                ui.add(egui::Label::new(egui::RichText::new(&text.text).weak()).wrap());
            } else {
                ui.add(egui::Label::new(&text.text).truncate())
                    .on_hover_text(&text.text);
            }
        }
        LayoutItem::Fields(rows) => {
            let Some(first) = rows.first() else {
                return;
            };
            if !declared.shown(first, properties) {
                return;
            }
            if rows.len() == 1 {
                field(ui, first.field, first, properties);
                return;
            }
            // Side by side: each property keeps its own label and control
            // and is edited, and undone, on its own.
            ui.columns(rows.len(), |columns| {
                for (column, row) in columns.iter_mut().zip(rows) {
                    column.push_id(("script-layout-line", row.field), |ui| {
                        ui.spacing_mut().interact_size.x = 40.0;
                        field(ui, row.field, row, properties);
                    });
                }
            });
        }
    }
}
