//! Window → Version Control: the files changed since the last commit and
//! what changed in the chosen one (P5B-304). The reading and comparing is
//! in `version_control`; this file draws it.
use super::{project_directory, ComponentWorkspace};
use crate::scene_editor::version_control::line_diff::{Kind, LineDiff, Piece};
use crate::scene_editor::version_control::{
    subjects, Difference, Failure, FileStatus, Git, PictureSide, Same, SceneDiff, Status, Subject,
    Task, What,
};
use crate::{build_size, editor_theme, strings::Text, ui_kit};
use eframe::egui;
use std::path::Path;

/// Narrower than this, the difference goes below the list.
const SIDE_BY_SIDE: f32 = 620.0;

#[path = "version_control_discard.rs"]
mod discard;
#[path = "version_control_history.rs"]
mod history;
#[path = "version_control_work.rs"]
mod work;
pub(in crate::scene_editor) use work::{ask_with_tips, names, Answer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Changes,
    History,
}

#[derive(Default)]
pub(super) struct VersionControlPane {
    tab: Tab,
    history: history::HistoryView,
    working: work::Working,
    /// The chosen row, by its path.
    chosen: Option<String>,
    /// Which of the row's files is shown.
    part: usize,
    shown: Shown,
    /// The last frame the pane was drawn in.
    drawn_in: Option<u64>,
    #[cfg(test)]
    pub(super) drawn: std::collections::HashMap<String, egui::Id>,
}

/// The difference on show.
#[derive(Default)]
struct Shown {
    subject: Option<Subject>,
    /// The status read it was made after.
    reads: u64,
    task: Option<Task<Result<Difference, Failure>>>,
    result: Option<Result<Difference, Failure>>,
    textures: [Option<egui::TextureHandle>; 2],
    /// Lines instead of words.
    lines: bool,
}

impl Shown {
    /// Asks for `subject` when it is another one, or was read before the
    /// repository was. What is on show stays until the answer is here.
    fn want(
        &mut self,
        ctx: &egui::Context,
        git: Option<&Git>,
        project: &Path,
        subject: Option<Subject>,
        reads: u64,
    ) {
        if self.subject != subject {
            self.result = None;
            self.textures = [None, None];
        } else if self.reads == reads || self.task.is_some() {
            // One that is under way ends first, or reads that follow each
            // other closely would never let one end.
            return;
        }
        self.reads = reads;
        self.subject = subject.clone();
        self.task = None;
        if let (Some(git), Some(subject)) = (git.cloned(), subject) {
            let project = project.to_path_buf();
            self.task = Some(Task::start("git-difference", ctx, move |cancelled| {
                git.difference(&project, &subject, cancelled)
            }));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(result) = self.task.as_mut().and_then(Task::poll) else {
            return;
        };
        self.task = None;
        let result = result
            .unwrap_or_else(|| Err(Failure::Failed(Text::VersionControlEnded.plain().into())));
        if self.result.as_ref() == Some(&result) {
            return;
        }
        self.textures = [None, None];
        if let Ok(Difference::Pictures(old, new)) = &result {
            for (slot, side) in self.textures.iter_mut().zip([old, new]) {
                if let PictureSide::Picture(picture) = side {
                    *slot = Some(ctx.load_texture(
                        "version_control_picture",
                        picture.image.clone(),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        self.result = Some(result);
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        match &self.result {
            None if self.task.is_some() => {
                ui.weak(Text::VersionControlReading.plain());
            }
            None => {
                ui.weak(Text::VersionControlPick.plain());
            }
            Some(Err(failure)) => {
                ui_kit::status_warning(ui, &failure.text());
            }
            Some(Ok(difference)) => {
                difference_ui(ui, difference, &self.textures, &mut self.lines);
            }
        }
    }
}

fn wrapped(ui: &mut egui::Ui, text: &str) {
    ui.add(
        egui::Label::new(egui::RichText::new(text).color(editor_theme::colors(ui).secondary))
            .wrap(),
    );
}

fn sizes(text: Text, old: Option<u64>, new: Option<u64>) -> String {
    let size = |size: Option<u64>| {
        size.map_or_else(
            || Text::VersionControlNoFile.plain().to_owned(),
            build_size::size,
        )
    };
    text.plain()
        .replace("{old}", &size(old))
        .replace("{new}", &size(new))
}

fn difference_ui(
    ui: &mut egui::Ui,
    difference: &Difference,
    textures: &[Option<egui::TextureHandle>; 2],
    show_lines: &mut bool,
) {
    match difference {
        Difference::Same(same) => wrapped(
            ui,
            match same {
                Same::Everything => Text::VersionControlSame,
                Same::Program(true) => Text::VersionControlSameProgram,
                Same::Program(false) => Text::VersionControlSameNoProgram,
                Same::OnlyStaged => Text::VersionControlSameStaged,
                Same::Gone => Text::VersionControlSameGone,
            }
            .plain(),
        ),
        Difference::Lines(lines) => lines_ui(ui, lines),
        Difference::Scene { words, lines } => {
            ui.horizontal(|ui| {
                ui.selectable_value(show_lines, false, Text::VersionControlWords.plain())
                    .on_hover_text(Text::VersionControlWordsTip.plain());
                ui.selectable_value(show_lines, true, Text::VersionControlLines.plain())
                    .on_hover_text(Text::VersionControlLinesTip.plain());
            });
            match (*show_lines, lines) {
                (false, _) => words_ui(ui, words),
                (true, Some(lines)) => lines_ui(ui, lines),
                (true, None) => wrapped(
                    ui,
                    &Text::VersionControlTextTooLong.plain().replace(
                        "{limit}",
                        &build_size::size(crate::scene_editor::version_control::MAX_TEXT),
                    ),
                ),
            }
        }
        Difference::Pictures(old, new) => {
            let height = (ui.available_height() - 44.0).max(60.0);
            ui.columns(2, |columns| {
                let sides = [
                    (Text::VersionControlBefore, old),
                    (Text::VersionControlAfter, new),
                ];
                for ((column, (title, side)), texture) in
                    columns.iter_mut().zip(sides).zip(textures)
                {
                    column.strong(title.plain());
                    picture_ui(column, side, texture.as_ref(), height);
                }
            });
        }
        Difference::Binary(old, new) => {
            wrapped(ui, &sizes(Text::VersionControlBinary, *old, *new));
        }
        Difference::TooLong(old, new, limit) => wrapped(
            ui,
            &sizes(Text::VersionControlTooLong, *old, *new)
                .replace("{limit}", &build_size::size(*limit)),
        ),
        Difference::Link(old, new) => {
            let target = |target: &str| match target {
                "" => Text::VersionControlNoFile.plain().to_owned(),
                target => target.to_owned(),
            };
            let text = Text::VersionControlLinkChange
                .plain()
                .replace("{old}", &target(old))
                .replace("{new}", &target(new));
            wrapped(ui, &text);
        }
        Difference::Folder => wrapped(ui, Text::VersionControlFolder.plain()),
        Difference::NotHere => wrapped(ui, Text::VersionControlNotHere.plain()),
    }
}

fn picture_ui(
    ui: &mut egui::Ui,
    side: &PictureSide,
    texture: Option<&egui::TextureHandle>,
    height: f32,
) {
    match (side, texture) {
        (PictureSide::Picture(picture), Some(texture)) => {
            let caption = Text::VersionControlPicture
                .plain()
                .replace("{width}", &picture.size[0].to_string())
                .replace("{height}", &picture.size[1].to_string())
                .replace("{size}", &build_size::size(picture.bytes));
            wrapped(ui, &caption);
            let room = egui::vec2(ui.available_width(), height);
            ui.add(
                egui::Image::from_texture(texture)
                    .fit_to_original_size(1.0)
                    .max_size(room)
                    .alt_text(caption),
            );
        }
        (PictureSide::Unreadable(size), _) => {
            let text = Text::VersionControlUnreadable
                .plain()
                .replace("{size}", &build_size::size(*size));
            wrapped(ui, &text);
        }
        (PictureSide::NotHere, _) => wrapped(ui, Text::VersionControlNotHere.plain()),
        _ => wrapped(ui, Text::VersionControlNoFile.plain()),
    }
}

fn lines_ui(ui: &mut egui::Ui, diff: &LineDiff) {
    if diff.endings && diff.pieces.is_empty() {
        wrapped(ui, Text::VersionControlEndings.plain());
        return;
    }
    if diff.endings {
        wrapped(ui, Text::VersionControlEndingsToo.plain());
    }
    if diff.replaced {
        ui_kit::status_warning(ui, Text::VersionControlReplaced.plain());
    }
    if diff.left_out > 0 {
        let text = Text::VersionControlMoreLines
            .plain()
            .replace("{count}", &diff.left_out.to_string());
        ui_kit::status_warning(ui, &text);
    }
    let colors = editor_theme::colors(ui);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let height = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
    let scroll = egui::ScrollArea::both()
        .id_salt("version_control_lines")
        .auto_shrink([false, false]);
    ui.spacing_mut().item_spacing.y = 0.0;
    rows(ui, scroll, height, diff.pieces.len(), |ui, index| {
        let (kind, numbers, text) = match &diff.pieces[index] {
            Piece::Skipped(count) => {
                let text = Text::VersionControlSkipped
                    .plain()
                    .replace("{count}", &count.to_string());
                (Kind::Same, String::new(), format!("⋯ {text}"))
            }
            Piece::Line {
                kind,
                old,
                new,
                text,
            } => {
                let number = |line: Option<usize>| {
                    line.map_or_else(|| " ".repeat(5), |line| format!("{line:>5}"))
                };
                let sign = match kind {
                    Kind::Same => ' ',
                    Kind::Removed => '-',
                    Kind::Added => '+',
                };
                (
                    *kind,
                    format!("{} {}  ", number(*old), number(*new)),
                    // A tab has no fixed width in a label.
                    format!("{sign} {}", text.replace('\t', "    ")),
                )
            }
        };
        // The sign says it too, so the color is not needed to read it.
        let color = match kind {
            Kind::Same => None,
            Kind::Removed => Some(colors.error),
            Kind::Added => Some(colors.success),
        };
        let mut job = egui::text::LayoutJob::default();
        let format = |color| egui::TextFormat::simple(font.clone(), color);
        job.append(&numbers, 0.0, format(colors.secondary));
        let plain = matches!(diff.pieces[index], Piece::Line { .. });
        let shade = if plain { colors.text } else { colors.secondary };
        job.append(&text, 0.0, format(shade));
        let rect = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(ui.available_width().max(ui.clip_rect().width()), height),
        );
        if let Some(color) = color {
            ui.painter()
                .rect_filled(rect, 0.0, color.gamma_multiply(0.18));
        }
        ui.add(egui::Label::new(job).extend());
    });
}

/// A table of the changed values: where, before and after.
fn words_ui(ui: &mut egui::Ui, words: &SceneDiff) {
    if words.changes.is_empty() {
        wrapped(ui, Text::VersionControlSameWords.plain());
        return;
    }
    if words.left_out > 0 {
        let text = Text::VersionControlMoreWords
            .plain()
            .replace("{count}", &words.left_out.to_string());
        ui_kit::status_warning(ui, &text);
    }
    let cells = |index: usize| -> [&str; 5] {
        let change = &words.changes[index];
        let object = match change.object.as_str() {
            "" => Text::VersionControlSceneSettings.plain(),
            object => object,
        };
        match &change.what {
            What::Added => [
                object,
                &change.component,
                "",
                "",
                Text::VersionControlAdded.plain(),
            ],
            What::Removed => [
                object,
                &change.component,
                "",
                "",
                Text::VersionControlRemoved.plain(),
            ],
            What::Field(field, old, new) => [object, &change.component, field, old, new],
        }
    };
    let titles = [
        Text::VersionControlObject,
        Text::VersionControlPart,
        Text::VersionControlField,
        Text::VersionControlBefore,
        Text::VersionControlAfter,
    ];
    let mut longest = titles.map(|title| title.plain().chars().count());
    for index in 0..words.changes.len() {
        for (longest, cell) in longest.iter_mut().zip(cells(index)) {
            *longest = (*longest).max(cell.chars().count().min(40));
        }
    }
    let font_size = egui::TextStyle::Body.resolve(ui.style()).size;
    let available = ui.available_width() - ui.spacing().scroll.bar_width - 8.0;
    let (widths, _) = ui_kit::table_column_widths(&longest, available, font_size);
    let height = ui.spacing().interact_size.y;
    let line = |ui: &mut egui::Ui, cells: [egui::RichText; 5]| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ui_kit::tokens::SPACE_S;
            for (cell, width) in cells.into_iter().zip(&widths) {
                ui.allocate_ui_with_layout(
                    egui::vec2(*width, height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(*width);
                        // A cut text shows whole on hover.
                        ui.add(egui::Label::new(cell).truncate());
                    },
                );
            }
        })
        .response
    };
    line(
        ui,
        titles.map(|title| egui::RichText::new(title.plain()).strong()),
    );
    let stripe = ui_kit::list_stripe(ui);
    let scroll = egui::ScrollArea::vertical()
        .id_salt("version_control_words")
        .auto_shrink([false, false]);
    rows(ui, scroll, height, words.changes.len(), |ui, index| {
        ui_kit::striped_row(ui, (index % 2 == 1).then_some(stripe), |ui| {
            line(ui, cells(index).map(egui::RichText::new))
        });
    });
}

/// The list beside the difference, or above it in a narrow pane.
fn side_panel(name: &str, size: egui::Vec2) -> egui::Panel {
    let panel = if size.x >= SIDE_BY_SIDE {
        egui::Panel::left(egui::Id::unique(name))
            .default_size(size.x * 0.38)
            .size_range(180.0..=size.x - 240.0)
    } else {
        egui::Panel::top(egui::Id::unique((name, "above")))
            .default_size(size.y * 0.4)
            .size_range(80.0..=(size.y - 80.0).max(81.0))
    };
    panel.resizable(true)
}

/// Draws only the rows in view, with a scrollbar that stays visible.
fn rows(
    ui: &mut egui::Ui,
    scroll: egui::ScrollArea,
    height: f32,
    count: usize,
    mut row: impl FnMut(&mut egui::Ui, usize),
) {
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            foreground_color: true,
            ..egui::style::ScrollStyle::solid()
        };
        scroll.show_rows(ui, height, count, |ui, range| {
            for index in range {
                row(ui, index);
            }
        });
    });
}

/// A list with one chosen row, moved with the arrow keys once a row was
/// clicked or the list has the focus. Returns the row chosen now.
fn list(
    ui: &mut egui::Ui,
    salt: &str,
    count: usize,
    chosen: Option<usize>,
    mut row: impl FnMut(&mut egui::Ui, usize, bool) -> egui::Response,
) -> Option<usize> {
    let id = ui.make_persistent_id(salt);
    let anchor = ui.interact(
        egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO),
        id,
        egui::Sense::FOCUSABLE,
    );
    let focused = anchor.has_focus() && ui.is_enabled();
    let mut now = chosen;
    if focused && count > 0 {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        let (up, down) = ui.input_mut(|input| {
            (
                input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            )
        });
        if up + down > 0 {
            now = Some(match chosen {
                None => 0,
                Some(at) => at.saturating_sub(up).saturating_add(down).min(count - 1),
            });
        }
    }
    let moved = now != chosen;
    let height = ui.spacing().interact_size.y;
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false]);
    if let Some(at) = now.filter(|_| moved) {
        let stride = height + ui.spacing().item_spacing.y;
        // The chosen row in the middle of the view.
        let above = ui.available_height() / 2.0;
        scroll = scroll.vertical_scroll_offset((at as f32 * stride - above).max(0.0));
    }
    let stripe = ui_kit::list_stripe(ui);
    rows(ui, scroll, height, count, |ui, index| {
        let selected = now == Some(index);
        let fill = (!selected && index % 2 == 1).then_some(stripe);
        let response = ui_kit::striped_row(ui, fill, |ui| row(ui, index, selected));
        if response.clicked() {
            now = Some(index);
            anchor.request_focus();
        }
        if selected && focused {
            ui.painter().rect_stroke(
                response.rect,
                ui_kit::tokens::RADIUS_CONTROL,
                egui::Stroke::new(1.0, editor_theme::colors(ui).accent),
                egui::StrokeKind::Inside,
            );
        }
    });
    now
}

/// A file as a list shows it: its kind, its name, then its folder.
fn file_label(ui: &egui::Ui, kind: FileStatus, path: &str) -> egui::text::LayoutJob {
    let colors = editor_theme::colors(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let format = |color| egui::TextFormat::simple(font.clone(), color);
    let (folder, name) = path
        .trim_end_matches('/')
        .rsplit_once('/')
        .unwrap_or(("", path));
    let mut job = egui::text::LayoutJob::default();
    job.append(kind.letter(), 0.0, format(kind.color(colors)));
    job.append(name, 8.0, format(colors.text));
    if !folder.is_empty() {
        job.append(folder, 8.0, format(colors.secondary));
    }
    job
}

/// What was pressed above the tabs.
#[derive(Default)]
struct Header {
    read: bool,
    kept: bool,
}

impl VersionControlPane {
    fn header(&mut self, ui: &mut egui::Ui, status: Option<&Status>, reading: bool) -> Header {
        let mut pressed = Header::default();
        ui.horizontal_wrapped(|ui| {
            for (tab, text, tip) in [
                (
                    Tab::Changes,
                    Text::VersionControlChanges,
                    Text::VersionControlChangesTip,
                ),
                (
                    Tab::History,
                    Text::VersionControlHistory,
                    Text::VersionControlHistoryTip,
                ),
            ] {
                let choice = ui
                    .selectable_value(&mut self.tab, tab, text.plain())
                    .on_hover_text(tip.plain());
                #[cfg(test)]
                self.drawn.insert(text.plain().into(), choice.id);
                let _ = choice;
            }
            if let Some(status) = status {
                ui.strong(&status.branch)
                    .on_hover_text(Text::VersionControlBranchTip.plain());
                let changed = Text::VersionControlChanged
                    .plain()
                    .replace("{count}", &status.rows.len().to_string());
                ui.weak(changed);
            }
            let button = ui
                .add_enabled(
                    !reading,
                    egui::Button::new(Text::VersionControlRefresh.plain()).small(),
                )
                .on_hover_text(Text::VersionControlRefreshTip.plain());
            #[cfg(test)]
            self.drawn.insert("read".into(), button.id);
            pressed.read = button.clicked();
            let kept = ui
                .add_enabled(
                    status.is_some() && !self.working.running(),
                    egui::Button::new(Text::VersionControlKeptButton.plain()).small(),
                )
                .on_hover_text(Text::VersionControlKeptTip.plain());
            #[cfg(test)]
            self.drawn.insert("discarded files".into(), kept.id);
            pressed.kept = kept.clicked();
            if let Some(busy) = status.and_then(|status| status.busy) {
                ui_kit::status_warning(ui, busy.text());
            }
        });
        pressed
    }

    fn changes_list(&mut self, ui: &mut egui::Ui, status: &Status, blocked: bool) {
        let chosen = self
            .chosen
            .as_ref()
            .and_then(|chosen| status.rows.iter().position(|row| row.path == *chosen));
        #[cfg(test)]
        let drawn = &mut self.drawn;
        let working = &mut self.working;
        let mut ticked = None;
        // Space ticks the chosen row, as a click on its box does.
        let space = !blocked
            && ui.memory(|memory| {
                memory.has_focus(ui.make_persistent_id("version_control_changes"))
            })
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        if let Some(row) = chosen.filter(|_| space).map(|at| &status.rows[at]) {
            ticked = Some((row, !working.ticked.contains_key(&row.path)));
        }
        let now = list(
            ui,
            "version_control_changes",
            status.rows.len(),
            chosen,
            |ui, index, selected| {
                let row = &status.rows[index];
                let response = ui
                    .horizontal(|ui| {
                        let mut tick = working.ticked.contains_key(&row.path);
                        let mark = ui
                            .add_enabled(
                                !blocked && !row.folder,
                                egui::Checkbox::without_text(&mut tick),
                            )
                            .on_hover_text(Text::VersionControlTickTip.plain());
                        ui_kit::name_control(
                            &mark,
                            egui::Role::CheckBox,
                            &format!("{} {}", Text::VersionControlTick.plain(), row.path),
                            None,
                        );
                        if mark.changed() {
                            ticked = Some((row, tick));
                        }
                        #[cfg(test)]
                        drawn.insert(format!("tick {}", row.path), mark.id);
                        let label = file_label(ui, row.kind, &row.path);
                        let count = match row.files.len() {
                            0 | 1 => String::new(),
                            count => Text::VersionControlFiles
                                .plain()
                                .replace("{count}", &count.to_string()),
                        };
                        let size = [ui.available_width(), ui.spacing().interact_size.y];
                        ui.add_sized(
                            size,
                            egui::Button::selectable(selected, label)
                                .shortcut_text(count)
                                .truncate()
                                .sense(egui::Sense::CLICK),
                        )
                    })
                    .inner;
                let name = format!("{}, {}", row.path, row.kind.label());
                ui_kit::name_control(&response, egui::Role::Button, &name, None);
                #[cfg(test)]
                drawn.insert(row.path.clone(), response.id);
                response.on_hover_ui(|ui| {
                    ui.label(format!("{}: {}", row.kind.label(), row.path));
                    if let Some(from) = &row.from {
                        ui.label(
                            Text::VersionControlMovedFrom
                                .plain()
                                .replace("{path}", from),
                        );
                    }
                    if row.stays {
                        ui.label(Text::VersionControlTakenOut.plain());
                    }
                })
            },
        );
        if let Some((row, tick)) = ticked {
            working.tick(row, tick);
        }
        if now != chosen {
            self.chosen = now.map(|now| status.rows[now].path.clone());
            self.part = 0;
        }
    }

    /// The difference of the chosen row's file, with a choice between the
    /// asset and its sidecar when both changed.
    fn difference(&mut self, ui: &mut egui::Ui, files: &[String]) {
        if files.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for (index, file) in files.iter().enumerate() {
                    let name = file.rsplit('/').next().unwrap_or(file);
                    ui.selectable_value(&mut self.part, index, name)
                        .on_hover_text(Text::VersionControlFileTip.plain());
                }
            });
        } else if let Some(file) = files.first() {
            ui.add(egui::Label::new(egui::RichText::new(file).strong()).truncate());
        }
        if let Some(file) = files.get(self.part) {
            let button = ui
                .small_button(Text::VersionControlFileHistory.plain())
                .on_hover_text(Text::VersionControlFileHistoryTip.plain());
            #[cfg(test)]
            self.drawn.insert("file history".into(), button.id);
            if button.clicked() {
                self.history.show_file(Some(file.clone()));
                self.tab = Tab::History;
            }
        }
        self.shown.ui(ui);
    }
}

impl ComponentWorkspace {
    pub(super) fn version_control_pane(&mut self, ui: &mut egui::Ui, blocked: bool) {
        // What changed outside the editor is not reported to it, so the
        // repository is read when the pane comes into view. Polls say nothing
        // about that: a hidden window has them without a frame.
        let frame = ui.ctx().cumulative_frame_nr();
        let before = self.version_control_pane.drawn_in.replace(frame);
        if before.is_none_or(|before| before + 1 < frame) {
            self.version_control.request();
            ui.ctx().request_repaint();
        }
        // Whatever else the pane shows, a commit can be stopped.
        if self.version_control_pane.commit_runs(ui) {
            self.version_control_pressed(&ui.ctx().clone(), work::Pressed::Stop);
        }
        if !self.workspace.prefs.show_version_control {
            self.version_control_pane.outcome(ui);
            let line = Text::VersionControlTurnedOff.plain();
            let action = (!blocked).then(|| Text::VersionControlTurnOn.plain());
            if ui_kit::empty_state(ui, line, action).is_some_and(|button| {
                button
                    .on_hover_text(Text::ShowVersionControlHint.plain())
                    .clicked()
            }) {
                self.workspace.prefs.show_version_control = true;
            }
            return;
        }
        let project = project_directory(&self.path).to_path_buf();
        let status = self.version_control.status().cloned();
        let pane = &mut self.version_control_pane;
        let header = pane.header(ui, status.as_deref(), self.version_control.reading());
        if header.read {
            self.version_control.request();
            self.version_control_pane.history.read_again();
        }
        if header.kept && !blocked {
            self.version_control_pressed(&ui.ctx().clone(), work::Pressed::Discarded);
        }
        let pane = &mut self.version_control_pane;
        let Some(status) = status else {
            pane.outcome(ui);
            let line = match self.version_control.failure() {
                Some(failure) => failure.text(),
                None => Text::VersionControlReading.plain().to_owned(),
            };
            ui_kit::empty_state(ui, &line, None);
            return;
        };
        if pane.tab == Tab::History {
            pane.outcome(ui);
            let git = self.version_control.git.as_ref();
            pane.history.ui(ui, git, &project, status.head.as_deref());
            return;
        }
        if status.rows.is_empty() && !pane.working.running() {
            pane.outcome(ui);
            ui_kit::empty_state(ui, Text::VersionControlClean.plain(), None);
            return;
        }
        let files = pane
            .chosen
            .as_ref()
            .and_then(|chosen| status.rows.iter().find(|row| row.path == *chosen))
            .map(|row| subjects(&status, row))
            .unwrap_or_default();
        pane.part = pane.part.min(files.len().saturating_sub(1));
        pane.shown.want(
            ui.ctx(),
            self.version_control.git.as_ref(),
            &project,
            files.get(pane.part).cloned(),
            self.version_control.reads(),
        );
        pane.shown.poll(ui.ctx());
        let names: Vec<String> = files.into_iter().map(|file| file.path).collect();
        let mut pressed = None;
        side_panel("version_control_list", ui.available_size()).show(ui, |ui| {
            egui::Panel::bottom("version_control_footer")
                .resizable(false)
                .show(ui, |ui| {
                    pressed = pane.footer(ui, &status, blocked);
                });
            pane.changes_list(ui, &status, blocked);
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)))
            .show(ui, |ui| pane.difference(ui, &names));
        if let Some(pressed) = pressed {
            self.version_control_pressed(&ui.ctx().clone(), pressed);
        }
    }

    /// The repository was read: a tick on a row that is gone goes too.
    pub(super) fn listed_changes_changed(&mut self) {
        if let Some(status) = self.version_control.status().cloned() {
            self.version_control_pane.working.keep_listed(&status);
        }
    }
}

#[cfg(test)]
#[path = "version_control_pane_tests.rs"]
mod tests;
