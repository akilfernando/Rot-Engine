//! The optional `layout` list beside a script's `properties`: headings that
//! own the rows after them, a tip per property and a condition that shows a
//! row or a group only while another property has one value. Rows can also
//! be a line of text (`note` or `label`), a property shown read-only, or two
//! or three properties side by side (`row`). It shapes the Inspector only;
//! Play never reads it.

use std::collections::BTreeMap;

use mlua::{Table, Value};
use rot_scene::PropertyValue;

use super::{fitted_property, PropertyHints};

/// Most characters in a group heading.
pub const MAX_LAYOUT_HEADING_CHARS: usize = 40;
/// Most bytes in a property's tip.
pub const MAX_LAYOUT_TIP_BYTES: usize = 256;
/// Most bytes in a note or a label.
pub const MAX_LAYOUT_TEXT_BYTES: usize = 256;
/// Most properties side by side in one `row`.
pub const MAX_LAYOUT_LINE: usize = 3;
/// Most rows in a layout: every property and as many headings.
pub const MAX_LAYOUT_ROWS: usize = 2 * rot_scene::MAX_PROPERTIES;

/// `show_if = { mode = "fly" }`: shown while `property` reads `value`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowIf {
    pub property: String,
    pub value: PropertyValue,
}

/// `{ group = "Flying", open = false, show_if = { ... } }`.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutGroup {
    pub heading: String,
    /// Whether the heading starts open; folding it later is not saved.
    pub open: bool,
    pub show_if: Option<ShowIf>,
}

/// One declared property in the order the Inspector draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutRow {
    /// Index into [`super::ScriptProperties::fields`].
    pub field: usize,
    /// Index into [`PropertyLayout::groups`].
    pub group: Option<usize>,
    pub tip: Option<String>,
    pub show_if: Option<ShowIf>,
}

/// `{ note = "..." }`, a wrapped line of weak text, or `{ label = "..." }`,
/// a plain line, drawn before the property row at index `before`.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutText {
    pub text: String,
    /// A note; otherwise a label.
    pub note: bool,
    /// Index into [`PropertyLayout::groups`].
    pub group: Option<usize>,
    pub show_if: Option<ShowIf>,
    /// Index into [`PropertyLayout::rows`] of the row it comes before; the
    /// number of listed rows when it comes after them.
    pub before: usize,
}

/// Every declared property once, listed rows first in list order, then the
/// rest in declaration order outside any group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropertyLayout {
    pub groups: Vec<LayoutGroup>,
    pub rows: Vec<LayoutRow>,
    /// Notes and labels, in list order.
    pub texts: Vec<LayoutText>,
    /// Fields listed with `read_only = true`, by index into the fields.
    pub read_only: Vec<usize>,
    /// `{ row = { "a", "b" } }`: fields drawn side by side, in order. Their
    /// rows are next to each other in `rows`.
    pub lines: Vec<Vec<usize>>,
}

/// One thing the Inspector draws for a layout, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutItem<'a> {
    Text(&'a LayoutText),
    /// One property, or two or three side by side.
    Fields(Vec<&'a LayoutRow>),
}

impl LayoutItem<'_> {
    /// The group the item belongs to.
    pub fn group(&self) -> Option<usize> {
        match self {
            Self::Text(text) => text.group,
            Self::Fields(rows) => rows.first().and_then(|row| row.group),
        }
    }
}

impl PropertyLayout {
    /// The condition that applies to a row: its own or its group's. A
    /// layout never has both.
    pub fn condition<'a>(&'a self, row: &'a LayoutRow) -> Option<&'a ShowIf> {
        row.show_if.as_ref().or_else(|| {
            row.group
                .and_then(|group| self.groups[group].show_if.as_ref())
        })
    }

    /// The condition that applies to a note or a label: its own or its
    /// group's.
    pub fn text_condition<'a>(&'a self, text: &'a LayoutText) -> Option<&'a ShowIf> {
        text.show_if.as_ref().or_else(|| {
            text.group
                .and_then(|group| self.groups[group].show_if.as_ref())
        })
    }

    /// Whether a field is shown but not editable.
    pub fn read_only(&self, field: usize) -> bool {
        self.read_only.contains(&field)
    }

    /// The rows, notes and labels in drawing order, with side-by-side
    /// fields as one item.
    pub fn items(&self) -> Vec<LayoutItem<'_>> {
        let mut items = Vec::with_capacity(self.rows.len() + self.texts.len());
        let mut texts = self.texts.iter().peekable();
        let mut index = 0;
        loop {
            while let Some(text) = texts.next_if(|text| text.before <= index) {
                items.push(LayoutItem::Text(text));
            }
            let Some(row) = self.rows.get(index) else {
                break;
            };
            let count = self
                .lines
                .iter()
                .find(|line| line.first() == Some(&row.field))
                .map_or(1, Vec::len);
            let end = (index + count).min(self.rows.len());
            items.push(LayoutItem::Fields(self.rows[index..end].iter().collect()));
            index = end;
        }
        items
    }
}

impl ShowIf {
    /// Whether the controlling property, as the script would read it from
    /// these saved values, has the value.
    pub fn holds(
        &self,
        fields: &[(String, PropertyValue)],
        hints: &PropertyHints,
        saved: &BTreeMap<String, PropertyValue>,
    ) -> bool {
        let Some((_, default)) = fields.iter().find(|(name, _)| *name == self.property) else {
            return true;
        };
        let read = fitted_property(
            saved.get(&self.property),
            default,
            hints.get(&self.property),
        );
        read.as_deref().unwrap_or(default) == &self.value
    }
}

const LAYOUT_FORM: &str =
    "rows are \"name\", { \"name\", tip = \"...\" } or { group = \"Heading\", open = false }";
const TEXT_FORM: &str = "a note is written { note = \"...\" } and a label { label = \"...\" }";
const LINE_FORM: &str = "a row is written { row = { \"width\", \"height\" } }";

/// Read `module.layout` against the declared fields. `Ok(None)` when there
/// is none; `Err` is one line naming the row and the problem.
pub(super) fn layout(
    module: &Table,
    fields: &[(String, PropertyValue)],
    hints: &PropertyHints,
) -> Result<Option<PropertyLayout>, String> {
    let value = module
        .raw_get::<Value>("layout")
        .map_err(|error| format!("layout {error}"))?;
    let list = match value {
        Value::Nil => return Ok(None),
        Value::Table(list) => list,
        _ => return Err(format!("layout needs a list; {LAYOUT_FORM}")),
    };
    let length = list.raw_len();
    if list.pairs::<Value, Value>().count() != length {
        return Err(format!("layout needs a list; {LAYOUT_FORM}"));
    }
    if length > MAX_LAYOUT_ROWS {
        return Err(format!("layout has more than {MAX_LAYOUT_ROWS} rows"));
    }
    let mut parser = Parser {
        fields,
        hints,
        layout: PropertyLayout::default(),
        group_rows: Vec::new(),
        index: 0,
    };
    for index in 1..=length {
        parser.index = index;
        let value = list
            .raw_get::<Value>(index)
            .map_err(|error| format!("layout row {index} {error}"))?;
        parser
            .row(value)
            .map_err(|problem| format!("layout row {index} {problem}"))?;
    }
    let Parser {
        mut layout,
        group_rows,
        ..
    } = parser;
    // A group must not hide the property that brings it back.
    for (index, (group, row)) in layout.groups.iter().zip(&group_rows).enumerate() {
        if let Some(show_if) = &group.show_if {
            let owned = layout
                .rows
                .iter()
                .any(|row| row.group == Some(index) && fields[row.field].0 == show_if.property);
            if owned {
                return Err(format!(
                    "layout row {row} hides its own show_if property {:?}",
                    show_if.property
                ));
            }
        }
    }
    for (index, _) in fields.iter().enumerate() {
        if !layout.rows.iter().any(|row| row.field == index) {
            layout.rows.push(LayoutRow {
                field: index,
                group: None,
                tip: None,
                show_if: None,
            });
        }
    }
    Ok(Some(layout))
}

struct Parser<'a> {
    fields: &'a [(String, PropertyValue)],
    hints: &'a PropertyHints,
    layout: PropertyLayout,
    /// The layout row number of each group, for errors found later.
    group_rows: Vec<usize>,
    /// The 1-based number of the row being read.
    index: usize,
}

impl Parser<'_> {
    fn row(&mut self, value: Value) -> Result<(), String> {
        let table = match value {
            Value::String(name) => {
                let name = name.to_string_lossy();
                return self.property(&name, None, None, false);
            }
            Value::Table(table) => table,
            _ => return Err(format!("needs a property name or a table; {LAYOUT_FORM}")),
        };
        let mut keys = Vec::new();
        let mut positional = 0;
        for pair in table.pairs::<Value, Value>() {
            match pair.map_err(|error| error.to_string())?.0 {
                Value::String(key) => keys.push(key.to_string_lossy()),
                _ => positional += 1,
            }
        }
        let get = |key: &str| {
            table
                .raw_get::<Value>(key)
                .map_err(|error| error.to_string())
        };
        if keys.iter().any(|key| key == "group") {
            if positional > 0 {
                return Err("has a list entry beside group".into());
            }
            if let Some(key) = keys
                .iter()
                .find(|key| !matches!(key.as_str(), "group" | "open" | "show_if"))
            {
                return Err(format!("has an unknown key {key:?} for a group"));
            }
            let heading = match get("group")? {
                Value::String(heading) => heading.to_string_lossy().trim().to_owned(),
                _ => String::new(),
            };
            if heading.is_empty()
                || heading.chars().count() > MAX_LAYOUT_HEADING_CHARS
                || heading.chars().any(char::is_control)
            {
                return Err(format!(
                    "needs a heading of 1 to {MAX_LAYOUT_HEADING_CHARS} characters without control characters"
                ));
            }
            if self
                .layout
                .groups
                .iter()
                .any(|group| group.heading == heading)
            {
                return Err(format!("repeats the heading {heading:?}"));
            }
            let open = match get("open")? {
                Value::Nil => true,
                Value::Boolean(open) => open,
                _ => return Err("needs true or false for open".into()),
            };
            let show_if = self.show_if(get("show_if")?)?;
            self.layout.groups.push(LayoutGroup {
                heading,
                open,
                show_if,
            });
            self.group_rows.push(self.index);
            return Ok(());
        }
        if positional == 0 && keys.iter().any(|key| key == "note" || key == "label") {
            return self.text(&keys, get);
        }
        if keys.iter().any(|key| key == "row") {
            if positional > 0 {
                return Err("has a list entry beside row".into());
            }
            if let Some(key) = keys
                .iter()
                .find(|key| !matches!(key.as_str(), "row" | "show_if"))
            {
                return Err(format!("has an unknown key {key:?} for a row; {LINE_FORM}"));
            }
            let show_if = self.show_if(get("show_if")?)?;
            return self.line(get("row")?, show_if);
        }
        let (name, tip, read_only) = self.property_table(&table, &keys, positional, true)?;
        let show_if = self.show_if(get("show_if")?)?;
        self.property(&name, tip, show_if, read_only)
    }

    /// `{ "name", tip = "...", read_only = true }`: the name, the tip and
    /// whether it is read-only. `show_if` is read by the caller when
    /// `allow_show_if` is set, and refused otherwise.
    fn property_table(
        &self,
        table: &Table,
        keys: &[String],
        positional: usize,
        allow_show_if: bool,
    ) -> Result<(String, Option<String>, bool), String> {
        let get = |key: &str| {
            table
                .raw_get::<Value>(key)
                .map_err(|error| error.to_string())
        };
        if let Some(key) = keys.iter().find(|key| {
            !matches!(key.as_str(), "tip" | "read_only")
                && !(allow_show_if && key.as_str() == "show_if")
        }) {
            return Err(format!("has an unknown key {key:?}; {LAYOUT_FORM}"));
        }
        let name = match table
            .raw_get::<Value>(1)
            .map_err(|error| error.to_string())?
        {
            Value::String(name) if positional == 1 => name.to_string_lossy(),
            _ => return Err(format!("needs one property name first; {LAYOUT_FORM}")),
        };
        let read_only = match get("read_only")? {
            Value::Nil => false,
            Value::Boolean(read_only) => read_only,
            _ => return Err("needs true or false for read_only".into()),
        };
        let tip = match get("tip")? {
            Value::Nil => None,
            Value::String(tip) => {
                let tip = tip.to_string_lossy();
                if tip.is_empty()
                    || tip.len() > MAX_LAYOUT_TIP_BYTES
                    || tip.chars().any(char::is_control)
                {
                    return Err(format!(
                        "needs a tip of 1 to {MAX_LAYOUT_TIP_BYTES} bytes without control characters"
                    ));
                }
                Some(tip)
            }
            _ => return Err("needs a text for tip".into()),
        };
        Ok((name, tip, read_only))
    }

    /// `{ note = "..." }` or `{ label = "..." }`, with an optional `show_if`.
    fn text(
        &mut self,
        keys: &[String],
        get: impl Fn(&str) -> Result<Value, String>,
    ) -> Result<(), String> {
        if keys.iter().any(|key| key == "note") && keys.iter().any(|key| key == "label") {
            return Err(format!("has both note and label; {TEXT_FORM}"));
        }
        let note = keys.iter().any(|key| key == "note");
        let kind = if note { "note" } else { "label" };
        if let Some(key) = keys
            .iter()
            .find(|key| !matches!(key.as_str(), "note" | "label" | "show_if"))
        {
            return Err(format!("has an unknown key {key:?} for a {kind}"));
        }
        let text = match get(kind)? {
            Value::String(text) => text.to_string_lossy(),
            _ => String::new(),
        };
        if text.trim().is_empty()
            || text.len() > MAX_LAYOUT_TEXT_BYTES
            || text.chars().any(char::is_control)
        {
            return Err(format!(
                "needs a {kind} of 1 to {MAX_LAYOUT_TEXT_BYTES} bytes without control characters"
            ));
        }
        let show_if = self.show_if(get("show_if")?)?;
        let group = self.layout.groups.len().checked_sub(1);
        if show_if.is_some()
            && group.is_some_and(|group| self.layout.groups[group].show_if.is_some())
        {
            return Err(format!(
                "gives a {kind} a show_if inside a group that has one"
            ));
        }
        self.layout.texts.push(LayoutText {
            text,
            note,
            group,
            show_if,
            before: self.layout.rows.len(),
        });
        Ok(())
    }

    /// `{ row = { "width", { "height", tip = "..." } } }`: two or three
    /// properties side by side, sharing the row's `show_if`.
    fn line(&mut self, value: Value, show_if: Option<ShowIf>) -> Result<(), String> {
        let invalid =
            || format!("needs a list of 2 to {MAX_LAYOUT_LINE} properties in row; {LINE_FORM}");
        let Value::Table(list) = value else {
            return Err(invalid());
        };
        let length = list.raw_len();
        if !(2..=MAX_LAYOUT_LINE).contains(&length)
            || list.pairs::<Value, Value>().count() != length
        {
            return Err(invalid());
        }
        let mut fields = Vec::with_capacity(length);
        for index in 1..=length {
            let entry = list
                .raw_get::<Value>(index)
                .map_err(|error| error.to_string())?;
            let (name, tip, read_only) = match entry {
                Value::String(name) => (name.to_string_lossy(), None, false),
                Value::Table(table) => {
                    let mut keys = Vec::new();
                    let mut positional = 0;
                    for pair in table.pairs::<Value, Value>() {
                        match pair.map_err(|error| error.to_string())?.0 {
                            Value::String(key) => keys.push(key.to_string_lossy()),
                            _ => positional += 1,
                        }
                    }
                    self.property_table(&table, &keys, positional, false)
                        .map_err(|problem| format!("entry {index} of row {problem}"))?
                }
                _ => return Err(invalid()),
            };
            self.property(&name, tip, show_if.clone(), read_only)?;
            fields.push(self.layout.rows[self.layout.rows.len() - 1].field);
        }
        self.layout.lines.push(fields);
        Ok(())
    }

    fn property(
        &mut self,
        name: &str,
        tip: Option<String>,
        show_if: Option<ShowIf>,
        read_only: bool,
    ) -> Result<(), String> {
        let Some(field) = self.fields.iter().position(|(field, _)| field == name) else {
            return Err(format!("names no declared property {name:?}"));
        };
        if self.layout.rows.iter().any(|row| row.field == field) {
            return Err(format!("lists {name:?} twice"));
        }
        let group = self.layout.groups.len().checked_sub(1);
        if let Some(show_if) = &show_if {
            if show_if.property == name {
                return Err(format!("makes {name:?} depend on itself"));
            }
            if group.is_some_and(|group| self.layout.groups[group].show_if.is_some()) {
                return Err(format!(
                    "gives {name:?} a show_if inside a group that has one"
                ));
            }
        }
        self.layout.rows.push(LayoutRow {
            field,
            group,
            tip,
            show_if,
        });
        if read_only {
            self.layout.read_only.push(field);
        }
        Ok(())
    }

    /// `{ mode = "fly" }`: one declared Boolean, text or number property and
    /// a value of the same kind that it can read.
    fn show_if(&self, value: Value) -> Result<Option<ShowIf>, String> {
        const FORM: &str = "show_if is written { mode = \"fly\" }";
        let table = match value {
            Value::Nil => return Ok(None),
            Value::Table(table) => table,
            _ => return Err(format!("needs one property and value in show_if; {FORM}")),
        };
        let mut pairs = Vec::new();
        for pair in table.pairs::<Value, Value>() {
            pairs.push(pair.map_err(|error| error.to_string())?);
        }
        let [(Value::String(property), value)] = pairs.as_slice() else {
            return Err(format!("needs one property and value in show_if; {FORM}"));
        };
        let property = property.to_string_lossy();
        let Some((_, default)) = self.fields.iter().find(|(name, _)| *name == property) else {
            return Err(format!(
                "names no declared property {property:?} in show_if"
            ));
        };
        let value = match (default, value) {
            (PropertyValue::Bool(_), Value::Boolean(value)) => PropertyValue::Bool(*value),
            (PropertyValue::Number(_), Value::Integer(value)) => {
                PropertyValue::Number(*value as f64)
            }
            (PropertyValue::Number(_), Value::Number(value)) => PropertyValue::Number(*value),
            (PropertyValue::Text(_), Value::String(value)) => {
                PropertyValue::Text(value.to_string_lossy())
            }
            (PropertyValue::Bool(_) | PropertyValue::Number(_) | PropertyValue::Text(_), _) => {
                return Err(format!(
                    "needs a value of the same kind as {property:?} in show_if"
                ))
            }
            _ => {
                return Err(format!(
                    "needs a Boolean, text or number property in show_if, not {property:?}"
                ))
            }
        };
        if let Some(hint) = self.hints.get(&property) {
            if !hint.allows(&value) {
                return Err(format!(
                    "never shows: {property:?} cannot be {}",
                    show(&value)
                ));
            }
        }
        Ok(Some(ShowIf { property, value }))
    }
}

fn show(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Text(text) => format!("{text:?}"),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Bool(value) => value.to_string(),
        _ => String::new(),
    }
}
