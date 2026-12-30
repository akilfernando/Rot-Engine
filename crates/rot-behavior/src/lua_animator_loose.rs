//! `Animator:set_loose` and `Animator:loose`: bones a script gives to
//! physics while the Animator plays the rest.
use super::animator_pose::slot;
use super::{current_callback, AnimatorHandle, CallbackSnapshot, ObjectHandle};
use crate::loose_bones::{bones_at, Ask, Request, MAX_STRENGTH};
use mlua::{AnyUserData, Table, UserDataMethods, Value};

fn fail<T>(message: String) -> mlua::Result<T> {
    Err(mlua::Error::runtime(message))
}

/// The bone a call names: an object below the Animator's own.
fn bone(
    handle: &AnimatorHandle,
    snapshot: &CallbackSnapshot,
    call: &str,
    object: &AnyUserData,
) -> mlua::Result<usize> {
    let (_, owner) = slot(handle, snapshot)?;
    let Some(index) = object.borrow::<ObjectHandle>()?.index_in(snapshot) else {
        return fail(format!("{call}: the object is gone"));
    };
    let lookup = &snapshot.lookup;
    let below = std::iter::successors(lookup.parents[index], |&row| lookup.parents[row])
        .any(|row| row == owner);
    if !below {
        return fail(format!(
            "{call}: {:?} is not a bone below the Animator on {:?}",
            lookup.scene.objects[index].id, lookup.scene.objects[owner].id
        ));
    }
    Ok(index)
}

fn number(options: &Table, name: &str, most: f64, least: &str) -> mlua::Result<Option<f64>> {
    let Some(value) = options.get::<Option<f64>>(name)? else {
        return Ok(None);
    };
    if !(0.0..=most).contains(&value) || (value == 0.0 && least == "above 0") {
        return fail(format!(
            "set_loose: {name} must be {least} and at most {most}"
        ));
    }
    Ok(Some(value))
}

pub(super) fn add_methods<M: UserDataMethods<AnimatorHandle>>(methods: &mut M) {
    methods.add_method(
        "set_loose",
        |lua, handle, (object, weight, options): (AnyUserData, f64, Option<Table>)| {
            let snapshot = current_callback(lua)?;
            handle.active_index_in(&snapshot)?;
            let object = bone(handle, &snapshot, "set_loose", &object)?;
            if !(0.0..=1.0).contains(&weight) {
                return fail("set_loose: the weight must be from 0 to 1".into());
            }
            let (mut seconds, mut strength) = (0.0, None);
            if let Some(options) = options {
                for pair in options.pairs::<Value, Value>() {
                    let (name, _) = pair?;
                    let name = name.to_string()?;
                    if !["seconds", "strength"].contains(&name.as_str()) {
                        return fail(format!(
                            "set_loose: no option {name:?}; use seconds or strength"
                        ));
                    }
                }
                let longest = f64::from(rot_scene::MAX_TRANSITION_DURATION_SECS);
                seconds = number(&options, "seconds", longest, "0")?.unwrap_or(0.0);
                strength = number(&options, "strength", MAX_STRENGTH, "above 0")?;
            }
            let lookup = &snapshot.lookup;
            if bones_at(&lookup.scene, &lookup.parents, object).is_empty() {
                return fail(format!(
                    "set_loose: {:?} has no Rigid Body on it or below it; Create Ragdoll adds them",
                    lookup.scene.objects[object].id
                ));
            }
            snapshot.writes_dirty.set(true);
            snapshot.writes.borrow_mut().loose.push(Ask::Set(Request {
                animator: handle.id.clone(),
                object,
                weight,
                seconds,
                strength,
            }));
            Ok(())
        },
    );
    methods.add_method("loose", |lua, handle, object: AnyUserData| {
        let snapshot = current_callback(lua)?;
        let object = bone(handle, &snapshot, "loose", &object)?;
        let lookup = &snapshot.lookup;
        let held = |at: usize| {
            std::iter::successors(Some(object), |&row| lookup.parents[row]).any(|row| row == at)
        };
        let writes = snapshot.writes.borrow();
        let staged = writes.loose.iter().rev().find_map(|ask| match ask {
            Ask::Set(request) => {
                (request.animator == handle.id && request.seconds <= 0.0 && held(request.object))
                    .then_some(request)
            }
            Ask::Restore(..) => None,
        });
        let has_body = || bones_at(&lookup.scene, &lookup.parents, object).first() == Some(&object);
        Ok(match staged.filter(|_| has_body()) {
            Some(request) => request.weight,
            None => snapshot.loose.weight(object),
        })
    });
}
