//! Asset labels: the search terms and filter in Assets, and the label
//! controls in the asset Inspector.
use super::asset_panel::Browser;
use crate::scene_editor::project_assets::AssetLabels;
#[cfg(any(target_os = "linux", windows))]
use crate::strings::Text;
#[cfg(any(target_os = "linux", windows))]
use eframe::egui;
use rot_assets::label_key;
use std::collections::BTreeMap;

/// What a search asks for: text as before, and any `label:` terms.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Query {
    /// The rest of the search, trimmed and in lower case.
    pub(super) text: String,
    /// Labels an asset must have, as they compare.
    labels: Vec<String>,
    /// A bare `label:`: any label will do.
    any: bool,
}

impl Query {
    /// Read `label:enemy` and `label:"red brick"` out of a search. They count
    /// at the start of a word, so other text still searches as it is.
    pub(super) fn parse(search: &str) -> Self {
        const TERM: &str = "label:";
        let mut query = Self::default();
        let mut text = String::new();
        let mut rest = search;
        let mut word_start = true;
        while let Some(next) = rest.chars().next() {
            let term = rest
                .get(..TERM.len())
                .filter(|word| word_start && word.eq_ignore_ascii_case(TERM));
            if term.is_none() {
                text.push(next);
                word_start = next.is_whitespace();
                rest = &rest[next.len_utf8()..];
                continue;
            }
            rest = &rest[TERM.len()..];
            let (label, after) = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
                None => rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())),
            };
            match label_key(label) {
                label if label.is_empty() => query.any = true,
                label => query.labels.push(label),
            }
            rest = after;
            word_start = true;
        }
        query.text = text.trim().to_lowercase();
        query
    }

    /// Nothing to search for: Assets shows a folder.
    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && !self.any && self.labels.is_empty()
    }

    /// Also ask for the label the filter names.
    pub(super) fn with_filter(mut self, label: Option<&str>) -> Self {
        self.labels.extend(label.map(str::to_owned));
        self
    }

    pub(super) fn matches(&self, searchable: &str, labels: &[String]) -> bool {
        searchable.contains(&self.text)
            && (!self.any || !labels.is_empty())
            && self
                .labels
                .iter()
                .all(|wanted| labels.iter().any(|label| label_key(label) == *wanted))
    }
}

/// The project's labels, by how they compare: how each is written, and how
/// many assets have it.
pub(super) type LabelNames = BTreeMap<String, (String, usize)>;

/// The label being typed for one selection.
#[derive(Default)]
pub(super) struct LabelDraft {
    text: String,
    error: Option<String>,
    /// The selection the text is for.
    assets: Vec<String>,
}

impl Browser {
    /// Take the labels of the next refresh.
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    pub(super) fn set_labels(&mut self, labels: AssetLabels) {
        let mut names = LabelNames::new();
        for label in labels.values().flatten() {
            names
                .entry(label_key(label))
                .or_insert_with(|| (label.clone(), 0))
                .1 += 1;
        }
        // A filter for a label nobody has any more would show nothing.
        if self
            .label_filter
            .as_ref()
            .is_some_and(|label| !names.contains_key(label))
        {
            self.label_filter = None;
        }
        self.label_names = names;
        self.labels = labels;
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn label_draft_text(&self) -> &str {
        &self.label_draft.text
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn label_draft_error(&self) -> Option<&str> {
        self.label_draft.error.as_deref()
    }

    pub(super) fn labels_of(&self, id: &str) -> &[String] {
        self.labels.get(id).map_or(&[], Vec::as_slice)
    }
}

/// Labels on a selection of `total` assets, in order, with how many of them
/// have each.
#[cfg(any(target_os = "linux", windows))]
fn shared_labels<'a>(assets: impl Iterator<Item = &'a [String]>) -> LabelNames {
    let mut shared = LabelNames::new();
    for label in assets.flatten() {
        shared
            .entry(label_key(label))
            .or_insert_with(|| (label.clone(), 0))
            .1 += 1;
    }
    shared
}

#[cfg(any(target_os = "linux", windows))]
enum LabelChange {
    Add(String),
    Remove(String),
}

/// Suggestions shown under the field.
#[cfg(any(target_os = "linux", windows))]
const SUGGESTIONS: usize = 6;

#[cfg(any(target_os = "linux", windows))]
impl super::ComponentWorkspace {
    /// The labels of the selected assets, with controls to add and remove.
    pub(super) fn asset_label_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let ids = self.asset_browser.selected_ids();
        if !ids.is_empty() {
            self.labels_of_assets(ui, &ids, blocked);
        }
    }

    pub(super) fn labels_of_assets(&mut self, ui: &mut egui::Ui, ids: &[String], blocked: bool) {
        use rot_assets::MAX_LABEL_BYTES;
        let labelled = self.asset_browser.can_label(ids);
        let busy = blocked
            || !labelled
            || self.prefab_stage.is_some()
            || self.asset_import_busy()
            || self.authored_edit_pending();
        let total = ids.len();
        let shared = shared_labels(ids.iter().map(|id| self.asset_browser.labels_of(id)));
        if self.asset_browser.label_draft.assets != ids {
            self.asset_browser.label_draft = LabelDraft {
                assets: ids.to_vec(),
                ..Default::default()
            };
        }
        let mut change = None;
        let named = |text: Text, label: &str| text.plain().replace("{label}", label);
        ui.separator();
        ui.strong(Text::AssetLabels.plain());
        if !labelled {
            ui.label(Text::AssetLabelsUnavailable.plain());
            return;
        }
        ui.add_enabled_ui(!busy, |ui| {
            if !shared.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (label, count) in shared.values() {
                        ui.push_id(label, |ui| {
                            // One label and its buttons stay on one line.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if *count == total {
                                    ui.label(label);
                                } else {
                                    ui.weak(
                                        named(Text::AssetLabelSome, label)
                                            .replace("{count}", &count.to_string())
                                            .replace("{total}", &total.to_string()),
                                    );
                                    let add = named(Text::AssetLabelAddNamed, label);
                                    if crate::ui_kit::icon_button(ui, "+", &add, None, false)
                                        .clicked()
                                    {
                                        change = Some(LabelChange::Add(label.clone()));
                                    }
                                }
                                let remove = named(Text::AssetLabelRemoveNamed, label);
                                if crate::ui_kit::icon_button(ui, "×", &remove, None, false)
                                    .clicked()
                                {
                                    change = Some(LabelChange::Remove(label.clone()));
                                }
                            });
                        });
                    }
                });
            }
            let draft = &mut self.asset_browser.label_draft;
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut draft.text)
                        .id_salt("asset_label_field")
                        .hint_text(Text::AssetLabelAdd.plain())
                        .char_limit(MAX_LABEL_BYTES)
                        .desired_width(120.0),
                );
                crate::ui_kit::name_control(
                    &field,
                    egui::Role::TextInput,
                    Text::AssetLabelAdd.plain(),
                    Some(&draft.text),
                );
                if field.changed() {
                    draft.error = None;
                }
                let entered =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let field = field.on_hover_text(Text::AssetLabelAddTip.plain());
                let add = ui
                    .add_enabled(
                        !draft.text.trim().is_empty(),
                        egui::Button::new(Text::AssetLabelAddButton.plain()),
                    )
                    .on_hover_text(Text::AssetLabelAddTip.plain())
                    .on_disabled_hover_text(Text::AssetLabelAddTip.plain());
                if (entered || add.clicked()) && !draft.text.trim().is_empty() {
                    change = Some(LabelChange::Add(draft.text.trim().to_owned()));
                    // The next label can be typed straight away.
                    field.request_focus();
                }
            });
            let typed = label_key(&draft.text);
            let mut suggestions: Vec<_> = self
                .asset_browser
                .label_names
                .iter()
                .filter(|(key, _)| {
                    key.contains(&typed) && shared.get(*key).is_none_or(|(_, count)| *count < total)
                })
                .map(|(_, name)| name)
                .collect();
            // The most used first; equal ones stay in order.
            suggestions.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            suggestions.truncate(SUGGESTIONS);
            if !suggestions.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (label, _) in suggestions {
                        let name = named(Text::AssetLabelAddNamed, label);
                        let button = ui.small_button(label);
                        crate::ui_kit::name_control(&button, egui::Role::Button, &name, None);
                        if button.on_hover_text(&name).clicked() {
                            change = Some(LabelChange::Add(label.clone()));
                        }
                    }
                });
            }
        });
        if let Some(change) = change {
            self.change_labels(ids, &change);
        }
        if let Some(error) = &self.asset_browser.label_draft.error {
            ui.colored_label(crate::editor_theme::colors(ui).error, error);
        }
    }

    /// Add or remove one label on every asset in `ids`, or on none.
    fn change_labels(&mut self, ids: &[String], change: &LabelChange) {
        match self.label_edits(ids, change) {
            Ok(edits) => {
                self.asset_browser.label_draft.error = None;
                if matches!(change, LabelChange::Add(_)) {
                    self.asset_browser.label_draft.text.clear();
                }
                self.queue_import_edits(Text::AssetLabels, edits);
            }
            Err(error) => self.asset_browser.label_draft.error = Some(error),
        }
    }

    fn label_edits(
        &self,
        ids: &[String],
        change: &LabelChange,
    ) -> Result<Vec<rot_assets::ImportEdit>, String> {
        use rot_assets::{normalize_labels, ImportEdit, ImportValue, MAX_LABELS};
        ids.iter()
            .map(|id| {
                let before = self.asset_browser.labels_of(id).to_vec();
                let mut after = before.clone();
                let source = self
                    .asset_browser
                    .row_source_for(id)
                    .ok_or_else(|| Text::AssetLabelsUnavailable.plain().to_owned())?;
                match change {
                    LabelChange::Add(label) => {
                        // Check what was typed before the count.
                        normalize_labels([label.as_str()]).map_err(|error| error.to_string())?;
                        let has = before.iter().any(|old| label_key(old) == label_key(label));
                        if !has && before.len() == MAX_LABELS {
                            let name = std::path::Path::new(&source).file_name();
                            return Err(Text::AssetLabelsFull.plain().replace(
                                "{asset}",
                                &name.map_or(source.clone().into(), |name| name.to_string_lossy()),
                            ));
                        }
                        after.push(label.clone());
                    }
                    LabelChange::Remove(label) => {
                        after.retain(|old| label_key(old) != label_key(label));
                    }
                }
                Ok(ImportEdit {
                    id: id.clone(),
                    source,
                    before: ImportValue::Labels(before),
                    after: ImportValue::Labels(
                        normalize_labels(after.iter().map(String::as_str))
                            .map_err(|error| error.to_string())?,
                    ),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_terms_leave_the_rest_of_a_search_as_it_was() {
        let query = |search| Query::parse(search);
        // Without a term the text is what Assets always searched for.
        for search in ["  Red Brick ", "mylabel:enemy", "labels", "a:b"] {
            let parsed = query(search);
            assert_eq!(parsed.text, search.trim().to_lowercase());
            assert!(parsed.labels.is_empty() && !parsed.any);
        }
        assert!(query("  ").is_empty());
        let parsed = query("crate LABEL:Enemy label:\"Red Brick\" .png");
        assert_eq!(parsed.text, "crate   .png");
        assert_eq!(parsed.labels, ["enemy", "red brick"]);
        assert_eq!(query("label:ÄRGER").labels, ["ärger"]);
        // An open quote runs to the end while it is being typed.
        assert_eq!(query("label:\"red br").labels, ["red br"]);

        let labels = ["Enemy".to_owned(), "Red Brick".to_owned()];
        let found = |search, labels: &[String]| query(search).matches("assets/crate.png", labels);
        assert!(found("label:enemy", &labels));
        assert!(found("crate label:enemy label:\"red brick\"", &labels));
        // A label matches whole, and every term has to match.
        assert!(!found("label:ene", &labels));
        assert!(!found("label:enemy label:tree", &labels));
        assert!(!found("barrel label:enemy", &labels));
        // A bare term finds anything labelled.
        assert!(found("label:", &labels));
        assert!(!found("label:", &[]));
        assert!(!query("label:").is_empty());
        assert!(!query("").with_filter(Some("enemy")).matches("", &[]));
    }
}
