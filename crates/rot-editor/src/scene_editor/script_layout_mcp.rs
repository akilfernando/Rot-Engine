//! What a script's layout adds to its MCP property rows. Keys appear only
//! when the layout declares them, so rows without a layout are unchanged.

use std::collections::BTreeMap;

use rot_behavior::{LayoutRow, ScriptProperties};
use rot_scene::PropertyValue;
use serde_json::{json, Value};

/// Add `group`, `tooltip`, `show_if`, `shown` and `read_only` to one
/// property row.
/// `show_if` is the row's own condition or its group's; `shown` says
/// whether the Inspector draws the row for these saved values. A hidden
/// field can still be set.
pub(super) fn describe(
    row: &mut Value,
    declared: &ScriptProperties,
    layout_row: &LayoutRow,
    saved: &BTreeMap<String, PropertyValue>,
) {
    if let (Some(group), Some(layout)) = (layout_row.group, declared.layout.as_ref()) {
        row["group"] = json!(layout.groups[group].heading);
    }
    if let Some(tip) = &layout_row.tip {
        row["tooltip"] = json!(tip);
    }
    if let Some(show_if) = declared.condition(layout_row) {
        row["show_if"] = json!({"property": show_if.property, "value": show_if.value});
        row["shown"] = json!(declared.shown(layout_row, saved));
    }
    // The Inspector does not edit it; MCP and scripts still can.
    if declared.read_only(layout_row.field) {
        row["read_only"] = json!(true);
    }
}
