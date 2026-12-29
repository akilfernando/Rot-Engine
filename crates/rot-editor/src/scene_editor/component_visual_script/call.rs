//! Call Script Function's controls: the function's name with the names the
//! target's scripts offer, its arguments, and the variable for its result.
use super::*;
use rot_assets::visual_script::MAX_CALL_ARGS;
use rot_scene::component_scene::{Component, ComponentScene, ObjectNode};
use rot_scene::PropertyValue;

/// The functions Lua scripts offer, for the targets known while editing:
/// the script's own object, and an object variable set in the open scene.
#[derive(Debug, Default)]
pub(in crate::scene_editor) struct Offers {
    /// The scene and asset revisions the names were read at.
    read_at: Option<(u64, Option<u64>)>,
    own: Option<Vec<String>>,
    variables: Vec<(String, Vec<String>)>,
}

impl Offers {
    /// Read the names again when the scene or an asset changed. `text` gives
    /// a script asset's Lua, or `None` for a Visual Script, which offers no
    /// functions.
    pub(in crate::scene_editor) fn refresh<'a>(
        &mut self,
        read_at: (u64, Option<u64>),
        scene: &'a ComponentScene,
        id: &str,
        text: impl Fn(&str) -> Option<&'a str>,
    ) {
        if self.read_at.replace(read_at) == Some(read_at) {
            return;
        }
        self.own = None;
        self.variables.clear();
        let offered = |object: &ObjectNode, names: &mut Vec<String>| {
            for component in &object.components {
                let Component::Script {
                    binding,
                    source_kind,
                    ..
                } = &component.kind
                else {
                    continue;
                };
                let lua = match source_kind {
                    Some(_) => text(&binding.source_id),
                    None => scene
                        .sources
                        .get(&binding.source_id)
                        .map(|source| source.text.as_str()),
                };
                for name in lua.map(offered_functions).unwrap_or_default() {
                    if component.enabled && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        };
        for object in &scene.objects {
            for component in &object.components {
                let Component::Script {
                    binding,
                    source_kind: Some(_),
                    ..
                } = &component.kind
                else {
                    continue;
                };
                if binding.source_id != id {
                    continue;
                }
                offered(object, self.own.get_or_insert_default());
                for (name, value) in &binding.properties {
                    let PropertyValue::ObjectRef(Some(target)) = value else {
                        continue;
                    };
                    let Some(target) = scene.objects.iter().find(|object| object.id == *target)
                    else {
                        continue;
                    };
                    let index = match self.variables.iter().position(|(known, _)| known == name) {
                        Some(index) => index,
                        None => {
                            self.variables.push((name.clone(), Vec::new()));
                            self.variables.len() - 1
                        }
                    };
                    offered(target, &mut self.variables[index].1);
                }
            }
        }
    }

    /// The names a target offers, `None` when the object is not known.
    fn names(&self, target: Option<&str>) -> Option<&[String]> {
        match target {
            None | Some("self") => self.own.as_deref(),
            Some(target) => self
                .variables
                .iter()
                .find(|(name, _)| name == target)
                .map(|(_, names)| names.as_slice()),
        }
    }
}

enum Token<'a> {
    Word(&'a str),
    Text(String),
    Symbol(u8),
    /// `==`, `<=`, a number and anything else that only separates.
    Other,
}

/// Lua split into words, strings and symbols, without comments.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    // The end of a `[[ ]]` or `[=[ ]=]` that starts at `at`.
    let long = |at: usize| -> Option<(usize, usize)> {
        let level = bytes[at + 1..].iter().take_while(|b| **b == b'=').count();
        let open = at + level + 2;
        if bytes[at] != b'[' || bytes.get(open - 1) != Some(&b'[') {
            return None;
        }
        let close = format!("]{}]", "=".repeat(level));
        let end = text
            .get(open..)?
            .find(&close)
            .map_or(bytes.len(), |end| open + end + close.len());
        Some((open, end))
    };
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let end = bytes[at..]
                .iter()
                .position(|b| !b.is_ascii_alphanumeric() && *b != b'_')
                .map_or(bytes.len(), |end| at + end);
            out.push(Token::Word(&text[at..end]));
            at = end;
        } else if text[at..].starts_with("--") {
            at = match (bytes.get(at + 2) == Some(&b'['))
                .then(|| long(at + 2))
                .flatten()
            {
                Some((_, end)) => end,
                None => bytes[at..]
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(bytes.len(), |end| at + end),
            };
        } else if byte == b'"' || byte == b'\'' {
            let start = at + 1;
            at = start;
            while at < bytes.len() && bytes[at] != byte {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at = at.min(bytes.len());
            // A name written with an escape is left to be typed.
            out.push(match text.get(start..at) {
                Some(text) if !text.contains('\\') => Token::Text(text.to_owned()),
                _ => Token::Other,
            });
            at += 1;
        } else if let Some((_, end)) = (byte == b'[').then(|| long(at)).flatten() {
            out.push(Token::Other);
            at = end;
        } else if byte.is_ascii_digit() {
            at += bytes[at..]
                .iter()
                .position(|b| !b.is_ascii_alphanumeric() && *b != b'.')
                .unwrap_or(bytes.len() - at);
            out.push(Token::Other);
        } else if matches!(byte, b'=' | b'<' | b'>' | b'~') && bytes.get(at + 1) == Some(&b'=') {
            out.push(Token::Other);
            at += 2;
        } else {
            if !byte.is_ascii_whitespace() {
                out.push(Token::Symbol(byte));
            }
            at += 1;
        }
        // Stay on a character boundary after a skipped escape or symbol.
        while at < bytes.len() && !text.is_char_boundary(at) {
            at += 1;
        }
    }
    out
}

/// The names in a script's `functions = { ... }` table, in file order. A
/// table built some other way gives none, and its names can be typed.
pub(super) fn offered_functions(text: &str) -> Vec<String> {
    let tokens = tokens(text);
    let mut names = Vec::new();
    let Some(open) = tokens.windows(3).position(|three| {
        matches!(
            three,
            [
                Token::Word("functions"),
                Token::Symbol(b'='),
                Token::Symbol(b'{')
            ]
        )
    }) else {
        return names;
    };
    // Brackets and blocks inside an entry, whose commas are not the table's.
    let mut depth = 0usize;
    let mut entry = true;
    let mut index = open + 3;
    while let Some(token) = tokens.get(index) {
        if depth == 0 && std::mem::take(&mut entry) {
            let name = match &tokens[index..] {
                [Token::Word(name), Token::Symbol(b'='), ..] => Some((*name).to_owned()),
                [Token::Symbol(b'['), Token::Text(name), Token::Symbol(b']'), Token::Symbol(b'='), ..] => {
                    Some(name.clone())
                }
                _ => None,
            };
            names.extend(name.filter(|name| !name.is_empty() && name.len() <= 128));
        }
        match token {
            Token::Symbol(b'{' | b'(' | b'[')
            | Token::Word("function" | "do" | "if" | "repeat") => {
                depth += 1;
            }
            Token::Symbol(b'}') if depth == 0 => break,
            Token::Symbol(b'}' | b')' | b']') | Token::Word("end" | "until") => {
                depth = depth.saturating_sub(1);
            }
            Token::Symbol(b',' | b';') => entry = depth == 0,
            _ => {}
        }
        index += 1;
    }
    names
}

/// Draw one key of the action; `false` for a key drawn like any other.
pub(super) fn field_ui(
    ui: &mut egui::Ui,
    path: &str,
    field: &rot_assets::visual_script::Field,
    arg: &mut Option<Arg>,
    target: Option<&str>,
    cx: &Cx,
) -> bool {
    match field.kind {
        FieldKind::ScriptFunction => {
            if !matches!(arg, Some(Arg::Name(_))) {
                *arg = Some(field.kind.default_arg());
            }
            let Some(Arg::Name(name)) = arg else {
                return true;
            };
            form_column(ui, cx.form_right, |ui| {
                ui_kit::property_row_with_label(ui, field.label, |ui, label| {
                    ui.push_id(path, |ui| {
                        function_name(ui, path, name, cx.offers.names(target), label)
                    });
                });
            });
        }
        FieldKind::Values => arguments(ui, path, arg, cx),
        FieldKind::Variable(types) if !field.required => {
            form_column(ui, cx.form_right, |ui| {
                ui_kit::property_row_with_label(ui, field.label, |ui, label| {
                    ui.push_id(path, |ui| result(ui, path, arg, types, cx, label));
                });
            });
        }
        _ => return false,
    }
    true
}

/// The name, typed, or chosen from the target's functions when it is known.
fn function_name(
    ui: &mut egui::Ui,
    path: &str,
    name: &mut String,
    names: Option<&[String]>,
    label: egui::Id,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        let menu_width = names.map_or(0.0, |_| ui_kit::tokens::MIN_HIT + SPACE_XS);
        let width = (ui.available_width() - menu_width).max(60.0);
        let id = ui.make_persistent_id("function");
        let field = component_field::text_with_id(ui, id, name, |edit| {
            edit.desired_width(width)
                .char_limit(128)
                .hint_text(Text::VisualScriptScriptFunction.plain())
        })
        .labelled_by(label)
        .on_hover_text(Text::VisualScriptScriptFunctionTip.plain());
        #[cfg(test)]
        remember(ui, path, field.id);
        let _ = (field, path);
        let Some(names) = names else {
            return;
        };
        let button = ui_kit::icon_button(
            ui,
            "",
            Text::VisualScriptChooseScriptFunction.plain(),
            None,
            false,
        );
        chevron(ui, &button);
        #[cfg(test)]
        remember(ui, &format!("{path}?"), button.id);
        egui::Popup::menu(&button).show(|ui| {
            if names.is_empty() {
                ui.weak(Text::VisualScriptNoScriptFunctions.plain());
            }
            for option in names {
                let item = ui.selectable_label(option == name, option);
                #[cfg(test)]
                remember(ui, &format!("{path}?{option}"), item.id);
                if item.clicked() {
                    name.clone_from(option);
                    ui.close();
                }
            }
        });
    });
}

/// One row per argument, then Add Argument while there is room for one.
fn arguments(ui: &mut egui::Ui, path: &str, arg: &mut Option<Arg>, cx: &Cx) {
    let mut list = match arg.take() {
        Some(Arg::Values(list)) => list,
        _ => Vec::new(),
    };
    let mut remove = None;
    for (index, value) in list.iter_mut().enumerate() {
        let path = format!("{path}[{index}]");
        form_column(ui, cx.form_right, |ui| {
            ui_kit::property_row_with_label(ui, &argument_title(index), |ui, label| {
                let row = egui::Layout::right_to_left(egui::Align::Center);
                ui.push_id(&path, |ui| {
                    ui.with_layout(row, |ui| {
                        let button = ui_kit::icon_button(
                            ui,
                            "×",
                            Text::VisualScriptRemoveArgument.plain(),
                            None,
                            false,
                        );
                        #[cfg(test)]
                        remember(ui, &format!("{path}-"), button.id);
                        if button.clicked() {
                            remove = Some(index);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            value_ui(ui, &path, value, FieldKind::Value, cx, label);
                        });
                    })
                });
            });
        });
    }
    if let Some(index) = remove {
        list.remove(index);
    }
    if list.len() < MAX_CALL_ARGS {
        let add = ui_kit::button(ui, Text::VisualScriptAddArgument.plain())
            .on_hover_text(Text::VisualScriptAddArgumentTip.plain());
        #[cfg(test)]
        remember(ui, &format!("{path}+"), add.id);
        if add.clicked() {
            list.push(Expr::Number(0.0));
        }
    }
    *arg = (!list.is_empty()).then_some(Arg::Values(list));
}

pub(super) fn argument_title(index: usize) -> String {
    Text::VisualScriptArgument
        .plain()
        .replace("{number}", &(index + 1).to_string())
}

/// None, or a variable that can hold the result.
fn result(
    ui: &mut egui::Ui,
    path: &str,
    arg: &mut Option<Arg>,
    types: &[VariableType],
    cx: &Cx,
    label: egui::Id,
) {
    let current = match arg {
        Some(Arg::Name(name)) => Some(name.clone()),
        _ => None,
    };
    let none = Text::VisualScriptNone.plain();
    let mut chosen = current.clone();
    let response = egui::ComboBox::from_id_salt("result")
        .width(ui.available_width())
        .selected_text(current.as_deref().unwrap_or(none))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen, None, none);
            for variable in cx
                .variables
                .iter()
                .filter(|variable| types.contains(&variable.value.ty()))
            {
                let item =
                    ui.selectable_value(&mut chosen, Some(variable.name.clone()), &variable.name);
                #[cfg(test)]
                remember(ui, &format!("{path}={}", variable.name), item.id);
                let _ = item;
            }
        })
        .response
        .labelled_by(label)
        .on_hover_text(Text::VisualScriptResultTip.plain());
    #[cfg(test)]
    remember(ui, path, response.id);
    let _ = (response, path);
    if chosen != current {
        *arg = chosen.map(Arg::Name);
    }
}

#[cfg(test)]
#[path = "call_tests.rs"]
mod tests;
