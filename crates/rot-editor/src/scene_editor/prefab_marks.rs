//! Hierarchy marks for prefab instances: which objects come from a prefab,
//! which instance they belong to and how many tracked values differ from
//! it. Derived from the scene's prefab links, never saved.
//!
//! Cost: one pass over the objects (an ID map) and one over the instances'
//! parts, only when the Hierarchy rows are rebuilt or the scene revision
//! changes. Drawing a row reads one vector slot; whether the prefab file is
//! missing is one map lookup per visible marked row.
use crate::strings::Text;
use eframe::egui;
use rot_scene::component_scene::{ComponentScene, PrefabPart};
use std::collections::HashMap;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_marks_tests.rs"]
pub(super) mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// The object the instance was placed as.
    Root,
    /// Any other object the prefab gave the instance.
    Part,
    /// A child added to one of the instance's objects.
    Added,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) role: Role,
    /// Scene index of the instance's root object.
    pub(super) root: usize,
    asset: u32,
    /// Tracked values on this object that differ from the prefab.
    pub(super) overrides: usize,
    /// An instance inside the prefab open in Prefab Mode.
    pub(super) nested: bool,
    /// The root of the Prefab Variant open in Prefab Mode.
    pub(super) variant: bool,
    /// On the root: prefab objects this instance removed.
    pub(super) removed: usize,
    /// For an added child: the scene index of the root of the instance it
    /// was added to. It can be an instance itself.
    pub(super) added_to: Option<usize>,
}

/// Tracked values on one part that differ from the prefab: each transform
/// field, tint, material, script property, the tags, the layer, each other
/// changed field, and each component added or removed.
pub(super) fn override_count(part: &PrefabPart) -> usize {
    part.transform_overrides.len()
        + part.tint_overrides.len()
        + part.static_overrides.len()
        + part.material_overrides.len()
        + part
            .script_overrides
            .values()
            .map(|values| values.len())
            .sum::<usize>()
        + usize::from(part.tag_override.is_some())
        + usize::from(part.layer_override.is_some())
        + part
            .field_overrides
            .values()
            .map(|paths| paths.len())
            .sum::<usize>()
        + part.added_components.len()
        + part.removed_components.len()
}

/// A prefab file's display name: `Assets/Props/Lantern.prefab` is `Lantern`.
pub(super) fn display_name(source: &str) -> &str {
    let name = source.rsplit(['/', '\\']).next().unwrap_or(source);
    name.strip_suffix(".prefab").unwrap_or(name)
}

/// The marks of one scene, by object index.
#[derive(Default)]
pub(super) struct Marks {
    /// Scene revision, object count and Prefab Mode the marks were built for.
    key: Option<(u64, usize, bool)>,
    marks: Vec<Option<Mark>>,
    assets: Vec<String>,
    /// Map inserts and lookups the last rebuild made.
    pub(super) steps: usize,
}

/// What a row shows for its mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RowMark {
    /// Short text drawn at the row's end; empty for an unchanged part.
    pub(super) tag: String,
    /// Hover text and the row's accessible description.
    pub(super) hover: String,
    /// Instance objects draw their name in italics.
    pub(super) italic: bool,
}

impl Marks {
    /// Forget the marks; the next `update` rebuilds them.
    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }

    /// Rebuild when the scene changed since the last build.
    pub(super) fn update(&mut self, revision: u64, scene: &ComponentScene, in_prefab_mode: bool) {
        let key = (revision, scene.objects.len(), in_prefab_mode);
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.marks.clear();
        self.marks.resize(scene.objects.len(), None);
        self.assets.clear();
        self.steps = 0;
        if scene.prefabs.is_empty() {
            return;
        }
        let index: HashMap<&str, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        self.steps += scene.objects.len();
        let mut assets: HashMap<&str, u32> = HashMap::new();
        let mut added = Vec::new();
        for (root, instance) in &scene.prefabs {
            self.steps += 1;
            let Some(&root_index) = index.get(root.as_str()) else {
                continue;
            };
            let next = assets.len() as u32;
            let asset = *assets.entry(instance.asset.as_str()).or_insert_with(|| {
                self.assets.push(instance.asset.clone());
                next
            });
            for id in &instance.added_objects {
                self.steps += 1;
                if let Some(&object) = index.get(id.as_str()) {
                    added.push((object, root_index, asset));
                }
            }
            for part in instance.parts.values() {
                self.steps += 1;
                let Some(&object) = index.get(part.object.as_str()) else {
                    continue;
                };
                self.marks[object] = Some(Mark {
                    role: if object == root_index {
                        Role::Root
                    } else {
                        Role::Part
                    },
                    root: root_index,
                    asset,
                    overrides: override_count(part),
                    nested: in_prefab_mode,
                    variant: in_prefab_mode
                        && object == root_index
                        && scene.objects[object].parent.is_none(),
                    removed: if object == root_index {
                        instance.removed_objects.len()
                    } else {
                        0
                    },
                    added_to: None,
                });
            }
        }
        for (object, root, asset) in added {
            self.marks[object]
                .get_or_insert(Mark {
                    role: Role::Added,
                    root,
                    asset,
                    overrides: 0,
                    nested: in_prefab_mode,
                    variant: false,
                    removed: 0,
                    added_to: None,
                })
                .added_to = Some(root);
        }
    }

    pub(super) fn get(&self, index: usize) -> Option<Mark> {
        self.marks.get(index).copied().flatten()
    }

    pub(super) fn asset(&self, mark: Mark) -> &str {
        &self.assets[mark.asset as usize]
    }

    /// The tag and hover text for one row. `prefab_source` gives a prefab
    /// asset's project path, or `None` when its file is missing.
    pub(super) fn row<'a>(
        &self,
        index: usize,
        objects: &[rot_scene::component_scene::ObjectNode],
        prefab_source: impl Fn(&str) -> Option<&'a str>,
    ) -> Option<RowMark> {
        let mark = self.get(index)?;
        let source = prefab_source(self.asset(mark));
        let prefab = source.map_or(Text::HierarchyMissingPrefabName.plain(), display_name);
        let mut tag = Vec::new();
        let mut hover = Vec::new();
        let name = |index: usize| objects.get(index).map_or("", |object| object.name.as_str());
        match mark.role {
            Role::Root => {
                tag.push(if source.is_none() {
                    Text::HierarchyMissingPrefabTag
                } else if mark.variant {
                    Text::HierarchyVariantTag
                } else if mark.nested {
                    Text::HierarchyNestedPrefabTag
                } else {
                    Text::HierarchyPrefabTag
                });
                let line = if mark.variant {
                    Text::HierarchyVariantRootHover
                } else if mark.nested {
                    Text::HierarchyNestedRootHover
                } else {
                    Text::HierarchyPrefabRootHover
                };
                hover.push(line.plain().replace("{prefab}", prefab));
            }
            Role::Part => {
                hover.push(
                    Text::HierarchyPrefabPartHover
                        .plain()
                        .replace("{root}", name(mark.root))
                        .replace("{prefab}", prefab),
                );
            }
            Role::Added => {}
        }
        if let Some(root) = mark.added_to {
            let onto = self.get(root).unwrap_or(mark);
            let onto = prefab_source(self.asset(onto))
                .map_or(Text::HierarchyMissingPrefabName.plain(), display_name);
            tag.push(Text::HierarchyAddedTag);
            hover.push(
                Text::HierarchyAddedHover
                    .plain()
                    .replace("{root}", name(root))
                    .replace("{prefab}", onto),
            );
        }
        if source.is_none() && mark.role != Role::Added {
            hover.push(Text::HierarchyMissingPrefabHover.plain().to_owned());
        }
        if mark.overrides + mark.removed > 0 {
            tag.push(Text::HierarchyChangedTag);
        }
        if mark.removed > 0 {
            hover.push(if mark.removed == 1 {
                Text::HierarchyRemovedOne.plain().to_owned()
            } else {
                Text::HierarchyRemovedMany
                    .plain()
                    .replace("{count}", &mark.removed.to_string())
            });
        }
        if mark.overrides > 0 {
            hover.push(if mark.overrides == 1 {
                Text::HierarchyChangedOne.plain().to_owned()
            } else {
                Text::HierarchyChangedMany
                    .plain()
                    .replace("{count}", &mark.overrides.to_string())
            });
        }
        Some(RowMark {
            tag: tag
                .iter()
                .map(|text| text.plain())
                .collect::<Vec<_>>()
                .join(" · "),
            hover: hover.join(" "),
            italic: mark.role != Role::Added,
        })
    }
}

/// Give a Hierarchy row's accessible node the mark as its description; the
/// label stays the object's name.
pub(super) fn describe_row(ui: &egui::Ui, id: egui::Id, mark: &RowMark) {
    let text = if mark.tag.is_empty() {
        mark.hover.clone()
    } else {
        format!("{}. {}", mark.tag, mark.hover)
    };
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_description(text));
}

/// Paint `tag` in small secondary text at the right of `rect` and return
/// what is left for the name. A row too narrow for both keeps the name.
pub(super) fn paint_tag(ui: &egui::Ui, rect: egui::Rect, tag: &str) -> egui::Rect {
    use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_XS};
    if tag.is_empty() {
        return rect;
    }
    let color = ui.visuals().weak_text_color();
    let galley = ui.painter().layout_no_wrap(
        tag.to_owned(),
        egui::TextStyle::Small.resolve(ui.style()),
        color,
    );
    let width = galley.size().x + SPACE_XS;
    if rect.width() < width + 2.0 * CONTROL_HEIGHT {
        return rect;
    }
    ui.painter().galley(
        egui::pos2(
            rect.right() - galley.size().x - SPACE_XS,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - width, rect.max.y))
}

impl super::ComponentWorkspace {
    /// Say in the Console which added children a deletion took along with a
    /// prefab's part.
    pub(super) fn warn_deleted_children(&mut self, along: &[(String, String)]) {
        let lines: Vec<String> = along
            .iter()
            .map(|(part, child)| {
                Text::PrefabDeletedAdded
                    .plain()
                    .replace("{part}", part)
                    .replace("{child}", child)
            })
            .collect();
        self.warn_prefabs(&lines);
    }

    pub(super) fn update_prefab_marks(&mut self) {
        let in_prefab_mode = self.session.prefab_root().is_some();
        self.prefab_marks.update(
            self.session.revision(),
            self.session.scene(),
            in_prefab_mode,
        );
    }

    /// The mark of the object at `index`, after `update_prefab_marks`.
    pub(super) fn prefab_row_mark(&self, index: usize) -> Option<RowMark> {
        self.prefab_marks
            .row(index, &self.session.scene().objects, |asset| {
                self.prefab_files
                    .get(asset)
                    .map(|file| file.source.as_str())
            })
    }
}
