//! Drawings from editor scripts: `panel.draw(canvas, context)` paints a box
//! under a Script Panel's buttons and `inspector.draw(canvas, object,
//! properties)` a box at the end of every matching Script section, as
//! Unity's custom editors and Unreal's detail customizations draw.
//!
//! The functions run in the gizmos' read-only sandbox
//! (`rot_behavior::draw_editor_panel` and `draw_editor_inspector`): no
//! `editor` table, 1,000,000 instructions and 16 MiB. The result is a list
//! of shapes and inert text, cached and painted each frame. A function runs
//! again only while its box is on screen and something it reads changed:
//!
//! - a panel: the file's text, the scene revision, the selection, the
//!   values in the panel's fields, the last report, or the box's width;
//! - an Inspector section: the file's text, the object's name, the Script's
//!   values over its defaults, or the box's width.
//!
//! A hidden pane, a folded section or a box scrolled out of view runs
//! nothing. A pass that fails or runs out of its budget keeps the last
//! drawing that finished and shows why under it, with one Console line per
//! problem for each version of the file.
use super::{buttons::names, Arguments, ComponentWorkspace, EditorScripts, FOLDER};
use crate::console::Level;
use crate::strings::Text;
use crate::{editor_theme, ui_kit};
use eframe::egui;
use rot_behavior::{
    CanvasAlign, CanvasColor, CanvasShape, EditorDrawing, EditorDrawingPass, EditorGizmoLimit,
    EditorInspectorDrawObject, EditorPanelDrawContext, EditorScriptDrawing, ScriptProperties,
};
use rot_scene::PropertyValue;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Inspector drawings kept at most; the cache starts again past this.
const MAX_INSPECTOR_DRAWINGS: usize = 64;

/// What a panel drawing was drawn from.
#[derive(Clone, PartialEq)]
struct PanelKey {
    text: String,
    scene: u64,
    selection: (Option<usize>, Option<String>, Vec<String>),
    arguments: Arguments,
    report: u64,
    width: u32,
}

/// What an Inspector drawing was drawn from.
#[derive(Clone, PartialEq)]
struct InspectorKey {
    text: String,
    name: String,
    properties: Vec<(String, PropertyValue)>,
    width: u32,
}

/// One cached drawing.
struct Drawn<K> {
    key: Option<K>,
    /// The last drawing that finished.
    drawing: Option<EditorDrawing>,
    /// Why the last pass failed, shown under the drawing.
    error: Option<String>,
}

impl<K> Default for Drawn<K> {
    fn default() -> Self {
        Self {
            key: None,
            drawing: None,
            error: None,
        }
    }
}

impl<K> Drawn<K> {
    fn take(&mut self, key: K, pass: &mut EditorDrawingPass) {
        self.key = Some(key);
        self.error = pass.error.take();
        if let Some(drawing) = pass.drawing.take() {
            self.drawing = Some(drawing);
        }
    }
}

#[derive(Default)]
pub(in crate::scene_editor) struct Drawings {
    /// By file.
    panel: HashMap<String, Drawn<PanelKey>>,
    /// By file, object and Script component. The Inspector draws through a
    /// shared borrow, so these sit in a cell.
    inspector: RefCell<HashMap<(String, String, String), Drawn<InspectorKey>>>,
    /// Console lines from Inspector passes, written at the next frame.
    pending: RefCell<Vec<(Level, String)>>,
    /// Problems already in the Console, for the file text that had them.
    reported: RefCell<HashMap<String, (String, HashSet<String>)>>,
    /// Passes run, for tests.
    #[cfg(test)]
    pub(in crate::scene_editor) passes: std::cell::Cell<usize>,
}

impl Drawings {
    /// The Console lines for one pass of `file` at `text`: its prints every
    /// time, each warning or error once per file text.
    fn messages(&self, file: &str, text: &str, pass: &EditorDrawingPass) {
        let chunk = format!("{FOLDER}/{file}");
        let mut pending = self.pending.borrow_mut();
        pending.extend(pass.printed.iter().map(|line| (Level::Info, line.clone())));
        let mut reported = self.reported.borrow_mut();
        let seen = reported
            .entry(file.to_owned())
            .or_insert_with(|| (text.to_owned(), HashSet::new()));
        if seen.0 != text {
            *seen = (text.to_owned(), HashSet::new());
        }
        let problems = pass
            .warnings
            .iter()
            .map(|(_, warning): &(EditorGizmoLimit, String)| (Level::Warning, warning))
            .chain(pass.error.iter().map(|error| (Level::Error, error)));
        for (level, problem) in problems {
            if seen.1.insert(problem.clone()) {
                pending.push((
                    level,
                    Text::ScriptDrawingProblem
                        .plain()
                        .replace("{file}", &chunk)
                        .replace("{problem}", problem),
                ));
            }
        }
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn panel_drawing(
        &self,
        file: &str,
    ) -> Option<(Option<EditorDrawing>, Option<String>)> {
        let drawn = self.panel.get(file)?;
        Some((drawn.drawing.clone(), drawn.error.clone()))
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn inspector_drawing(
        &self,
        file: &str,
    ) -> Option<(Option<EditorDrawing>, Option<String>)> {
        let map = self.inspector.borrow();
        let (_, drawn) = map.iter().find(|((listed, _, _), _)| listed == file)?;
        Some((drawn.drawing.clone(), drawn.error.clone()))
    }
}

impl ComponentWorkspace {
    /// Write the Console lines Inspector drawings left last frame.
    pub(in crate::scene_editor) fn flush_drawing_messages(&mut self) {
        let pending = std::mem::take(&mut *self.editor_scripts.drawings.pending.borrow_mut());
        for (level, message) in pending {
            self.console
                .push(level, Text::EditorScriptSource.plain(), message);
        }
    }

    /// The chosen panel's drawing, under its buttons.
    pub(super) fn panel_drawing(
        &mut self,
        ui: &mut egui::Ui,
        file: &str,
        name: &str,
        drawing: EditorScriptDrawing,
    ) {
        let (rect, response) = allocate(ui, drawing.height);
        if ui.is_rect_visible(rect) {
            self.run_panel_drawing(file, rect);
        }
        let drawn = self.editor_scripts.drawings.panel.get(file);
        paint(
            ui,
            rect,
            response,
            name,
            drawn.and_then(|drawn| drawn.drawing.as_ref()),
            drawn.and_then(|drawn| drawn.error.as_deref()),
        );
        self.flush_drawing_messages();
    }

    fn run_panel_drawing(&mut self, file: &str, rect: egui::Rect) {
        let scripts = &self.editor_scripts;
        let Some((entry, declaration)) = scripts.by_file(file) else {
            return;
        };
        let mut selection: Vec<String> = self.selection.iter().cloned().collect();
        selection.sort_unstable();
        let report = scripts.panel.report_lines(file);
        let key = PanelKey {
            text: entry.text.clone(),
            scene: self.session.revision(),
            selection: (
                self.selected_index,
                self.selection_anchor.clone(),
                selection,
            ),
            arguments: scripts.arguments(file, declaration),
            report: report.0,
            width: rect.width().round() as u32,
        };
        if scripts
            .drawings
            .panel
            .get(file)
            .is_some_and(|drawn| drawn.key.as_ref() == Some(&key))
        {
            return;
        }
        let context = EditorPanelDrawContext {
            arguments: key.arguments.clone(),
            selection: self.ordered_selection(),
            report: report.1.to_vec(),
        };
        #[cfg(test)]
        scripts
            .drawings
            .passes
            .set(scripts.drawings.passes.get() + 1);
        let mut pass = rot_behavior::draw_editor_panel(
            &format!("{FOLDER}/{file}"),
            &entry.text,
            [rect.width(), rect.height()],
            &context,
        );
        scripts.drawings.messages(file, &entry.text, &pass);
        self.editor_scripts
            .drawings
            .panel
            .entry(file.to_owned())
            .or_default()
            .take(key, &mut pass);
    }

    /// Selected ids and names, the active object first, as
    /// `editor.selection()` orders them.
    fn ordered_selection(&self) -> Vec<(String, String)> {
        let objects = &self.session.scene().objects;
        let active = self
            .selected_index
            .and_then(|index| objects.get(index))
            .map(|object| object.id.as_str())
            .or_else(|| {
                self.selection_anchor
                    .as_deref()
                    .filter(|id| self.selection.contains(*id))
            });
        let mut ordered: Vec<(String, String)> = active
            .and_then(|id| objects.iter().find(|object| object.id == id))
            .map(|object| (object.id.clone(), object.name.clone()))
            .into_iter()
            .collect();
        ordered.extend(
            objects
                .iter()
                .filter(|object| {
                    self.selection.contains(&object.id) && Some(object.id.as_str()) != active
                })
                .map(|object| (object.id.clone(), object.name.clone())),
        );
        ordered
    }
}

/// What the Inspector passes for one Script section.
pub(in crate::scene_editor) struct Section<'a> {
    /// The Script's file, as the project names it.
    pub(in crate::scene_editor) source: &'a str,
    pub(in crate::scene_editor) object: &'a str,
    pub(in crate::scene_editor) name: &'a str,
    pub(in crate::scene_editor) component: &'a str,
    pub(in crate::scene_editor) declared: Option<&'a ScriptProperties>,
    pub(in crate::scene_editor) saved: &'a BTreeMap<String, PropertyValue>,
}

/// The drawings editor scripts declare for this Script, at the end of its
/// section.
pub(in crate::scene_editor) fn inspector_drawings(
    ui: &mut egui::Ui,
    scripts: &EditorScripts,
    section: Section<'_>,
) {
    for (entry, declaration) in scripts.listed() {
        let (Some(inspector), Some(drawing)) = (&declaration.inspector, declaration.inspector_draw)
        else {
            continue;
        };
        if !names(&inspector.script, section.source) {
            continue;
        }
        ui.push_id(("editor-script-drawing", &entry.file), |ui| {
            let (rect, response) = allocate(ui, drawing.height);
            let id = (
                entry.file.clone(),
                section.object.to_owned(),
                section.component.to_owned(),
            );
            if ui.is_rect_visible(rect) {
                let key = InspectorKey {
                    text: entry.text.clone(),
                    name: section.name.to_owned(),
                    properties: values(section.declared, section.saved),
                    width: rect.width().round() as u32,
                };
                let mut drawings = scripts.drawings.inspector.borrow_mut();
                let stale = drawings
                    .get(&id)
                    .is_none_or(|drawn| drawn.key.as_ref() != Some(&key));
                if stale {
                    #[cfg(test)]
                    scripts
                        .drawings
                        .passes
                        .set(scripts.drawings.passes.get() + 1);
                    let object = EditorInspectorDrawObject {
                        id: section.object.to_owned(),
                        name: section.name.to_owned(),
                        component: section.component.to_owned(),
                        properties: key.properties.clone(),
                    };
                    let mut pass = rot_behavior::draw_editor_inspector(
                        &format!("{FOLDER}/{}", entry.file),
                        &entry.text,
                        [rect.width(), rect.height()],
                        &object,
                    );
                    scripts.drawings.messages(&entry.file, &entry.text, &pass);
                    if drawings.len() >= MAX_INSPECTOR_DRAWINGS && !drawings.contains_key(&id) {
                        drawings.clear();
                    }
                    drawings.entry(id.clone()).or_default().take(key, &mut pass);
                }
            }
            let drawings = scripts.drawings.inspector.borrow();
            let drawn = drawings.get(&id);
            paint(
                ui,
                rect,
                response,
                &declaration.name,
                drawn.and_then(|drawn| drawn.drawing.as_ref()),
                drawn.and_then(|drawn| drawn.error.as_deref()),
            );
        });
    }
}

/// The Script's values as the script reads them: each declared field's
/// saved value fitted to its range or options, or its default, then saved
/// values it no longer declares.
fn values(
    declared: Option<&ScriptProperties>,
    saved: &BTreeMap<String, PropertyValue>,
) -> Vec<(String, PropertyValue)> {
    let mut values: Vec<(String, PropertyValue)> = declared
        .map(|declared| {
            declared
                .fields
                .iter()
                .map(|(name, default)| {
                    let value = rot_behavior::fitted_property(
                        saved.get(name),
                        default,
                        declared.hint(name),
                    )
                    .map_or_else(|| default.clone(), std::borrow::Cow::into_owned);
                    (name.clone(), value)
                })
                .collect()
        })
        .unwrap_or_default();
    for (name, value) in saved {
        if !values.iter().any(|(field, _)| field == name) {
            values.push((name.clone(), value.clone()));
        }
    }
    values
}

/// The box: the pane's width by the script's height.
fn allocate(ui: &mut egui::Ui, height: f32) -> (egui::Rect, egui::Response) {
    let width = ui.available_width().max(0.0);
    ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover())
}

/// Paint a drawing in `rect` on a field-coloured box, give the box its
/// accessible name, and show `error` under it.
fn paint(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    response: egui::Response,
    name: &str,
    drawing: Option<&EditorDrawing>,
    error: Option<&str>,
) {
    let palette = editor_theme::colors(ui);
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, palette.divider),
        egui::StrokeKind::Inside,
    );
    let label = Text::ScriptDrawingName.plain().replace("{name}", name);
    let texts: Vec<&str> = drawing
        .map(|drawing| drawing.texts().collect())
        .unwrap_or_default();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Image, true, &label);
        if !texts.is_empty() {
            info.current_text_value = Some(texts.join(", "));
        }
        info
    });
    if let Some(drawing) = drawing {
        let color = |color: CanvasColor| match color {
            CanvasColor::Text => palette.text,
            CanvasColor::Weak => palette.secondary,
            CanvasColor::Accent => palette.accent,
            CanvasColor::Success => palette.success,
            CanvasColor::Warning => palette.warning,
            CanvasColor::Error => palette.error,
            CanvasColor::Rgba([r, g, b, a]) => egui::Color32::from_rgba_unmultiplied(r, g, b, a),
        };
        let at = |[x, y]: [f32; 2]| rect.min + egui::vec2(x, y);
        for shape in &drawing.shapes {
            match shape {
                CanvasShape::Line {
                    from,
                    to,
                    width,
                    color: tint,
                } => {
                    painter.line_segment([at(*from), at(*to)], (*width, color(*tint)));
                }
                CanvasShape::Rect {
                    min,
                    max,
                    fill,
                    width,
                    color: tint,
                } => {
                    let area = egui::Rect::from_min_max(at(*min), at(*max));
                    if *fill {
                        painter.rect_filled(area, 0.0, color(*tint));
                    } else {
                        painter.rect_stroke(
                            area,
                            0.0,
                            (*width, color(*tint)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                CanvasShape::Circle {
                    center,
                    radius,
                    fill,
                    width,
                    color: tint,
                } => {
                    if *fill {
                        painter.circle_filled(at(*center), *radius, color(*tint));
                    } else {
                        painter.circle_stroke(at(*center), *radius, (*width, color(*tint)));
                    }
                }
                CanvasShape::Text {
                    at: point,
                    text,
                    size,
                    align,
                    color: tint,
                } => {
                    let anchor = match align {
                        CanvasAlign::Left => egui::Align2::LEFT_CENTER,
                        CanvasAlign::Center => egui::Align2::CENTER_CENTER,
                        CanvasAlign::Right => egui::Align2::RIGHT_CENTER,
                    };
                    painter.text(
                        at(*point),
                        anchor,
                        text,
                        egui::FontId::proportional(*size),
                        color(*tint),
                    );
                }
            }
        }
    }
    if let Some(error) = error {
        ui_kit::status_error(ui, error).on_hover_text(error);
    }
}

#[cfg(test)]
#[path = "editor_script_canvas_tests.rs"]
mod tests;
