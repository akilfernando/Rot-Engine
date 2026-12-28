//! The editor's UI kit: tokens, palette roles, fonts and the shared controls
//! from UX-STANDARDS §5. Panels build from these instead of raw egui widgets,
//! so sizes, colors and keyboard behavior stay the same everywhere.
//!
//! Panels move onto the kit as each is rebuilt; the Inspector's Transform
//! section is the first user.
// Panels adopt the remaining controls as they are rebuilt (S-04 onward).
#![allow(dead_code)]
use crate::strings::Text;
pub mod filter;
pub mod motif;
pub mod palette;
pub mod tokens;

use eframe::egui::{self, Color32, FontFamily, FontId, RichText};
use std::sync::Arc;
use tokens::*;

#[allow(unused_imports)]
pub use crate::editor_theme::{colors, primary_button};

/// Name of the semibold UI family (panel titles, section headers).
pub const SEMIBOLD: &str = "semibold";

const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");

/// Keep the scrollbar visible while the content overflows.
pub fn visible_scrollbar<R>(
    ui: &mut egui::Ui,
    scroll: egui::ScrollArea,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            foreground_color: true,
            ..egui::style::ScrollStyle::solid()
        };
        scroll.show(ui, contents)
    })
    .inner
}

/// Inter for the UI, Inter SemiBold for titles and JetBrains Mono for code.
/// egui's own fonts stay as fallbacks for symbols and emoji.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("Inter", INTER),
        ("Inter-SemiBold", INTER_SEMIBOLD),
        ("JetBrainsMono", MONO),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
    }
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |first: &str| {
        let mut list = vec![first.to_owned()];
        list.extend(fallback.iter().cloned());
        list
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("Inter"));
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), family("Inter-SemiBold"));
    let mut mono = vec!["JetBrainsMono".to_owned()];
    mono.extend(
        fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default(),
    );
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn list_stripe(ui: &egui::Ui) -> Color32 {
    let palette = colors(ui);
    palette.surface.lerp_to_gamma(palette.raised, 0.6)
}

/// Place a stripe behind the widget at its actual row bounds.
pub fn striped_row(
    ui: &mut egui::Ui,
    fill: Option<Color32>,
    add_row: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let background = fill.map(|fill| (ui.painter().add(egui::Shape::Noop), fill));
    let response = add_row(ui);
    if let Some((shape, fill)) = background.filter(|_| ui.is_rect_visible(response.rect)) {
        ui.painter()
            .set(shape, egui::Shape::rect_filled(response.rect, 0.0, fill));
    }
    response
}

/// Column widths for a text table whose longest cells hold `column_chars`
/// characters: each column at least four characters wide, sharing what is
/// left in proportion to its longest cell. The flag says the minimum widths
/// do not fit in `available`.
pub fn table_column_widths(
    column_chars: &[usize],
    available: f32,
    font_size: f32,
) -> (Vec<f32>, bool) {
    let columns = column_chars.len();
    let minimum = font_size * 4.0;
    let spacing = columns.saturating_sub(1) as f32 * SPACE_S;
    let minimum_total = columns as f32 * minimum + spacing;
    let mut widths: Vec<_> = column_chars
        .iter()
        .map(|&count| (count as f32 * font_size * 0.6).max(minimum))
        .collect();
    let desired_total = widths.iter().sum::<f32>() + spacing;
    let fraction =
        ((available - minimum_total) / (desired_total - minimum_total).max(1.0)).clamp(0.0, 1.0);
    for width in &mut widths {
        *width = minimum + (*width - minimum) * fraction;
    }
    (widths, available < minimum_total)
}

/// A standard text button at control height.
pub fn button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(label).min_size(egui::vec2(MIN_HIT, CONTROL_HEIGHT)))
}

pub fn dialog_heading(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).font(semibold(TEXT_MODAL_TITLE)));
    ui.add_space(SPACE_M);
}

pub fn dialog_body<R>(
    ui: &mut egui::Ui,
    id: &str,
    max_height: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            bar_width: SPACE_XS,
            floating_width: SPACE_XS,
            floating_allocated_width: SPACE_S,
            dormant_handle_opacity: 0.48,
            active_handle_opacity: 0.65,
            ..egui::style::ScrollStyle::floating()
        };
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, contents)
            .inner
    })
    .inner
}

/// Paint the same disclosure shape in collection rows and object trees.
pub fn disclosure_chevron(
    ui: &egui::Ui,
    response: &egui::Response,
    center: egui::Pos2,
    open: bool,
) {
    let points = if open {
        [[-4.0, -2.0], [0.0, 2.0], [4.0, -2.0]]
    } else {
        [[-2.0, -4.0], [2.0, 0.0], [-2.0, 4.0]]
    };
    ui.painter().add(egui::Shape::line(
        points
            .into_iter()
            .map(|[x, y]| center + egui::vec2(x, y))
            .collect(),
        ui.style().interact(response).fg_stroke,
    ));
}

pub fn disclosure_button(
    ui: &mut egui::Ui,
    mut title: egui::text::LayoutJob,
    label: &str,
    open: bool,
) -> egui::Response {
    if let Some(section) = title.sections.first_mut() {
        section.leading_space += ICON;
    }
    let response = ui.add(egui::Button::new(title).frame_when_inactive(false));
    disclosure_chevron(
        ui,
        &response,
        response.rect.left_center() + egui::vec2(ui.spacing().button_padding.x + ICON / 2.0, 0.0),
        open,
    );
    let action = if open {
        Text::HierarchyCollapse
    } else {
        Text::HierarchyExpand
    };
    let description = action.plain().replace("{name}", label);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), &description)
    });
    crate::editor_theme::paint_focus_ring(ui, &response);
    response.on_hover_text(description)
}

/// Right-align a row while creating its controls in reading and Tab order.
pub fn align_actions_right(ui: &mut egui::Ui, labels: &[&str]) {
    let padding = 2.0 * ui.spacing().button_padding.x;
    let gap = ui.spacing().item_spacing.x;
    let width: f32 = labels
        .iter()
        .map(|label| {
            let text = egui::WidgetText::from(*label)
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Button,
                )
                .size()
                .x;
            (text + padding).max(MIN_HIT) + gap
        })
        .sum::<f32>()
        - gap;
    ui.add_space((ui.available_width() - width - gap).max(0.0));
}

/// Keep the footer outside the caller's scroll area, with the primary action last.
pub fn dialog_footer<R>(
    ui: &mut egui::Ui,
    actions: &[&str],
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.add_space(SPACE_XS);
    ui.separator();
    ui.add_space(SPACE_XS);
    ui.horizontal_wrapped(|ui| {
        align_actions_right(ui, actions);
        contents(ui)
    })
    .inner
}

/// A 24×24 icon button. Its accessible name and tooltip are `name`, with the
/// shortcut in parentheses when it has one. `selected` fills the background.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: &str,
    name: &str,
    shortcut: Option<&str>,
    selected: bool,
) -> egui::Response {
    let tip = match shortcut {
        Some(keys) => format!("{name} ({keys})"),
        None => name.to_owned(),
    };
    icon_button_with_tip(ui, icon, name, &tip, selected)
}

/// An icon button named `name` whose tooltip says what it does.
pub fn icon_button_with_tip(
    ui: &mut egui::Ui,
    icon: &str,
    name: &str,
    tip: &str,
    selected: bool,
) -> egui::Response {
    let response = ui.add(
        egui::Button::selectable(selected, RichText::new(icon).size(ICON))
            .min_size(egui::vec2(MIN_HIT, CONTROL_HEIGHT)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), selected, name)
    });
    response.on_hover_text(tip).on_disabled_hover_text(tip)
}

/// Name a control that shows no words of its own, such as a combo box that
/// shows only its value. Call it before `on_hover_text`, which otherwise
/// names the control by its tip.
pub fn name_control(response: &egui::Response, role: egui::Role, name: &str, value: Option<&str>) {
    let enabled = response.enabled();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(role, enabled, name);
        info.current_text_value = value.map(str::to_owned);
        info
    });
}

/// A single-line status label with space reserved for adjacent controls.
pub fn status_bar_label(
    ui: &mut egui::Ui,
    text: &str,
    color: Color32,
    reserved_width: f32,
) -> egui::Response {
    let width = (ui.available_width() - reserved_width - SPACE_XS).max(0.0);
    ui.allocate_ui_with_layout(
        egui::vec2(width, CONTROL_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(TEXT_SMALL).color(color))
                    .truncate()
                    .selectable(false),
            )
        },
    )
    .inner
}

/// The standard icon hit area with padding that fits a one-line status bar.
pub fn status_bar_icon(ui: &mut egui::Ui, icon: &str, name: &str) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(SPACE_XXS, SPACE_XXS);
        let response = icon_button(ui, icon, name, None, false);
        crate::editor_theme::paint_focus_ring(ui, &response);
        response
    })
    .inner
}

/// Width of the property label column for the current panel.
pub fn label_column(ui: &egui::Ui) -> f32 {
    (ui.available_width() * LABEL_COLUMN).clamp(56.0, 200.0)
}

/// One property: label in the left column, the control filling the rest.
pub fn property_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    property_row_with_label(ui, label, |ui, _| add_contents(ui))
}

/// Supply the visible label's ID to the control for accessibility.
pub fn property_row_with_label<R>(
    ui: &mut egui::Ui,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    let column = label_column(ui);
    property_row_with_label_width(ui, label, column, add_contents)
}

/// A property row with a caller-sized label column and the same label association.
pub fn property_row_with_label_width<R>(
    ui: &mut egui::Ui,
    label: &str,
    column: f32,
    add_contents: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    property_row_frame(ui, label, |ui| {
        ui.set_min_height(ROW_HEIGHT);
        let text = label;
        let label = ui.allocate_ui_with_layout(
            egui::vec2(column, ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(column);
                let tip = take_row_tip(ui);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(tip.as_deref().unwrap_or(text))
            },
        );
        let row = RowLabel::enter(ui, || text.to_owned());
        let inner = add_contents(ui, label.inner.id);
        drop(row);
        inner
    })
}

/// A property row's horizontal layout, or the Inspector search hiding it.
fn property_row_frame<R>(
    ui: &mut egui::Ui,
    label: &str,
    row: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if filter::visibility(ui, label) == Some(false) {
        filter::hidden(ui, egui::Layout::left_to_right(egui::Align::Center), row)
    } else {
        ui.horizontal(row).inner
    }
}

/// A property row whose label scrubs the number beside it when dragged left
/// or right, as Unity's Inspector labels do. The label is not a Tab stop.
pub fn property_row_scrub<R>(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    step: f64,
    add_contents: impl FnOnce(&mut egui::Ui, egui::Id, Scrub) -> R,
) -> R {
    let column = label_column(ui);
    property_row_frame(ui, label, |ui| {
        ui.set_min_height(ROW_HEIGHT);
        let scrub = ui.allocate_ui_with_layout(
            egui::vec2(column, ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(column);
                let response = ui
                    .add(
                        egui::Label::new(label)
                            .truncate()
                            .selectable(false)
                            .sense(egui::Sense::DRAG),
                    )
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                    .on_hover_text(tip);
                let speed = ui.input(|input| {
                    if input.modifiers.shift {
                        10.0
                    } else if input.modifiers.alt {
                        0.1
                    } else {
                        1.0
                    }
                });
                (
                    response.id,
                    Scrub {
                        delta: f64::from(response.drag_delta().x) * step * speed,
                        dragging: response.dragged(),
                        released: response.drag_stopped(),
                    },
                )
            },
        );
        let (id, scrub) = scrub.inner;
        let row = RowLabel::enter(ui, || label.to_owned());
        let inner = add_contents(ui, id, scrub);
        drop(row);
        inner
    })
}

fn row_tip_id() -> egui::Id {
    egui::Id::unique("property-row-tip")
}

/// Draw `add` with `tip` as the hover text of the first property row label
/// it draws, in place of the label's own text. Rows drawn after it keep
/// their label as hover text.
pub fn with_row_tip<R>(
    ui: &mut egui::Ui,
    tip: Option<&str>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let Some(tip) = tip else {
        return add(ui);
    };
    ui.data_mut(|data| data.insert_temp(row_tip_id(), tip.to_owned()));
    let inner = add(ui);
    ui.data_mut(|data| data.remove::<String>(row_tip_id()));
    inner
}

fn take_row_tip(ui: &egui::Ui) -> Option<String> {
    ui.data_mut(|data| data.remove_temp::<String>(row_tip_id()))
}

fn row_label_id() -> egui::Id {
    egui::Id::unique("property-row-label")
}

/// The label of the property row being drawn, while a field has focus.
/// Recovery names unfinished typing with it.
pub fn row_label(ctx: &egui::Context) -> Option<String> {
    ctx.data(|data| data.get_temp::<String>(row_label_id()))
}

struct RowLabel {
    ctx: Option<egui::Context>,
    previous: Option<String>,
}

impl RowLabel {
    fn enter(ui: &egui::Ui, label: impl FnOnce() -> String) -> Self {
        // Only a focused field reads the label; skip the copy otherwise.
        if ui.memory(|memory| memory.focused().is_none()) {
            return Self {
                ctx: None,
                previous: None,
            };
        }
        let previous = ui.data_mut(|data| {
            let previous = data.get_temp::<String>(row_label_id());
            data.insert_temp(row_label_id(), label());
            previous
        });
        Self {
            ctx: Some(ui.ctx().clone()),
            previous,
        }
    }
}

impl Drop for RowLabel {
    fn drop(&mut self) {
        if let Some(ctx) = &self.ctx {
            ctx.data_mut(|data| match self.previous.take() {
                Some(previous) => {
                    data.insert_temp(row_label_id(), previous);
                }
                None => data.remove::<String>(row_label_id()),
            });
        }
    }
}

/// What the creator did with a scrub handle this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrub {
    /// Value change this frame. Shift scrubs ten times faster, Alt ten times
    /// slower.
    pub delta: f64,
    pub dragging: bool,
    /// The drag ended this frame: commit the scrubbed value.
    pub released: bool,
}

/// A label that changes a number when dragged left or right, like the axis
/// letters in Unity's Inspector. It is not a Tab stop; the field beside it is.
pub fn scrub_label(ui: &mut egui::Ui, text: &str, color: Color32, step: f64) -> Scrub {
    let response = ui
        .add(
            egui::Label::new(RichText::new(text).color(color))
                .selectable(false)
                .sense(egui::Sense::DRAG),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let speed = ui.input(|input| {
        if input.modifiers.shift {
            10.0
        } else if input.modifiers.alt {
            0.1
        } else {
            1.0
        }
    });
    Scrub {
        delta: f64::from(response.drag_delta().x) * step * speed,
        dragging: response.dragged(),
        released: response.drag_stopped(),
    }
}

/// A single-line number field. Mixed values show `—`. The caller owns the
/// draft text and commits it with [`eval_number`] on Enter or focus loss.
pub fn number_field(
    ui: &mut egui::Ui,
    text: &mut String,
    mixed: bool,
    width: f32,
    interactive: bool,
) -> egui::Response {
    ui.add_sized(
        [width.max(MIN_NUMBER_FIELD), CONTROL_HEIGHT],
        egui::TextEdit::singleline(text)
            .char_limit(1024)
            .interactive(interactive)
            .hint_text(if mixed { "—" } else { "" }),
    )
}

/// One axis of a vector row: a colored scrub letter and its number field.
pub struct AxisCell {
    pub field: egui::Response,
    pub scrub: Scrub,
}

/// `Label  X [  ] Y [  ] Z [  ]` on one row. `cell` draws each axis with the
/// width it is given; use [`axis_cell`] for the standard look.
pub fn vector_row(ui: &mut egui::Ui, label: &str, mut cell: impl FnMut(&mut egui::Ui, usize, f32)) {
    let spacing = ui.spacing().item_spacing.x;
    let axis_overhead = 12.0 + SPACE_XS;
    let axes_min = 3.0 * (MIN_NUMBER_FIELD + axis_overhead) + 2.0 * spacing;
    let mut axes = |ui: &mut egui::Ui| {
        let width =
            ((ui.available_width() - 2.0 * spacing) / 3.0 - axis_overhead).max(MIN_NUMBER_FIELD);
        ui.horizontal_wrapped(|ui| {
            for axis in 0..3 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_XS;
                    let _row = RowLabel::enter(ui, || format!("{label} {}", ["X", "Y", "Z"][axis]));
                    cell(ui, axis, width);
                });
            }
        });
    };
    if ui.available_width() < label_column(ui) + spacing + axes_min {
        // Narrow: the label above its axes, as one row for the search.
        filter::row(ui, label, |ui| {
            let tip = take_row_tip(ui);
            let response = ui.label(label);
            if let Some(tip) = tip {
                response.on_hover_text(tip);
            }
            axes(ui);
        });
    } else {
        property_row(ui, label, axes);
    }
}

/// The standard vector-row axis: scrub letter in the axis color, then the field.
pub fn axis_cell(
    ui: &mut egui::Ui,
    axis: usize,
    text: &mut String,
    mixed: bool,
    width: f32,
    interactive: bool,
    step: f64,
) -> AxisCell {
    let color = colors(ui).axis[axis];
    let scrub = if interactive {
        scrub_label(ui, ["X", "Y", "Z"][axis], color, step)
    } else {
        ui.label(RichText::new(["X", "Y", "Z"][axis]).color(color));
        Scrub::default()
    };
    let field = number_field(ui, text, mixed, width, interactive);
    AxisCell { field, scrub }
}

/// An Inspector card holds one component's heading and properties. Its
/// outline replaces the body indentation, leaving room for narrow fields.
pub fn inspector_card(ui: &egui::Ui) -> egui::Frame {
    let palette = colors(ui);
    egui::Frame::new()
        .fill(palette.raised)
        .stroke(egui::Stroke::new(1.0, palette.divider))
        .corner_radius(RADIUS_CONTROL)
        .inner_margin(egui::Margin::symmetric(SPACE_S as i8, SPACE_XS as i8))
}

/// A group of related content within a dialog.
pub fn section_card(ui: &egui::Ui) -> egui::Frame {
    inspector_card(ui)
        .corner_radius(RADIUS_MENU)
        .inner_margin(SPACE_M)
}

/// A collapsible subsection within a panel or card.
pub fn section<R>(
    ui: &mut egui::Ui,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::CollapsingResponse<R> {
    egui::CollapsingHeader::new(RichText::new(title).font(semibold(TEXT_TITLE)))
        .id_salt(("ui_kit_section", title))
        .default_open(default_open)
        .show(ui, body)
}

/// A non-collapsing section title.
pub fn section_title(ui: &mut egui::Ui, title: &str) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(title).font(semibold(TEXT_TITLE))).selectable(false))
}

/// The linked asset or object's name with a picker button. Returns the name
/// area (click reveals the target, drop payloads land here) and the picker.
pub fn reference_field(
    ui: &mut egui::Ui,
    name: Option<&str>,
    placeholder: &str,
) -> (egui::Response, egui::Response) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XXS;
        let picker_width = MIN_HIT;
        let width = (ui.available_width() - picker_width - SPACE_XXS).max(MIN_HIT);
        let text = match name {
            Some(name) => RichText::new(name),
            None => RichText::new(placeholder).color(colors(ui).secondary),
        };
        let target = ui.add_sized(
            [width, CONTROL_HEIGHT],
            egui::Button::new(text).truncate().frame(true),
        );
        let picker = icon_button(ui, "◎", Text::Pick.plain(), None, false);
        (target, picker)
    })
    .inner
}

/// A check box whose own text is its label, as one Inspector row: the
/// search shows or hides it by that text.
pub fn checkbox_row(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    filter::row(ui, label, |ui| ui.checkbox(value, label))
}

/// A search box with a clear button. Escape clears the text, then a second
/// Escape leaves the field.
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XXS;
        // Leave exactly the clear button's width: a field that overshoots
        // widens a resizable window a little every frame. The button follows
        // the text as it was before this frame's typing, so it always fits.
        let clear = !text.is_empty();
        let clear_width = if !clear {
            0.0
        } else {
            let font = egui::FontId::proportional(ICON);
            let glyph = ui
                .ctx()
                .fonts_mut(|fonts| fonts.layout_no_wrap("×".into(), font, egui::Color32::WHITE))
                .size()
                .x;
            (glyph + 2.0 * ui.spacing().button_padding.x).max(MIN_HIT) + SPACE_XXS
        };
        let response = ui.add_sized(
            [
                (ui.available_width() - clear_width).max(MIN_HIT * 2.0),
                CONTROL_HEIGHT,
            ],
            egui::TextEdit::singleline(text).hint_text(hint),
        );
        let escaped = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escaped && !text.is_empty() {
            text.clear();
            response.request_focus();
        }
        if clear && icon_button(ui, "×", Text::ClearSearch.plain(), None, false).clicked() {
            text.clear();
            response.request_focus();
        }
        if clear == text.is_empty() {
            ui.ctx().request_repaint();
        }
        response
    })
    .inner
}

/// A centered empty state: one line and at most one action.
pub fn empty_state(ui: &mut egui::Ui, line: &str, action: Option<&str>) -> Option<egui::Response> {
    ui.vertical_centered(|ui| {
        ui.add_space(SPACE_XL);
        // The line art only where the line still fits below it.
        if ui.available_height() > 110.0 {
            motif::sprout(ui);
        }
        ui.label(RichText::new(line).color(colors(ui).secondary));
        action.map(|label| {
            ui.add_space(SPACE_S);
            button(ui, label)
        })
    })
    .inner
}

/// Error status line with a vector badge icon so state never relies on color alone.
pub fn status_error(ui: &mut egui::Ui, message: &str) -> egui::Response {
    status_with_icon(ui, true, colors(ui).error, message)
}

/// Warning status line with a vector badge icon so state never relies on color alone.
pub fn status_warning(ui: &mut egui::Ui, message: &str) -> egui::Response {
    status_with_icon(ui, false, colors(ui).warning, message)
}

fn status_with_icon(
    ui: &mut egui::Ui,
    is_error: bool,
    color: Color32,
    message: &str,
) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_XS;
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        let p = ui.painter();
        let c = icon_rect.center();
        let fg = colors(ui).surface;
        if is_error {
            p.circle_filled(c, 6.5, color);
        } else {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x, icon_rect.top() + 1.0),
                    egui::pos2(icon_rect.right() - 1.0, icon_rect.bottom() - 1.5),
                    egui::pos2(icon_rect.left() + 1.0, icon_rect.bottom() - 1.5),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        let stem_top = if is_error { c.y - 3.5 } else { c.y - 2.0 };
        let stem_bottom = if is_error { c.y + 1.0 } else { c.y + 1.8 };
        let dot_y = if is_error { c.y + 3.5 } else { c.y + 4.0 };
        p.line_segment(
            [egui::pos2(c.x, stem_top), egui::pos2(c.x, stem_bottom)],
            egui::Stroke::new(1.5, fg),
        );
        p.circle_filled(egui::pos2(c.x, dot_y), 0.9, fg);
        ui.add(egui::Label::new(RichText::new(message).color(color)).truncate())
    })
    .inner
}

/// Evaluate a number field: a plain number, simple math (`2*3`, `(1+2)/4`),
/// or an operator assignment on the current value (`+=1`, `*=2`). Returns
/// `None` for anything else.
pub fn eval_number(text: &str, current: Option<f64>) -> Option<f64> {
    let text = text.trim();
    for op in ['+', '-', '*', '/'] {
        if let Some(rest) = text.strip_prefix(op).and_then(|r| r.strip_prefix('=')) {
            let value = Expr::parse(rest)?;
            let base = current?;
            let result = match op {
                '+' => base + value,
                '-' => base - value,
                '*' => base * value,
                _ => base / value,
            };
            return result.is_finite().then_some(result);
        }
    }
    Expr::parse(text).filter(|value| value.is_finite())
}

/// Recursive-descent arithmetic over `+ - * /`, unary minus and parentheses.
struct Expr<'a> {
    rest: &'a str,
}

impl<'a> Expr<'a> {
    fn parse(text: &'a str) -> Option<f64> {
        let mut parser = Self { rest: text };
        let value = parser.sum()?;
        parser.rest.trim().is_empty().then_some(value)
    }
    fn peek(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }
    fn bump(&mut self) {
        let mut chars = self.rest.chars();
        chars.next();
        self.rest = chars.as_str();
    }
    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.bump();
            let rhs = self.product()?;
            value = if op == '+' { value + rhs } else { value - rhs };
        }
        Some(value)
    }
    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        while let Some(op @ ('*' | '/')) = self.peek() {
            self.bump();
            let rhs = self.unary()?;
            value = if op == '*' { value * rhs } else { value / rhs };
        }
        Some(value)
    }
    fn unary(&mut self) -> Option<f64> {
        match self.peek()? {
            '-' => {
                self.bump();
                Some(-self.unary()?)
            }
            '+' => {
                self.bump();
                self.unary()
            }
            '(' => {
                self.bump();
                let value = self.sum()?;
                (self.peek()? == ')').then(|| self.bump())?;
                Some(value)
            }
            _ => {
                let end = self
                    .rest
                    .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E'))
                    .unwrap_or(self.rest.len());
                // Allow a signed exponent such as 1e-3.
                let end = match self.rest[..end].chars().last() {
                    Some('e' | 'E') if self.rest[end..].starts_with(['+', '-']) => {
                        end + 1
                            + self.rest[end + 1..]
                                .find(|c: char| !c.is_ascii_digit())
                                .unwrap_or(self.rest.len() - end - 1)
                    }
                    _ => end,
                };
                let (number, rest) = self.rest.split_at(end);
                self.rest = rest;
                number.parse().ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::eval_number;

    #[test]
    fn number_fields_accept_math_and_operator_assignment() {
        assert_eq!(eval_number(" 1.5 ", None), Some(1.5));
        assert_eq!(eval_number("2*3", None), Some(6.0));
        assert_eq!(eval_number("(1+2)/4", None), Some(0.75));
        assert_eq!(eval_number("-2 - -3", None), Some(1.0));
        assert_eq!(eval_number("1e-3*2", None), Some(0.002));
        assert_eq!(eval_number("+=1", Some(4.0)), Some(5.0));
        assert_eq!(eval_number("*= 2+1", Some(2.0)), Some(6.0));
        assert_eq!(eval_number("+=1", None), None);
        assert_eq!(eval_number("1/0", None), None);
        assert_eq!(eval_number("abc", None), None);
        assert_eq!(eval_number("2*", None), None);
        assert_eq!(eval_number("", None), None);
    }
}
