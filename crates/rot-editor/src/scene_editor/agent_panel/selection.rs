use super::bounded;
use crate::strings::Text;
use rot_scene::component_scene::ObjectNode;
use std::collections::HashSet;

const LIMIT: usize = 16;

#[derive(Clone, Copy)]
pub(in crate::scene_editor) struct SelectedObject<'a> {
    pub(super) id: &'a str,
    pub(super) name: &'a str,
}

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum Selection<'a> {
    Single(SelectedObject<'a>),
    Group {
        count: usize,
        resolve: &'a dyn Fn() -> Vec<SelectedObject<'a>>,
    },
}

impl Selection<'_> {
    pub(super) fn label_and_hint(self) -> (String, String) {
        match self {
            Self::Single(object) => (
                Text::AgentPanelAttachSelection
                    .plain()
                    .replace("{object}", &bounded(object.name, 38)),
                object.name.to_owned(),
            ),
            Self::Group { count, .. } => {
                let label = if count > LIMIT {
                    Text::AgentPanelAttachSelectionCapped
                } else {
                    Text::AgentPanelAttachSelectionGroup
                };
                let limit = LIMIT.to_string();
                (
                    label
                        .plain()
                        .replace("{count}", &count.to_string())
                        .replace("{limit}", &limit),
                    Text::AgentPanelAttachSelectionGroupHint
                        .plain()
                        .replace("{limit}", &limit),
                )
            }
        }
    }
}

pub(in crate::scene_editor) fn object<'a>(
    objects: &'a [ObjectNode],
    parents: &[Option<usize>],
    hidden: &impl Fn(usize) -> bool,
    index: usize,
) -> Option<SelectedObject<'a>> {
    let object = objects.get(index)?;
    let enabled = || {
        std::iter::successors(Some(index), |&ancestor| parents[ancestor])
            .all(|ancestor| objects[ancestor].enabled)
    };
    (!hidden(index) && enabled()).then_some(SelectedObject {
        id: &object.id,
        name: &object.name,
    })
}

pub(in crate::scene_editor) fn group<'a>(
    objects: &'a [ObjectNode],
    selected: &HashSet<String>,
    parents: &[Option<usize>],
    hidden: &impl Fn(usize) -> bool,
) -> Vec<SelectedObject<'a>> {
    objects
        .iter()
        .enumerate()
        .filter(|(_, object)| selected.contains(&object.id))
        .filter_map(|(index, _)| object(objects, parents, hidden, index))
        .take(LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::ObjectHierarchy;

    fn node(id: impl Into<String>, enabled: bool, parent: Option<&str>) -> ObjectNode {
        let id = id.into();
        ObjectNode {
            name: id.clone(),
            id,
            enabled,
            parent: parent.map(str::to_owned),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Default::default(),
            components: Vec::new(),
        }
    }

    #[test]
    fn group_skips_hidden_disabled_and_unselected_objects_before_taking_the_cap() {
        let mut objects = vec![
            node("hidden", true, None),
            node("disabled", false, None),
            node("child", true, Some("disabled")),
            node("grandchild", true, Some("child")),
            node("unselected", true, None),
        ];
        objects.extend(
            (0..18)
                .rev()
                .map(|index| node(format!("post-{index}"), true, None)),
        );
        let selected: HashSet<_> = objects
            .iter()
            .filter(|object| object.id != "unselected")
            .map(|object| object.id.clone())
            .collect();
        let hierarchy = ObjectHierarchy::build(&objects).unwrap();
        let hidden = |index| index == 0;
        for index in 0..4 {
            assert!(object(&objects, &hierarchy.parents, &hidden, index).is_none());
        }
        let group = group(&objects, &selected, &hierarchy.parents, &hidden);
        let attached = group.iter().map(|object| object.id).collect::<Vec<_>>();
        let expected = (2..18)
            .rev()
            .map(|index| format!("post-{index}"))
            .collect::<Vec<_>>();
        assert_eq!(attached, expected);
    }
}
