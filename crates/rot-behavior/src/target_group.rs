//! Target Groups in Play. Each fixed tick, after scripts, Nav Agents and
//! physics have moved the members and before Camera Areas and cameras read
//! their targets, every enabled group moves its object to the weighted
//! centre of its counted members, in scene order. The member lists start
//! as authored; `TargetGroup:add` and `:remove` change them from the next
//! tick, for the Play session. Nothing here is written into the scene.
use super::component_runtime::ComponentWorld;
use super::Diagnostic;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::target_group::{GroupFrame, GroupMember};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A change a script made to a group's members this tick.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GroupCommand {
    /// Add a member, or change the weight and radius of one already there.
    Add(GroupMember),
    Remove(String),
}

/// Every Target Group's members for this Play, by component ID.
pub(crate) type GroupMembers = BTreeMap<Arc<str>, Vec<GroupMember>>;

/// Target Groups' live members and where their members were this tick.
#[derive(Clone, Debug, Default)]
pub(crate) struct TargetGroups {
    /// Shared with scripts, which read it as the tick began.
    members: Arc<GroupMembers>,
    /// The groups in scene order: component ID and owner object ID.
    order: Vec<(Arc<str>, Arc<str>)>,
    /// This tick's frame of each group that has one, by its object's index.
    frames: BTreeMap<usize, GroupFrame>,
}

impl TargetGroups {
    pub(crate) fn new(scene: &ComponentScene) -> Self {
        let mut groups = Self::default();
        groups.sync(scene);
        groups
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Follow the scene after a spawn, a destroy or a live edit: a group
    /// already running keeps its members, a new one starts as authored and
    /// a removed one is dropped.
    pub(crate) fn sync(&mut self, scene: &ComponentScene) {
        let mut order = Vec::new();
        for object in &scene.objects {
            for component in &object.components {
                if let Component::TargetGroup(_) = &component.kind {
                    order.push((
                        Arc::from(component.id.as_str()),
                        Arc::from(object.id.as_str()),
                    ));
                }
            }
        }
        if order.is_empty() && self.order.is_empty() {
            return;
        }
        let members = Arc::make_mut(&mut self.members);
        members.retain(|id, _| order.iter().any(|(kept, _)| kept == id));
        for object in &scene.objects {
            for component in &object.components {
                if let Component::TargetGroup(group) = &component.kind {
                    members
                        .entry(Arc::from(component.id.as_str()))
                        .or_insert_with(|| group.members.clone());
                }
            }
        }
        self.order = order;
        self.frames.clear();
    }

    /// A live edit of a group in the Inspector or through MCP: its members
    /// become the edited list.
    pub(crate) fn edited(&mut self, id: &str, members: &[GroupMember]) {
        if let Some(list) = Arc::make_mut(&mut self.members).get_mut(id) {
            *list = members.to_vec();
        }
    }

    pub(crate) fn members(&self) -> &Arc<GroupMembers> {
        &self.members
    }

    /// Where the members of the group on the object at `index` stood this
    /// tick, when any counted.
    pub(crate) fn frame(&self, index: usize) -> Option<&GroupFrame> {
        self.frames.get(&index)
    }

    /// Apply this tick's script changes, in the order they were made, for
    /// the next tick.
    pub(crate) fn commit(&mut self, commands: &[(String, GroupCommand)]) {
        if commands.is_empty() {
            return;
        }
        let members = Arc::make_mut(&mut self.members);
        for (id, command) in commands {
            if let Some(list) = members.get_mut(id.as_str()) {
                apply(list, command);
            }
        }
    }
}

/// One script change to a member list. An add past the limit is refused
/// when it is staged, so it never reaches here.
pub(crate) fn apply(list: &mut Vec<GroupMember>, command: &GroupCommand) {
    match command {
        GroupCommand::Add(member) => {
            match list.iter_mut().find(|kept| kept.object == member.object) {
                Some(kept) => *kept = member.clone(),
                None => list.push(member.clone()),
            }
        }
        GroupCommand::Remove(object) => list.retain(|kept| kept.object != *object),
    }
}

impl ComponentWorld {
    /// Work out every enabled group's frame from the committed poses and
    /// move each group's object to its centre. When one moves, the world
    /// matrices and `draw` are worked out again, as after physics.
    pub(super) fn place_target_groups(
        &mut self,
        draw: &mut rot_scene::SceneDrawFrame,
    ) -> Result<(), Diagnostic> {
        if self.target_groups.is_empty() {
            return Ok(());
        }
        let mut frames = BTreeMap::new();
        let mut moves: Vec<(usize, [f32; 3])> = Vec::new();
        for (id, owner_id) in &self.target_groups.order {
            let Some(&owner) = self.object_indices.get(owner_id.as_ref()) else {
                continue;
            };
            let enabled = self.scene.objects[owner]
                .components
                .iter()
                .any(|component| component.id == id.as_ref() && component.enabled);
            if !enabled || !self.hierarchy.effectively_enabled[owner] {
                continue;
            }
            let Some(list) = self.target_groups.members.get(id) else {
                continue;
            };
            let places = list.iter().filter_map(|member| {
                let &index = self.object_indices.get(member.object.as_str())?;
                self.hierarchy.effectively_enabled[index].then(|| {
                    (
                        self.world_matrices[index].w_axis.truncate(),
                        f64::from(member.weight),
                        f64::from(member.radius),
                    )
                })
            });
            // With no member left the group stays where it was.
            let Some(frame) = GroupFrame::of(places) else {
                continue;
            };
            let centre = frame.centre.as_vec3().to_array();
            if self.local_transforms[owner].translation != centre {
                moves.push((owner, centre));
            }
            frames.insert(owner, frame);
        }
        self.target_groups.frames = frames;
        if moves.is_empty() {
            return Ok(());
        }
        let mut local = self.local_transforms.as_ref().clone();
        for &(owner, centre) in &moves {
            // A group's object has no parent, so its local pose is its world one.
            local[owner].translation = centre;
        }
        let resolved = self.resolve_staged_transforms(
            &self.scene,
            &self.hierarchy,
            &self.colliders,
            &self.draw_plan,
            &local,
            &self.visual_overrides,
        );
        // Members other games moved can take the middle of a group, and what
        // is on it, out of the world: it stays where it was.
        if resolved.is_err() && self.met_others {
            return Ok(());
        }
        let (world, rotations, next_draw) = resolved?;
        self.local_transforms = Arc::new(local);
        self.world_matrices = Arc::new(world);
        self.world_rotations = Arc::new(rotations);
        *draw = next_draw;
        // Colliders on the group's children move with it.
        if let Some(physics) = self.physics.as_ref() {
            let mut moved = vec![false; self.hierarchy.parents.len()];
            let mut owners = Vec::new();
            for &(owner, _) in &moves {
                moved[owner] = true;
            }
            for &index in &self.hierarchy.order {
                if moved[index] || self.hierarchy.parents[index].is_some_and(|p| moved[p]) {
                    moved[index] = true;
                    owners.push(index);
                }
            }
            physics.borrow_mut().sync_modified_owners(
                &self.scene,
                &self.hierarchy,
                &self.local_transforms,
                &self.world_matrices,
                &self.world_rotations,
                &self.colliders,
                &self.collision_meshes,
                &owners,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "target_group_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "group_and_box_sample_tests.rs"]
mod sample_tests;
