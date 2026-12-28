//! Inspector search (P5B-260). While a search is on, each property row
//! asks [`visibility`] with its label. A row the search hides is still
//! drawn, invisibly and taking no space, so its edits, its widget IDs and
//! the IDs of every row after it stay as they are. A card shows when its
//! title matches (then all its rows show) or when one of its rows matched
//! on the last frame; it repaints at once when that answer changes.
//!
//! The property row helpers in this kit decide for their callers. A widget
//! drawn without them is shown in any card that is shown: hiding it would
//! need its label, which only the caller knows.
use eframe::egui;
use std::sync::Arc;

#[derive(Clone)]
struct Scope {
    /// Lowercase search text.
    query: Arc<str>,
    /// The enclosing card's title matched: every row shows.
    show_all: bool,
}

#[derive(Clone, Copy, Default)]
struct Tally {
    /// Rows asked, and rows that matched, since the tally was reset.
    asked: u32,
    matched: u32,
}

fn scope_id() -> egui::Id {
    egui::Id::unique("ui-kit-filter-scope")
}

fn tally_id() -> egui::Id {
    egui::Id::unique("ui-kit-filter-tally")
}

fn card_record(id: egui::Id) -> egui::Id {
    id.with("ui-kit-filter-card")
}

fn contains(label: &str, query: &str) -> bool {
    if label.is_ascii() && query.is_ascii() {
        let (label, query) = (label.as_bytes(), query.as_bytes());
        return query.is_empty()
            || label
                .windows(query.len())
                .any(|window| window.eq_ignore_ascii_case(query));
    }
    label.to_lowercase().contains(query)
}

fn scope(ctx: &egui::Context) -> Option<Scope> {
    ctx.data(|data| data.get_temp::<Scope>(scope_id()))
}

/// Restores the enclosing search state when the Inspector or a card ends.
pub struct Guard {
    ctx: Option<egui::Context>,
    previous: Option<Scope>,
    tally: Tally,
}

impl Guard {
    fn restore(&mut self) -> Option<Tally> {
        let ctx = self.ctx.take()?;
        ctx.data_mut(|data| {
            let inner = data.get_temp::<Tally>(tally_id()).unwrap_or_default();
            match self.previous.take() {
                Some(previous) => {
                    data.insert_temp(scope_id(), previous);
                }
                None => data.remove::<Scope>(scope_id()),
            }
            data.insert_temp(tally_id(), self.tally);
            Some(inner)
        })
    }

    /// End the search: whether any row matched.
    pub fn finish(mut self) -> bool {
        self.restore().is_some_and(|tally| tally.matched > 0)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Filter the rows drawn until the guard drops. Text that is empty after
/// trimming filters nothing.
pub fn begin(ui: &egui::Ui, query: &str) -> Guard {
    let query = query.trim();
    if query.is_empty() {
        return Guard {
            ctx: None,
            previous: None,
            tally: Tally::default(),
        };
    }
    let scope = Scope {
        query: query.to_lowercase().into(),
        show_all: false,
    };
    enter(ui.ctx(), scope)
}

fn enter(ctx: &egui::Context, scope: Scope) -> Guard {
    let (previous, tally) = ctx.data_mut(|data| {
        let previous = data.get_temp::<Scope>(scope_id());
        let tally = data.get_temp::<Tally>(tally_id()).unwrap_or_default();
        data.insert_temp(scope_id(), scope);
        data.insert_temp(tally_id(), Tally::default());
        (previous, tally)
    });
    Guard {
        ctx: Some(ctx.clone()),
        previous,
        tally,
    }
}

/// Whether a search is filtering what is drawn now.
pub fn searching(ctx: &egui::Context) -> bool {
    scope(ctx).is_some()
}

/// `None` with no search; otherwise whether the row labelled `label` shows.
pub fn visibility(ui: &egui::Ui, label: &str) -> Option<bool> {
    let scope = scope(ui.ctx())?;
    let shown = scope.show_all || contains(label, &scope.query);
    ui.data_mut(|data| {
        let tally = data.get_temp_mut_or_default::<Tally>(tally_id());
        tally.asked += 1;
        tally.matched += u32::from(shown);
    });
    Some(shown)
}

/// Draw a row the search hides: invisibly, taking no space, with the same
/// child ID a shown row (`ui.scope` or `ui.horizontal`) would get, so the
/// rows after it keep theirs.
pub fn hidden<R>(
    ui: &mut egui::Ui,
    layout: egui::Layout,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut child = ui.new_child(egui::UiBuilder::new().layout(layout).invisible());
    add(&mut child)
}

/// One row the kit's helpers do not draw, such as a labelled check box:
/// drawn as is with no search, in a scope when the search shows it, and
/// hidden otherwise.
pub fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    match visibility(ui, label) {
        None => add(ui),
        Some(true) => ui.scope(add).inner,
        Some(false) => {
            let layout = *ui.layout();
            hidden(ui, layout, add)
        }
    }
}

/// The search state of one Inspector card.
pub struct Card {
    record: egui::Id,
    query: Option<Arc<str>>,
    shown: bool,
    guard: Option<Guard>,
}

/// Start a card with title `title`; `id` must be stable for the card.
pub fn card(ui: &egui::Ui, id: egui::Id, title: &str) -> Card {
    let record = card_record(id);
    let Some(scope) = scope(ui.ctx()) else {
        return Card {
            record,
            query: None,
            shown: true,
            guard: None,
        };
    };
    let title_matched = contains(title, &scope.query);
    let last = ui.data(|data| data.get_temp::<(Arc<str>, bool)>(record));
    let shown = title_matched || last.is_some_and(|(_, matched)| matched);
    let guard = enter(
        ui.ctx(),
        Scope {
            query: scope.query.clone(),
            show_all: title_matched,
        },
    );
    if title_matched {
        // The title counts as the card's match.
        ui.data_mut(|data| data.get_temp_mut_or_default::<Tally>(tally_id()).matched += 1);
    }
    Card {
        record,
        query: Some(scope.query),
        shown,
        guard: Some(guard),
    }
}

impl Card {
    /// Whether to draw the card where it can be seen. Always true with no
    /// search.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// Whether a search is on: the card's body draws open.
    pub fn searching(&self) -> bool {
        self.query.is_some()
    }

    /// Remember whether a row matched, for the next frame, and repaint if
    /// that changes whether the card shows.
    pub fn end(mut self, ui: &egui::Ui) {
        let (Some(query), Some(guard)) = (self.query.take(), self.guard.take()) else {
            return;
        };
        let tally = {
            let mut guard = guard;
            guard.restore().unwrap_or_default()
        };
        let matched = tally.matched > 0;
        let same_query = ui
            .data(|data| data.get_temp::<(Arc<str>, bool)>(self.record))
            .is_some_and(|(last, _)| last == query);
        // A collapsed body that has not opened yet asks nothing: keep the
        // answer for this text until it does.
        if tally.asked > 0 || matched || !same_query {
            ui.data_mut(|data| data.insert_temp(self.record, (query, matched)));
            if matched != self.shown {
                ui.ctx().request_repaint();
            }
        }
        if matched {
            ui.data_mut(|data| data.get_temp_mut_or_default::<Tally>(tally_id()).matched += 1);
        }
    }
}

/// Show a collapsing card open while a search is on, without changing the
/// open state it returns to. Call before the body; pass the result to
/// [`restore_open`] after it.
pub fn open_while_searching<H>(
    card: &Card,
    header: &mut egui::collapsing_header::HeaderResponse<'_, H>,
) -> Option<bool> {
    card.searching().then(|| {
        let was_open = header.is_open();
        header.set_open(true);
        was_open
    })
}

/// Put back the open state a search set aside. A click on the toggle while
/// searching flips the remembered state.
pub fn restore_open(ctx: &egui::Context, id: egui::Id, was_open: Option<bool>, toggled: bool) {
    let Some(was_open) = was_open else {
        return;
    };
    if let Some(mut state) = egui::collapsing_header::CollapsingState::load(ctx, id) {
        state.set_open(was_open != toggled);
        state.store(ctx);
    }
}

/// A card drawn with a `Frame`: hidden by the search when no row matches.
pub fn frame_card<R>(
    ui: &mut egui::Ui,
    frame: egui::Frame,
    id: egui::Id,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let card = card(ui, id, title);
    let mut prepared = frame.begin(ui);
    if !card.shown() {
        prepared.content_ui.set_invisible();
    }
    let inner = add(&mut prepared.content_ui);
    if card.shown() {
        prepared.end(ui);
    } else {
        // `end` would take one ID; take it without the space.
        ui.skip_ahead_auto_ids(1);
    }
    card.end(ui);
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_ignores_case_in_any_script() {
        assert!(contains("Mass", "mas"));
        assert!(contains("Linear Damping", "r d"));
        assert!(!contains("Mass", "mx"));
        assert!(contains("Größe", "grö"));
        assert!(contains("anything", ""));
    }

    /// A hidden row keeps the IDs of the rows after it, so a field after a
    /// hidden row keeps its focus and half-typed text.
    #[test]
    fn a_hidden_row_leaves_later_ids_alone() {
        let ctx = egui::Context::default();
        let mut ids = Vec::new();
        for query in ["a", "zzz"] {
            let mut last = None;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let _search = begin(ui, query);
                for label in ["Alpha", "Beta", "Gamma"] {
                    crate::ui_kit::property_row(ui, label, |ui| {
                        ui.text_edit_singleline(&mut String::new());
                    });
                }
                row(ui, "Delta", |ui| ui.label("Delta"));
                last = Some(ui.text_edit_singleline(&mut String::new()).id);
            });
            output.textures_delta.clear();
            ids.push(last.unwrap());
        }
        assert_eq!(ids[0], ids[1]);
    }
}
