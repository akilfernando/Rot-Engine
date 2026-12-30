//! `Animator:body_pose` and `Animator:play_from_pose`: how a script gets a
//! fallen character up again.
use super::{current_callback, write_vec3, AnimatorHandle, CallbackSnapshot, ObjectHandle};
use crate::animator_body::{Body, GROUND_REACH};
use crate::animator_from_pose::{Request, DEFAULT_SECONDS};
use glam::DVec3;
use mlua::{AnyUserData, Lua, LuaString, Table, UserDataMethods};
use rot_scene::component_scene::Component;

/// The Animator's object, and the named state's index in its state machine.
fn state_index(
    handle: &AnimatorHandle,
    snapshot: &CallbackSnapshot,
    owner: usize,
    name: Option<&str>,
) -> mlua::Result<Option<usize>> {
    let fail = |message: String| Err(mlua::Error::runtime(message));
    let object = &snapshot.lookup.scene.objects[owner];
    let machine = object
        .components
        .iter()
        .find(|component| component.id == handle.id)
        .and_then(|component| match &component.kind {
            Component::Animator {
                start_playback,
                state_machine,
                ..
            } => Some((start_playback, state_machine)),
            _ => None,
        });
    let Some((start, machine)) = machine else {
        return fail(format!("Animator {:?} is gone", handle.id));
    };
    let on_play = matches!(start, rot_scene::component_scene::AnimatorStart::OnPlay {});
    match (machine, name) {
        (None, None) if on_play => Ok(None),
        (None, None) => fail(format!(
            "Animator {:?} plays one clip on a button; play_from_pose needs On Play or a state machine",
            handle.id
        )),
        (Some(_), None) => Ok(None),
        (None, Some(_)) => fail(format!(
            "Animator {:?} has no state machine configured",
            handle.id
        )),
        (Some(machine), Some(name)) => machine
            .states
            .iter()
            .position(|state| state.name == name)
            .map(Some)
            .ok_or_else(|| {
                mlua::Error::runtime(format!("Animator {:?} has no state {name:?}", handle.id))
            }),
    }
}

/// The handle's index and the index of its object.
pub(super) fn slot(
    handle: &AnimatorHandle,
    snapshot: &CallbackSnapshot,
) -> mlua::Result<(usize, usize)> {
    let index = handle.slot_index_in(snapshot).ok_or_else(|| {
        mlua::Error::runtime("Animator handle is no longer valid in this Play session")
    })?;
    Ok((index, snapshot.lookup.animators[index].owner))
}

fn vec3_table(lua: &Lua, value: DVec3) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(3, 0)?;
    write_vec3(&table, value.to_array().map(|value| value as f32))?;
    Ok(table)
}

pub(super) fn add_methods<M: UserDataMethods<AnimatorHandle>>(methods: &mut M) {
    methods.add_method(
        "play_from_pose",
        |lua, handle, (state, seconds): (Option<LuaString>, Option<f64>)| {
            let snapshot = current_callback(lua)?;
            let (index, owner) = slot(handle, &snapshot)?;
            let name = state.as_ref().map(|name| name.to_str()).transpose()?;
            let state = state_index(handle, &snapshot, owner, name.as_deref())?;
            let seconds = seconds.unwrap_or(DEFAULT_SECONDS);
            let longest = f64::from(rot_scene::MAX_TRANSITION_DURATION_SECS);
            if !(0.0..=longest).contains(&seconds) {
                return Err(mlua::Error::runtime(format!(
                    "Animator play_from_pose seconds must be in 0..={longest}"
                )));
            }
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            // It also switches the Animator on.
            if snapshot.lookup.animators[index].authored_enabled {
                writes.animators_enabled.remove(&handle.id);
            } else {
                writes.animators_enabled.insert(handle.id.clone(), true);
            }
            writes
                .animators_from_pose
                .insert(handle.id.clone(), Request { state, seconds });
            Ok(())
        },
    );
    methods.add_method("body_pose", |lua, handle, object: Option<AnyUserData>| {
        let snapshot = current_callback(lua)?;
        let (_, owner) = slot(handle, &snapshot)?;
        let lookup = &snapshot.lookup;
        let moved = match object {
            None => owner,
            Some(object) => object
                .borrow::<ObjectHandle>()?
                .index_in(&snapshot)
                .ok_or_else(|| mlua::Error::runtime("body_pose: the object is gone"))?,
        };
        let body = Body::find(&lookup.scene, &lookup.parents, owner).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "Animator {:?} has no hips bone and no Rigid Body below it",
                handle.id
            ))
        })?;
        let pose = body.pose(
            &lookup.scene,
            &lookup.parents,
            &snapshot.world_matrices,
            &snapshot.world_rotations,
            moved,
        );
        // The character's own colliders are not the ground under it.
        let own = |object: usize| {
            std::iter::successors(Some(object), |&row| lookup.parents[row])
                .any(|row| row == owner || row == moved)
        };
        super::check_physics_query_budget(&snapshot)?;
        let below = snapshot.physics.as_ref().and_then(|physics| {
            let physics = physics.borrow();
            let (distance, _) = physics.ground_below(pose.hips, GROUND_REACH, &own)?;
            Some(pose.hips - DVec3::Y * distance)
        });
        let out = lua.create_table()?;
        out.raw_set("position", vec3_table(lua, pose.hips)?)?;
        if let Some(ground) = below {
            out.raw_set("ground", vec3_table(lua, ground)?)?;
        }
        // A character placed upright gets its turn about Y alone, which a
        // script can keep as a heading.
        let turn = if (pose.rotation * DVec3::Y).distance(DVec3::Y) < 1e-6 {
            let ahead = pose.rotation * DVec3::Z;
            DVec3::new(0.0, ahead.x.atan2(ahead.z), 0.0)
        } else {
            let (z, y, x) = pose.rotation.to_euler(glam::EulerRot::ZYX);
            DVec3::new(x, y, z)
        };
        out.raw_set("rotation", vec3_table(lua, turn)?)?;
        out.raw_set("side", if pose.on_back { "back" } else { "front" })?;
        out.raw_set("lying", pose.lying)?;
        Ok(out)
    });
}
