//! Name, stable-ID, component type and tag lookup in v23 Hierarchy order.
use super::ComponentWorkspace;
use crate::{
    strings::Text,
    ui_kit::{
        self,
        tokens::{CONTROL_HEIGHT, MIN_HIT, ROW_HEIGHT, SPACE_XXS},
    },
};
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentScene, ObjectNode, SceneFolders};
use std::collections::HashMap;
use std::sync::OnceLock;

const MAX_PARENTS: usize = 4;
const TYPE_TOKEN: &str = "t:";
const TAG_TOKEN: &str = "tag:";

/// The Inspector name of a component, as Add Component shows it.
fn creator_name(component: &Component) -> &'static str {
    crate::scene_editor::component_inspector::component_label(component).plain()
}

/// A type name as typed after `t:`: lowercase, no spaces.
fn type_key(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Lowercase key and creator name of every component type that Add
/// Component offers.
fn creator_keys() -> &'static [(String, &'static str)] {
    static KEYS: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
    KEYS.get_or_init(|| {
        addable_components()
            .map(|component| {
                let name = creator_name(&component);
                (type_key(name), name)
            })
            .collect()
    })
}

fn addable_components() -> impl Iterator<Item = Component> {
    use crate::scene_editor::component_inspector::AddComponent as A;
    [
        A::AudioSource,
        A::AudioListener,
        A::ParticleSystem,
        A::SpriteRenderer,
        A::Tilemap,
        A::Water,
        A::Decal,
        A::LensFlare,
        A::Light2d,
        A::LineRenderer,
        A::TrailRenderer,
        A::TwoBoneIk,
        A::LookAt,
        A::Vehicle,
        A::UiCanvas,
        A::UiRect,
        A::UiText,
        A::UiImage,
        A::UiButton,
        A::UiSlider,
        A::UiToggle,
        A::UiInputField,
        A::UiLayout,
        A::UiDropdown,
        A::UiOnScreenControl,
        A::NavAgent,
        A::NavLink,
        A::NavArea,
        A::NavObstacle,
        A::AiController,
        A::BehaviorTree,
        A::NetSync,
        A::Timeline,
        A::AnimationPlayer,
        A::KeepAcrossScenes,
        A::MeshRenderer,
        A::Foliage,
        A::Collider,
        A::RigidBody,
        A::Joint,
        A::CharacterController,
        A::Camera,
        A::Light,
        A::DirectionalLight,
        A::SpotLight,
        A::AreaLight,
        A::ReflectionProbe,
        A::LightProbe,
        A::LightProbeVolume,
        A::AudioReverbZone,
        A::PostProcessVolume,
        A::CameraArea,
        A::ForceVolume,
        A::WindZone,
        A::Breakable,
        A::Path,
        A::PathMesh,
        A::TargetGroup,
        A::WorldPart,
    ]
    .into_iter()
    .map(|kind| kind.instance(String::new()).kind)
}

/// Whether some component type starts with `value`, by wire name
/// (`point` never, `light` yes) or by creator name without spaces.
fn known_type(value: &str) -> bool {
    rot_scene::component_catalog::COMPONENT_TYPES
        .iter()
        .any(|wire| wire.starts_with(value))
        || creator_keys().iter().any(|(key, _)| key.starts_with(value))
}

/// A search split into its `t:` and `tag:` tokens and the remaining text.
/// A `t:` word that no component type starts with stays plain text, so a
/// name that contains `t:` is still found.
#[derive(Debug, Default, PartialEq)]
struct Query {
    text: String,
    types: Vec<String>,
    tags: Vec<String>,
}

impl Query {
    fn parse(query: &str) -> Self {
        let mut parsed = Self::default();
        let mut words = Vec::new();
        for word in query.split_whitespace() {
            let lower = word.to_lowercase();
            if let Some(value) = lower
                .strip_prefix(TYPE_TOKEN)
                .filter(|value| !value.is_empty() && known_type(value))
            {
                parsed.types.push(value.to_owned());
            } else if let Some(value) = lower
                .strip_prefix(TAG_TOKEN)
                .filter(|value| !value.is_empty())
            {
                parsed.tags.push(value.to_owned());
            } else {
                words.push(lower);
            }
        }
        parsed.text = words.join(" ");
        parsed
    }
}

/// The query's last `t:` token, as the filter menu shows it: the creator
/// name it spells out, or the typed value.
fn type_filter(query: &str) -> Option<String> {
    let value = Query::parse(query).types.pop()?;
    Some(
        creator_keys()
            .iter()
            .find(|(key, _)| *key == value)
            .map_or(value, |(_, name)| (*name).to_owned()),
    )
}

/// The query with its type tokens replaced by `t:<name>`, or removed.
fn with_type_filter(query: &str, name: Option<&str>) -> String {
    let mut words: Vec<String> = query
        .split_whitespace()
        .filter(|word| {
            let lower = word.to_lowercase();
            !lower
                .strip_prefix(TYPE_TOKEN)
                .is_some_and(|value| !value.is_empty() && known_type(value))
        })
        .map(str::to_owned)
        .collect();
    if let Some(name) = name {
        words.push(format!("{TYPE_TOKEN}{}", name.replace(' ', "")));
    }
    words.join(" ")
}

struct Entry {
    index: usize,
    name: String,
    id: String,
    tags: Vec<String>,
    kinds: Vec<u16>,
}

#[derive(Default)]
pub(super) struct SearchIndex {
    revision: Option<u64>,
    entries: Vec<Entry>,
    /// Wire name and creator key of each component kind in the scene.
    kinds: Vec<(&'static str, String)>,
}

impl SearchIndex {
    fn update(&mut self, revision: u64, rows: &[(usize, usize)], objects: &[ObjectNode]) {
        if self.revision == Some(revision) {
            return;
        }
        let mut lookup: HashMap<(&'static str, &'static str), u16> = HashMap::new();
        self.kinds.clear();
        let kinds = &mut self.kinds;
        self.entries = rows
            .iter()
            .map(|&(index, _)| {
                let object = &objects[index];
                let mut object_kinds = Vec::new();
                for component in &object.components {
                    let wire = rot_scene::timeline_property::component_type(&component.kind);
                    let creator = creator_name(&component.kind);
                    let kind = *lookup.entry((wire, creator)).or_insert_with(|| {
                        kinds.push((wire, type_key(creator)));
                        (kinds.len() - 1) as u16
                    });
                    if !object_kinds.contains(&kind) {
                        object_kinds.push(kind);
                    }
                }
                Entry {
                    index,
                    name: object.name.to_lowercase(),
                    id: object.id.to_ascii_lowercase(),
                    tags: object.tags.iter().map(|tag| tag.to_lowercase()).collect(),
                    kinds: object_kinds,
                }
            })
            .collect();
        self.revision = Some(revision);
    }

    fn matches(&self, query: &str) -> impl Iterator<Item = usize> + '_ {
        let query = Query::parse(query);
        // For each type token, which of the scene's component kinds it names.
        let types: Vec<Vec<bool>> = query
            .types
            .iter()
            .map(|value| {
                self.kinds
                    .iter()
                    .map(|(wire, creator)| wire.starts_with(value) || creator.starts_with(value))
                    .collect()
            })
            .collect();
        self.entries.iter().filter_map(move |entry| {
            let text = query.text.is_empty()
                || entry.name.contains(&query.text)
                || entry.id.contains(&query.text);
            let typed = types
                .iter()
                .all(|kinds| entry.kinds.iter().any(|&kind| kinds[usize::from(kind)]));
            let tagged = query.tags.iter().all(|tag| entry.tags.contains(tag));
            (text && typed && tagged).then_some(entry.index)
        })
    }
}

/// The creator names of the component types in the scene, sorted.
fn scene_type_names(objects: &[ObjectNode]) -> Vec<&'static str> {
    let mut names: Vec<_> = objects
        .iter()
        .flat_map(|object| &object.components)
        .map(|component| creator_name(&component.kind))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    names.sort_unstable_by_key(|name| name.to_lowercase());
    names
}

/// The scene's folders whose name holds the words of `query`. A search by
/// type or tag finds objects only.
fn folders_named(query: &str, folders: &SceneFolders) -> Vec<usize> {
    let query = Query::parse(query);
    if query.text.is_empty() || !query.types.is_empty() || !query.tags.is_empty() {
        return Vec::new();
    }
    let folders = folders.list.iter().enumerate();
    folders
        .filter(|(_, folder)| folder.name.to_lowercase().contains(&query.text))
        .map(|(index, _)| index)
        .collect()
}

/// The names above an object: the folders it is in, then its parents. At
/// most four, the nearest.
fn place_for<'a>(
    index: usize,
    scene: &'a ComponentScene,
    parents: &[Option<usize>],
) -> (Vec<&'a str>, bool) {
    let (names, truncated) = parents_for(index, &scene.objects, parents);
    let mut root = index;
    while let Some(parent) = parents[root] {
        root = parent;
    }
    let folder = scene.folders.folder_of(&scene.objects[root].id);
    match folder {
        Some(folder) if !truncated => {
            let mut path = scene.folders.path(folder);
            path.extend(names);
            nearest(path)
        }
        _ => (names, truncated),
    }
}

fn nearest(mut path: Vec<&str>) -> (Vec<&str>, bool) {
    let over = path.len().saturating_sub(MAX_PARENTS);
    path.drain(..over);
    (path, over > 0)
}

fn parents_for<'a>(
    index: usize,
    objects: &'a [ObjectNode],
    parents: &[Option<usize>],
) -> (Vec<&'a str>, bool) {
    let mut path = Vec::new();
    let mut parent = parents[index];
    while let Some(index) = parent {
        if path.len() == MAX_PARENTS {
            break;
        }
        path.push(objects[index].name.as_str());
        parent = parents[index];
    }
    path.reverse();
    (path, parent.is_some())
}

#[derive(Default)]
pub(super) struct Search {
    pub(super) query: String,
    revision: Option<u64>,
    pub(super) results: Vec<usize>,
    /// Matching folders, listed before `results`.
    pub(super) folder_results: Vec<usize>,
    /// Matching objects only the running game has: running-scene indices
    /// listed after `results`.
    pub(super) runtime_results: Vec<usize>,
    runtime_generation: Option<u64>,
    runtime_index: SearchIndex,
    /// The query the results are for.
    searched: String,
    active: usize,
    focused_control: Option<egui::Id>,
    pub(super) focus_requested: bool,
    /// The type menu's entries and the revision they were read at.
    menu_types: Option<(u64, Vec<&'static str>)>,
    /// The results are in Name order (P5B-260).
    by_name: bool,
}

impl Search {
    pub(super) fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.query.clear();
        self.results.clear();
        self.folder_results.clear();
        self.runtime_results.clear();
        self.active = 0;
        self.focused_control = None;
    }
}

impl ComponentWorkspace {
    pub(super) fn select_and_reveal_hierarchy(&mut self, id: String, ctx: &egui::Context) {
        self.hierarchy_search.clear();
        self.hierarchy_search.focus_requested = false;
        self.hierarchy_search_reveal = Some(id.clone());
        self.select(Some(id));
        ctx.request_repaint();
    }

    /// Only the pin adopted with this document can request a reveal.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn reveal_after_open(
        &mut self,
        pin: &crate::scene_editor::project_startup::ScenePin,
    ) {
        let Some(object) = pin.search_selection() else {
            return;
        };
        if self
            .session
            .scene()
            .objects
            .iter()
            .any(|item| item.id == object)
        {
            self.hierarchy_search.clear();
            self.hierarchy_search_reveal = Some(object.to_owned());
            self.select(Some(object.to_owned()));
        }
    }

    /// A nonempty search replaces the visible tree without changing its state.
    pub(super) fn show_hierarchy_search(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
        popup_was_open: bool,
    ) -> bool {
        let input_id = ui.make_persistent_id("hierarchy_search_input");
        let previously_rendered_focus = self.hierarchy_search.focused_control.take();
        let (focused_before, owns_escape) = ui.memory(|memory| {
            let focused = memory.focused();
            let owns_escape = match focused {
                Some(id) => id == input_id || previously_rendered_focus == Some(id),
                None => {
                    memory.had_focus_last_frame(input_id)
                        || previously_rendered_focus
                            .is_some_and(|id| memory.had_focus_last_frame(id))
                }
            };
            (focused == Some(input_id), owns_escape)
        });
        let escape = !blocked
            && self.hierarchy_search.is_active()
            && owns_escape
            && !popup_was_open
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let (up, down, enter) = if !blocked && focused_before && self.hierarchy_search.is_active() {
            ui.input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                )
            })
        } else {
            (false, false, false)
        };
        if escape {
            self.hierarchy_search.clear();
            ui.memory_mut(|memory| {
                memory.surrender_focus(input_id);
                if let Some(id) = previously_rendered_focus {
                    memory.surrender_focus(id);
                }
            });
        }
        let revision = self.session.revision();
        let (edit, filter_changed) = ui
            .add_enabled_ui(!blocked, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_XXS;
                    // With no type chosen the menu is only as wide as its
                    // "Type" label, so the box keeps its hint in a narrow pane.
                    let combo_width = if type_filter(&self.hierarchy_search.query).is_some() {
                        (ui.available_width() * 0.4).clamp(92.0, 120.0)
                    } else {
                        64.0
                    };
                    let (_, icon) = ui.allocate_space(egui::vec2(14.0, CONTROL_HEIGHT));
                    let center = icon.center() - egui::vec2(1.0, 1.0);
                    let stroke = egui::Stroke::new(1.25, ui.visuals().weak_text_color());
                    ui.painter().circle_stroke(center, 3.5, stroke);
                    ui.painter().line_segment(
                        [center + egui::vec2(2.5, 2.5), center + egui::vec2(5.5, 5.5)],
                        stroke,
                    );
                    let clear_width = if self.hierarchy_search.query.is_empty() {
                        0.0
                    } else {
                        MIN_HIT + SPACE_XXS
                    };
                    let edit = ui.add_sized(
                        [
                            (ui.available_width() - clear_width - combo_width - SPACE_XXS)
                                .max(16.0),
                            CONTROL_HEIGHT,
                        ],
                        egui::TextEdit::singleline(&mut self.hierarchy_search.query)
                            .id(input_id)
                            .hint_text(Text::LabelFindObjects.plain())
                            .char_limit(128),
                    );
                    edit.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::TextInput,
                            !blocked,
                            Text::LabelFindObjects.plain(),
                        )
                    });
                    let edit = edit.on_hover_text(Text::HierarchySearchTip.plain());
                    if !self.hierarchy_search.query.is_empty() {
                        let clear =
                            ui_kit::icon_button(ui, "×", Text::ClearSearch.plain(), None, false);
                        if clear.clicked() {
                            self.hierarchy_search.clear();
                            edit.request_focus();
                        } else if !blocked && ui.memory(|memory| memory.has_focus(clear.id)) {
                            self.hierarchy_search.focused_control = Some(clear.id);
                        }
                    }
                    if !blocked && std::mem::take(&mut self.hierarchy_search.focus_requested) {
                        edit.request_focus();
                    }
                    let search = &mut self.hierarchy_search;
                    let objects = &self.session.scene().objects;
                    let focus = crate::scene_editor::combo_focus::ComboFocus::capture(
                        ui,
                        "hierarchy_type_filter",
                    );
                    let current = type_filter(&search.query);
                    let current_key = current.as_deref().map(type_key);
                    let shown = current
                        .clone()
                        .unwrap_or_else(|| Text::AssetType.plain().to_owned());
                    let mut chosen = None;
                    let menu = &mut search.menu_types;
                    let combo = egui::ComboBox::from_id_salt("hierarchy_type_filter")
                        .selected_text(shown.clone())
                        .width(combo_width)
                        .truncate()
                        .show_ui(ui, |ui| {
                            // Read the scene's types when the menu opens.
                            if menu.as_ref().is_none_or(|(read, _)| *read != revision) {
                                *menu = Some((revision, scene_type_names(objects)));
                            }
                            let names = menu.as_ref().map_or(&[][..], |(_, names)| names);
                            for option in std::iter::once(None).chain(names.iter().map(Some)) {
                                let selected = option.map(|name| type_key(name)) == current_key;
                                let label = option.map_or(Text::AssetAllTypes.plain(), |name| name);
                                if ui.selectable_label(selected, label).clicked() {
                                    chosen = Some(option.copied());
                                    ui.close();
                                }
                            }
                        });
                    focus.restore(ui, &combo.response, false);
                    ui_kit::name_control(
                        &combo.response,
                        egui::Role::ComboBox,
                        Text::HierarchyTypeFilter.plain(),
                        Some(&shown),
                    );
                    let response = combo
                        .response
                        .on_hover_text(Text::HierarchyTypeFilterTip.plain());
                    if !blocked && response.has_focus() {
                        search.focused_control = Some(response.id);
                    }
                    if let Some(name) = chosen {
                        // The token lands in the box, which takes the keys:
                        // Escape clears, arrows and Enter pick a result.
                        search.query = with_type_filter(&search.query, name);
                        edit.request_focus();
                    }
                    (edit, chosen.is_some())
                })
                .inner
            })
            .inner;
        if !self.hierarchy_search.is_active() {
            return false;
        }

        self.update_prefab_marks();
        let objects = &self.session.scene().objects;
        let (prefab_marks, prefab_files) = (&self.prefab_marks, &self.prefab_files);
        let search = &mut self.hierarchy_search;
        let runtime = &self.runtime_rows;
        let running = runtime.scene().filter(|_| runtime.listing());
        let generation = running.map(|_| runtime.generation);
        let name_order = self.hierarchy_name_order.as_ref();
        let changed = edit.changed()
            || filter_changed
            || search.revision != Some(revision)
            || search.runtime_generation != generation
            || search.searched != search.query
            || search.by_name != name_order.is_some();
        if changed {
            self.hierarchy_search_index
                .update(revision, &self.rows, objects);
            search.results = self.hierarchy_search_index.matches(&search.query).collect();
            search.runtime_results = match (running, generation) {
                (Some(scene), Some(generation)) => {
                    let rows: Vec<_> = runtime.all().iter().map(|&index| (index, 0)).collect();
                    search
                        .runtime_index
                        .update(generation, &rows, &scene.objects);
                    let mut found: Vec<_> = search.runtime_index.matches(&search.query).collect();
                    if name_order.is_some() {
                        super::component_hierarchy_sort::sort_by_name(&mut found, |&index| {
                            super::component_hierarchy_runtime::display_name(&scene.objects[index])
                        });
                    }
                    found
                }
                _ => Vec::new(),
            };
            let scene = self.session.scene();
            search.folder_results = folders_named(&search.query, &scene.folders);
            // Results follow the Hierarchy: folder by folder, and by name
            // when it is.
            if !scene.folders.list.is_empty() {
                let listed = super::component_hierarchy_folders::arrange(
                    &scene.folders,
                    &Default::default(),
                    objects,
                    &self.rows,
                    name_order.map(|order| order.rows.as_slice()),
                    &Default::default(),
                    name_order.is_some(),
                );
                let mut rank = vec![0; objects.len()];
                for (place, row) in listed.visible.into_iter().enumerate() {
                    rank[self.rows[row].0] = place;
                }
                search.results.sort_unstable_by_key(|&index| rank[index]);
                let mut place = vec![0; scene.folders.list.len()];
                for (at, row) in listed.folders.iter().enumerate() {
                    place[row.folder] = at;
                }
                search
                    .folder_results
                    .sort_unstable_by_key(|&index| place[index]);
            } else if let Some(order) = name_order {
                search
                    .results
                    .sort_unstable_by_key(|&index| order.rank[index]);
            }
            search.by_name = name_order.is_some();
            search.revision = Some(revision);
            search.runtime_generation = generation;
            search.searched.clone_from(&search.query);
            search.active = 0;
        }
        let folder_count = search.folder_results.len();
        let authored_count = folder_count + search.results.len();
        let total = authored_count + search.runtime_results.len();

        if total == 0 {
            ui.weak(Text::HierarchySearchEmpty.plain());
            return true;
        }

        let list = egui::ScrollArea::vertical().id_salt("hierarchy_search_results");
        let result_height = ROW_HEIGHT * 2.0;
        let extent = result_height + ui.spacing().item_spacing.y;
        let previous = search.active;
        if up {
            search.active = search.active.saturating_sub(1);
        } else if down {
            search.active = (search.active + 1).min(total - 1);
        }
        let mut list = list;
        if changed || previous != search.active {
            let visible_rows = ((ui.available_height() / extent).floor() as usize).max(1);
            // Keep an advancing selection in view without pinning it to the top.
            let offset = if search.active < previous {
                search.active
            } else {
                search.active.saturating_sub(visible_rows - 1)
            };
            list = list.vertical_scroll_offset(offset as f32 * extent);
        }
        let mut reveal = enter.then_some(search.active);
        let window_focused = ui.input(|input| input.focused);
        list.show_rows(ui, result_height, total, |ui, range| {
            for row in range {
                let scene = self.session.scene();
                if let Some(&index) = search.folder_results.get(row) {
                    let chosen = folder_result(
                        ui,
                        &scene.folders,
                        index,
                        FolderResult {
                            blocked,
                            selected: row == search.active,
                            window_focused,
                            focused_control: &mut search.focused_control,
                        },
                    );
                    if chosen {
                        reveal = Some(row);
                    }
                    continue;
                }
                let result = row
                    .checked_sub(folder_count)
                    .and_then(|row| search.results.get(row));
                let (object, (parents, truncated), mark) = match result {
                    Some(&index) => (
                        &objects[index],
                        place_for(index, scene, &self.parents),
                        prefab_marks.row(index, objects, |asset| {
                            prefab_files.get(asset).map(|file| file.source.as_str())
                        }),
                    ),
                    None => {
                        let index = search.runtime_results[row - authored_count];
                        let Some(object) = running.and_then(|scene| scene.objects.get(index))
                        else {
                            continue;
                        };
                        (object, runtime.parent_names(index), None)
                    }
                };
                let mut breadcrumb = if parents.is_empty() {
                    Text::ComponentSceneRoot.plain().to_owned()
                } else {
                    let prefix = if truncated { "… / " } else { "" };
                    format!("{prefix}{}", parents.join(" / "))
                };
                if let Some(mark) = mark.as_ref().filter(|mark| !mark.tag.is_empty()) {
                    breadcrumb = format!("{breadcrumb} · {}", mark.tag);
                } else if row >= authored_count {
                    breadcrumb = format!("{breadcrumb} · {}", Text::HierarchyRuntimeTag.plain());
                }
                let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), result_height));
                let response = ui
                    .add_enabled_ui(!blocked, |ui| {
                        ui.interact(
                            rect,
                            ui.make_persistent_id(("hierarchy_search_result", &object.id)),
                            egui::Sense::click(),
                        )
                    })
                    .inner;
                let focused = ui.memory(|memory| memory.has_focus(response.id));
                if !blocked && focused {
                    search.focused_control = Some(response.id);
                }
                let show_focus = window_focused && focused;
                let selected = row == search.active;
                let label = format!("{} · {}", object.name, object.id);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        !blocked,
                        selected,
                        format!("{label} · {breadcrumb}"),
                    )
                });
                if let Some(mark) = &mark {
                    super::prefab_marks::describe_row(ui, response.id, mark);
                }
                let visuals = ui.visuals();
                let widget = ui.style().interact(&response);
                if selected || response.hovered() || show_focus {
                    let fill = if selected {
                        visuals.selection.bg_fill
                    } else {
                        widget.weak_bg_fill
                    };
                    let stroke = if show_focus {
                        widget.fg_stroke
                    } else {
                        egui::Stroke::NONE
                    };
                    ui.painter().rect(
                        rect,
                        widget.corner_radius,
                        fill,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                }
                let x = rect.left() + SPACE_XXS;
                let width = (rect.width() - 2.0 * SPACE_XXS).max(0.0);
                let name_text = egui::RichText::new(label);
                let name_text = if mark.as_ref().is_some_and(|mark| mark.italic) {
                    name_text.italics()
                } else {
                    name_text
                };
                for (text, y, style, color) in [
                    (
                        egui::WidgetText::from(name_text),
                        rect.top(),
                        egui::TextStyle::Body,
                        if selected {
                            visuals.selection.stroke.color
                        } else {
                            widget.text_color()
                        },
                    ),
                    (
                        egui::WidgetText::from(breadcrumb.clone()),
                        rect.top() + ROW_HEIGHT,
                        egui::TextStyle::Small,
                        if selected {
                            visuals.selection.stroke.color
                        } else {
                            visuals.weak_text_color()
                        },
                    ),
                ] {
                    let galley =
                        text.into_galley(ui, Some(egui::TextWrapMode::Truncate), width, style);
                    let y = y + (ROW_HEIGHT - galley.size().y) * 0.5;
                    ui.painter().galley(egui::pos2(x, y), galley, color);
                }
                let hover = format!("{}\n{breadcrumb}\n{}", object.name, object.id);
                let response = match &mark {
                    Some(mark) => response.on_hover_text(format!("{hover}\n{}", mark.hover)),
                    None => response.on_hover_text(hover),
                };
                if response.clicked() {
                    reveal = Some(row);
                }
            }
        });
        let folder = reveal
            .and_then(|row| self.hierarchy_search.folder_results.get(row))
            .and_then(|&index| self.session.scene().folders.list.get(index))
            .map(|folder| folder.id.clone());
        if let Some(id) = folder {
            if self.apply() {
                self.hierarchy_search.clear();
                self.reveal_folder(&id);
                self.select_folder(id.clone(), false);
                self.folder_focus = Some((id, true));
                ui.memory_mut(|memory| memory.surrender_focus(input_id));
                ui.ctx().request_repaint();
            }
            return true;
        }
        let result = |row: usize| self.hierarchy_search.results.get(row - folder_count);
        let chosen = reveal.and_then(|row| match result(row) {
            Some(&index) => Some((objects[index].id.clone(), false)),
            None => self
                .hierarchy_search
                .runtime_results
                .get(row - authored_count)
                .and_then(|&index| running?.objects.get(index))
                .map(|object| (object.id.clone(), true)),
        });
        if let Some((id, runtime)) = chosen {
            if self.apply() {
                if runtime {
                    self.runtime_rows.focus = Some((id.clone(), true));
                }
                self.select_and_reveal_hierarchy(id, ui.ctx());
                ui.memory_mut(|memory| memory.surrender_focus(input_id));
            }
        }
        true
    }

    #[cfg(any(unix, windows))]
    pub(super) fn inspect_hierarchy_search(
        &mut self,
        token: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        use super::mcp::decimal;
        use serde_json::json;
        const PAGE: usize = 16;

        let invalid = || {
            (
                "invalid_arguments",
                "Pass search and pin both scene guards for continuation.".into(),
            )
        };
        let map = args.as_object().ok_or_else(invalid)?;
        if map.keys().any(|key| {
            !matches!(
                key.as_str(),
                "search" | "offset" | "expected_session_token" | "expected_revision"
            )
        }) {
            return Err(invalid());
        }
        let query = args["search"]
            .as_str()
            .map(str::trim)
            .filter(|query| {
                !query.is_empty() && query.len() <= 128 && !query.chars().any(char::is_control)
            })
            .ok_or_else(invalid)?;
        let offset = map
            .get("offset")
            .map_or(Some(0), decimal)
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or_else(invalid)?;
        let guard = [
            map.get("expected_session_token"),
            map.get("expected_revision"),
        ];
        let revision = self.session.revision();
        match guard {
            [Some(expected), Some(pinned)] => {
                if expected.as_str().ok_or_else(invalid)? != token {
                    return Err(("stale_session", "Inspect the open scene again.".into()));
                }
                if decimal(pinned).ok_or_else(invalid)? != revision {
                    return Err((
                        "stale_revision",
                        "Start the Hierarchy search again from its first page.".into(),
                    ));
                }
            }
            [None, None] if offset == 0 => {}
            _ => return Err(invalid()),
        }
        let physics = self.observed_physics_settings().ok();
        let scene = self.session.scene();
        let objects = &scene.objects;
        self.hierarchy_search_index
            .update(revision, &self.rows, objects);
        let mut rows = Vec::with_capacity(PAGE);
        let mut total = 0;
        for index in self.hierarchy_search_index.matches(query) {
            if total >= offset && rows.len() < PAGE {
                let object = &objects[index];
                let (path, truncated) = parents_for(index, objects, &self.parents);
                rows.push(json!({
                    "id":object.id, "name":object.name, "parent_id":object.parent,
                    "parent_path":path, "parent_path_truncated":truncated, "enabled":object.enabled,
                    "transform":object.transform, "component_count":object.components.len(),
                    "layer":physics.as_ref().and_then(|settings| super::mcp::effective_layer_name(settings, object)),
                }));
                if let Some(folder) = scene.folder_of(&object.id) {
                    let row = rows.last_mut().expect("the row just added");
                    row["folder_id"] = json!(folder);
                    row["folder_path"] = json!(nearest(scene.folders.path(folder)).0);
                }
            }
            total += 1;
        }
        if offset > total {
            return Err(invalid());
        }
        let end = offset + rows.len();
        let found = folders_named(query, &scene.folders);
        let mut result = json!({
            "scene_id":scene.id, "search":query, "objects":rows, "object_count":objects.len(),
            "match_count":total, "next_offset":(end < total).then(|| end.to_string()),
            "stored_coordinate_space":"local","loaded_format_version":23
        });
        if offset == 0 && !found.is_empty() {
            result["folder_match_count"] = json!(found.len());
            result["folders"] = found
                .iter()
                .take(PAGE)
                .map(|&index| {
                    let folder = &scene.folders.list[index];
                    json!({"id":folder.id, "name":folder.name, "parent_id":folder.parent})
                })
                .collect();
        }
        Ok(result)
    }
}

/// How a found folder is drawn.
struct FolderResult<'a> {
    blocked: bool,
    selected: bool,
    window_focused: bool,
    focused_control: &'a mut Option<egui::Id>,
}

/// A folder among the results: its name, and the folders it is in. True
/// when it was clicked.
fn folder_result(
    ui: &mut egui::Ui,
    folders: &SceneFolders,
    index: usize,
    with: FolderResult,
) -> bool {
    let folder = &folders.list[index];
    let (path, truncated) = nearest(folders.path(folder.parent.as_deref().unwrap_or_default()));
    let place = if path.is_empty() {
        Text::ComponentSceneRoot.plain().to_owned()
    } else {
        let prefix = if truncated { "… / " } else { "" };
        format!("{prefix}{}", path.join(" / "))
    };
    let place = format!("{place} · {}", Text::FolderTag.plain());
    let size = egui::vec2(ui.available_width(), ROW_HEIGHT * 2.0);
    let (_, rect) = ui.allocate_space(size);
    let id = ui.make_persistent_id(("hierarchy_folder_result", &folder.id));
    let response = ui
        .add_enabled_ui(!with.blocked, |ui| {
            ui.interact(rect, id, egui::Sense::click())
        })
        .inner;
    let focused = ui.memory(|memory| memory.has_focus(response.id));
    if !with.blocked && focused {
        *with.focused_control = Some(response.id);
    }
    response.widget_info(|| {
        let label = format!("{} · {place}", folder.name);
        egui::WidgetInfo::selected(egui::Role::Button, !with.blocked, with.selected, label)
    });
    let widget = ui.style().interact(&response);
    let selection = ui.visuals().selection;
    let focused = with.window_focused && focused;
    if with.selected || response.hovered() || focused {
        let fill = if with.selected {
            selection.bg_fill
        } else {
            widget.weak_bg_fill
        };
        let stroke = if focused {
            widget.fg_stroke
        } else {
            egui::Stroke::NONE
        };
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect(rect, widget.corner_radius, fill, stroke, inside);
    }
    let (name_color, place_color) = if with.selected {
        (selection.stroke.color, selection.stroke.color)
    } else {
        (widget.text_color(), ui.visuals().weak_text_color())
    };
    let width = (rect.width() - 2.0 * SPACE_XXS).max(0.0);
    for (text, row, style, color) in [
        (&folder.name, 0.0, egui::TextStyle::Body, name_color),
        (&place, 1.0, egui::TextStyle::Small, place_color),
    ] {
        let galley = egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            width,
            style,
        );
        let top = rect.top() + (row + 0.5) * ROW_HEIGHT - galley.size().y / 2.0;
        let at = egui::pos2(rect.left() + SPACE_XXS, top);
        ui.painter().galley(at, galley, color);
    }
    response
        .on_hover_text(format!("{}\n{place}", folder.name))
        .clicked()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use serde_json::json;

    #[test]
    fn hierarchy_search_escape_respects_an_inspector_draft_and_popup() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].name = "Inspection Target".into();
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.select(Some(scene.objects[0].id.clone()));

        let ctx = egui::Context::default();
        let draw = |editor: &mut ComponentWorkspace, events, popup| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if popup {
                        egui::Popup::open_id(ui.ctx(), egui::Id::unique("escape-owner-fixture"));
                    }
                    editor.show_workspace(ui, false);
                    if popup {
                        egui::Popup::close_all(ui.ctx());
                    }
                },
            );
            output.textures_delta.clear();
            output.shapes
        };
        let key = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect()
        };
        editor.hierarchy_search.focus_requested = true;
        draw(&mut editor, vec![], false);
        let shapes = draw(
            &mut editor,
            vec![egui::Event::Text("Inspection".into())],
            false,
        );
        assert_eq!(editor.hierarchy_search.query, "Inspection");
        let name = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text)
                    if text.pos.x > 800. && text.galley.text() == "Inspection Target" =>
                {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("visible Inspector name field");
        draw(&mut editor, vec![egui::Event::PointerMoved(name)], false);
        for pressed in [true, false] {
            draw(
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: name,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
                false,
            );
        }
        draw(&mut editor, vec![egui::Event::Text(" draft".into())], false);
        assert_eq!(editor.session.scene(), &scene);
        draw(&mut editor, key(egui::Key::Escape), true);
        assert_eq!(editor.hierarchy_search.query, "Inspection");

        draw(&mut editor, key(egui::Key::Escape), false);
        assert_eq!(editor.hierarchy_search.query, "Inspection");
        assert_eq!(editor.draft.as_ref().unwrap().name, scene.objects[0].name);
        assert!(!editor.inspector_changed());
        assert_eq!(editor.session.revision(), 0);

        editor.hierarchy_search.focus_requested = true;
        draw(&mut editor, vec![], false);
        draw(&mut editor, key(egui::Key::Escape), false);
        assert!(!editor.hierarchy_search.is_active());
        assert_eq!(editor.session.scene(), &scene);
    }

    /// A scene with lights, meshes, a camera, tags and a name containing `t:`.
    fn typed_scene(path: &std::path::Path) -> ComponentScene {
        use crate::scene_editor::component_inspector::AddComponent as A;
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("find")).unwrap()).unwrap();
        let mut add = |id: &str, name: &str, parent: Option<&str>, tags: &[&str], kinds: Vec<A>| {
            scene.objects.push(ObjectNode {
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: name.into(),
                parent: parent.map(str::to_owned),
                enabled: true,
                transform: Default::default(),
                components: kinds
                    .into_iter()
                    .enumerate()
                    .map(|(n, kind)| kind.instance(format!("{id}-c{n}")))
                    .collect(),
            });
        };
        add("rig", "Rig", None, &[], vec![]);
        add("lamp", "Lamp Post", Some("rig"), &["enemy"], vec![A::Light]);
        add("spot", "Spot", Some("rig"), &[], vec![A::SpotLight]);
        add("sun", "Sun", None, &[], vec![A::DirectionalLight]);
        add("probe", "Probe", None, &[], vec![A::LightProbe]);
        add(
            "crate",
            "Crate",
            None,
            &["Enemy", "prop"],
            vec![A::MeshRenderer, A::Collider],
        );
        add("rex", "t:rex", None, &[], vec![A::MeshRenderer]);
        add("eye", "Eye", None, &[], vec![A::Camera]);
        scene.save_new(path).unwrap();
        scene
    }

    /// `t:` and `tag:` through the search box and through `scene_inspect`.
    #[test]
    fn hierarchy_search_filters_by_type_and_tag_in_hierarchy_order() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let scene = typed_scene(&path);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let disk = std::fs::read(&path).unwrap();
        let ctx = egui::Context::default();
        let typed = |editor: &mut ComponentWorkspace, text: &str| {
            editor.hierarchy_search.query.clear();
            editor.hierarchy_search.focus_requested = true;
            for events in [vec![], vec![egui::Event::Text(text.into())]] {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        focused: true,
                        ..Default::default()
                    },
                    |ui| {
                        editor.show_hierarchy_search(ui, false, false);
                    },
                );
                output.textures_delta.clear();
            }
            assert_eq!(editor.hierarchy_search.query, text);
            let objects = &editor.session.scene().objects;
            editor
                .hierarchy_search
                .results
                .iter()
                .map(|&index| objects[index].id.clone())
                .collect::<Vec<_>>()
        };
        let inspected = |editor: &mut ComponentWorkspace, text: &str| {
            let result = editor.ai_command("session", "scene_inspect", &json!({"search":text}));
            let objects = result["result"]["objects"]
                .as_array()
                .unwrap_or_else(|| panic!("{result}"))
                .iter()
                .map(|object| object["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(result["result"]["match_count"], objects.len());
            objects
        };
        for (query, expected) in [
            // Wire-name prefix: every light kind and the Light Probe.
            ("t:light", &["lamp", "spot", "sun", "probe"][..]),
            ("t:LIGHT", &["lamp", "spot", "sun", "probe"]),
            // Creator name without spaces.
            ("t:spotlight", &["spot"]),
            ("t:DirectionalLight", &["sun"]),
            ("t:MeshRenderer", &["crate", "rex"]),
            // Wire name.
            ("t:mesh_renderer", &["crate", "rex"]),
            ("t:camera", &["eye"]),
            // No component type starts with "zzz": plain text, found nowhere.
            ("t:zzz", &[]),
            // A token and a name narrow each other.
            ("t:light lamp", &["lamp"]),
            ("post t:light", &["lamp"]),
            ("t:light crate", &[]),
            // No type starts with "rex": the word is plain text.
            ("t:rex", &["rex"]),
            ("tag:enemy", &["lamp", "crate"]),
            ("tag:Enemy t:collider", &["crate"]),
            ("tag:prop t:light", &[]),
            ("tag:none", &[]),
            ("t:light t:mesh", &[]),
        ] {
            assert_eq!(typed(&mut editor, query), expected, "search box: {query}");
            assert_eq!(
                inspected(&mut editor, query),
                expected,
                "scene_inspect: {query}"
            );
        }
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), disk);
    }

    /// The type menu lists the scene's types, writes the token into the box,
    /// and Escape clears it as it clears typed text.
    #[test]
    fn hierarchy_type_menu_writes_the_token_and_escape_clears_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let scene = typed_scene(&path);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
            let popup = egui::Popup::is_any_open(&ctx);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 600.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    editor.show_hierarchy_search(ui, false, popup);
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::epaint::Shape::Text(text) => Some((
                        text.galley.text().to_owned(),
                        text.pos + text.galley.size() * 0.5,
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let click = |pos| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let find = |texts: &[(String, egui::Pos2)], label: &str| {
            texts
                .iter()
                .find(|(text, _)| text == label)
                .unwrap_or_else(|| panic!("{label} not drawn in {texts:?}"))
                .1
        };
        let texts = frame(&mut editor, vec![]);
        let menu = find(&texts, "Type");
        frame(&mut editor, click(menu));
        let texts = frame(&mut editor, vec![]);
        let shown: Vec<_> = texts.iter().map(|(text, _)| text.as_str()).collect();
        for name in [
            "Camera",
            "Collider",
            "Directional Light",
            "Light Probe",
            "Mesh Renderer",
            "Point Light",
            "Spot Light",
        ] {
            assert!(shown.contains(&name), "{name} missing from {shown:?}");
        }
        assert!(!shown.contains(&"Audio Source"));
        frame(&mut editor, click(find(&texts, "Spot Light")));
        assert_eq!(editor.hierarchy_search.query, "t:SpotLight");
        frame(&mut editor, vec![]);
        let objects = &editor.session.scene().objects;
        let ids: Vec<_> = editor
            .hierarchy_search
            .results
            .iter()
            .map(|&index| objects[index].id.as_str())
            .collect();
        assert_eq!(ids, ["spot"]);
        assert_eq!(
            type_filter(&editor.hierarchy_search.query).as_deref(),
            Some("Spot Light")
        );
        // A typed word stays when the menu changes the type.
        editor.hierarchy_search.query = "lamp t:spotlight".into();
        assert_eq!(
            with_type_filter(&editor.hierarchy_search.query, Some("Point Light")),
            "lamp t:PointLight"
        );
        assert_eq!(with_type_filter("t:rex t:light", None), "t:rex");
        editor.hierarchy_search.query = "t:SpotLight".into();

        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!editor.hierarchy_search.is_active());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
    }

    #[test]
    fn hierarchy_search_tokens_split_from_text() {
        let parsed = Query::parse("  Lamp  t:Light tag:Enemy   post t:zzz tag: ");
        assert_eq!(
            parsed,
            Query {
                text: "lamp post t:zzz tag:".into(),
                types: vec!["light".into()],
                tags: vec!["enemy".into()],
            }
        );
        // Every component type that has a wire name is known by its creator
        // name too, except those Add Component does not offer.
        for wire in rot_scene::component_catalog::COMPONENT_TYPES {
            assert!(
                matches!(*wire, "animator" | "script" | "skin")
                    || addable_components().any(|component| {
                        rot_scene::timeline_property::component_type(&component) == *wire
                    }),
                "{wire} is missing from the type list"
            );
        }
        assert!(known_type("spotl") && known_type("ui_t") && known_type("text"));
        assert!(!known_type("rex") && !known_type("pointlightx"));
    }

    #[test]
    fn hierarchy_search_paginates_exact_hierarchy_order() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.json");
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("find")).unwrap()).unwrap();
        let mut add = |id: &str, name: &str, parent: Option<&str>, enabled| {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: name.into(),
                parent: parent.map(str::to_owned),
                enabled,
                transform: Default::default(),
                components: Vec::new(),
            });
        };
        add("wheel-z", "Étage Wheel", Some("z"), false);
        add("z", "Pier West", None, true);
        add("a", "Pier East", None, true);
        for index in 0..20 {
            add(
                &format!("wheel-a{index:02}"),
                "Étage Wheel",
                Some("a"),
                true,
            );
        }
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(Some("z".into()));

        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    if let Some(action) = editor.workspace.component_shortcuts(
                        ui.ctx(),
                        false,
                        false,
                        crate::workspace::AssetKeys::None,
                    ) {
                        editor.command(action);
                    }
                    let popup = egui::Popup::is_any_open(ui.ctx());
                    editor.show_hierarchy_search(ui, false, popup);
                },
            );
            output.textures_delta.clear();
        };
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let shortcut = || egui::Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                ctrl: true,
                command: true,
                ..egui::Modifiers::NONE
            },
        };
        frame(&mut editor, vec![shortcut()]);
        frame(&mut editor, vec![egui::Event::Text("étaGE".into())]);
        assert_eq!(editor.hierarchy_search.results.len(), 21);
        assert_eq!(editor.selection_anchor.as_deref(), Some("z"));

        let request = |editor: &mut ComponentWorkspace, args| {
            editor.ai_command("session", "scene_inspect", &args)
        };
        let result = request(&mut editor, json!({"search":"ÉTAGE"}));
        assert_eq!(result["result"]["match_count"], 21, "{result}");
        assert_eq!(result["result"]["objects"][0]["id"], "wheel-z");
        assert_eq!(result["result"]["objects"][0]["enabled"], false);
        assert_eq!(
            result["result"]["objects"][0]["parent_path"],
            json!(["Pier West"])
        );
        assert_eq!(
            result["result"]["objects"][1]["parent_path"],
            json!(["Pier East"])
        );
        let mut next = json!({"search":"wheel","offset":"16","expected_session_token":"session","expected_revision":"0"});
        let result = request(&mut editor, next.clone());
        assert_eq!(result["result"]["objects"][0]["id"], "wheel-a15");
        assert_eq!(result["result"]["next_offset"], serde_json::Value::Null);
        next["expected_revision"] = json!("1");
        assert_eq!(
            request(&mut editor, next)["error"]["code"],
            "stale_revision"
        );
        assert_eq!(editor.hierarchy_search.query, "étaGE");
        frame(&mut editor, vec![press(egui::Key::ArrowDown)]);
        assert_eq!(editor.hierarchy_search.active, 1);
        frame(&mut editor, vec![press(egui::Key::Escape)]);
        assert!(!editor.hierarchy_search.is_active());
        assert_eq!(editor.session.scene(), &scene);

        frame(&mut editor, vec![shortcut()]);
        frame(&mut editor, vec![egui::Event::Text("WHEEL-Z".into())]);
        frame(&mut editor, vec![press(egui::Key::Enter)]);
        assert_eq!(editor.selection_anchor.as_deref(), Some("wheel-z"));
        assert_eq!(editor.hierarchy_search_reveal.as_deref(), Some("wheel-z"));
        assert_eq!(editor.session.revision(), 0);
        assert!(!editor.hierarchy_search.is_active());
    }
}
