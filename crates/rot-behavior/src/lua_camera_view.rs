//! `Camera:screen_ray` and `Camera:world_to_screen`: the committed view of a
//! camera against the Game view's pixels, as `host.mouse_position()` reports
//! them. Shake is left out: gameplay aims with the steady view.
//! `Camera:shake` stages a shake for the drawn view.
use super::{current_callback, CallbackSnapshot, CameraHandle};
use mlua::{Lua, MultiValue, UserDataMethods, Value};
use rot_scene::camera_output::CameraOutput;
use rot_scene::camera_screen::{self, GameScreen, ScreenTarget, ScreenView};
use rot_scene::component_scene::{CameraView, Component, TransformCameraPose, TransformLens};

/// What a camera draws with at the committed tick.
struct Committed<'a> {
    view: &'a CameraView,
    output: Option<&'a CameraOutput>,
    pose: Option<TransformCameraPose>,
}

fn committed<'a>(snapshot: &'a CallbackSnapshot, id: &str) -> Option<Committed<'a>> {
    let slot = &snapshot.lookup.cameras[*snapshot.lookup.camera_indices.get(id)?];
    let (view, output) = snapshot.lookup.scene.objects[slot.owner]
        .components
        .iter()
        .find(|component| component.id == id)
        .and_then(|component| match &component.kind {
            Component::Camera { view, output, .. } => Some((view, output.as_ref())),
            _ => None,
        })?;
    // Follow and aimed cameras publish the pose they drew with.
    let sample = snapshot
        .chase_cameras
        .as_deref()
        .and_then(|samples| rot_scene::chase_sample(samples, id))
        .map(|sample| sample.pose);
    let pose = sample.or_else(|| {
        let owner = slot.owner;
        match view {
            CameraView::Transform(lens) => {
                let mut pose = lens
                    .resolve_pose(
                        snapshot.world_matrices[owner],
                        snapshot.world_rotations[owner],
                    )
                    .ok()?;
                if let (TransformLens::Perspective(_), Some(&fov)) =
                    (lens, snapshot.visual_overrides.camera_fovs.get(id))
                {
                    pose.projection =
                        rot_scene::component_scene::TransformProjection::Perspective {
                            vertical_fov_degrees: fov,
                        };
                }
                Some(pose)
            }
            CameraView::Orbit(orbit) => {
                let target = orbit
                    .followed_target()
                    .and_then(|target| snapshot.lookup.ids.get(target))
                    .map(|&index| snapshot.world_matrices[index].w_axis.truncate().to_array());
                orbit
                    .resolve_world_anchor(target)
                    .ok()
                    .map(camera_screen::orbit_pose)
            }
            CameraView::ThirdPersonFollow(follow) => {
                let index = *snapshot.lookup.ids.get(&follow.target)?;
                let arm = follow
                    .resolve_arm(
                        snapshot.world_matrices[index],
                        snapshot.world_rotations[index],
                    )
                    .ok()?;
                arm.pose(arm.distance, None).ok()
            }
        }
    });
    Some(Committed { view, output, pose })
}

fn fixed_aspect(view: &CameraView) -> Option<f32> {
    match view {
        CameraView::Transform(TransformLens::Perspective(lens)) => lens.aspect_ratio,
        CameraView::Transform(TransformLens::Orthographic(lens)) => lens.aspect_ratio,
        CameraView::Orbit(_) | CameraView::ThirdPersonFollow(_) => None,
    }
}

fn target(output: Option<&CameraOutput>) -> ScreenTarget {
    match output {
        None => ScreenTarget::Gameplay { viewport: None },
        Some(CameraOutput::Viewport {
            rect,
            primary: true,
            ..
        }) => ScreenTarget::Gameplay {
            viewport: Some(*rect),
        },
        Some(CameraOutput::Viewport { rect, .. }) => ScreenTarget::Viewport { rect: *rect },
        Some(CameraOutput::Texture { size, .. }) => ScreenTarget::Texture { size: *size },
    }
}

fn effectively_enabled(snapshot: &CallbackSnapshot, mut index: usize) -> bool {
    loop {
        if !snapshot.lookup.scene.objects[index].enabled {
            return false;
        }
        match snapshot.lookup.parents[index] {
            Some(parent) => index = parent,
            None => return true,
        }
    }
}

/// The Game view as the frame drew it: the active camera's bars and
/// viewport, and whether other viewports share the screen.
fn game_screen(snapshot: &CallbackSnapshot) -> Option<GameScreen> {
    let size = snapshot.input.game_screen()?;
    let active = snapshot
        .lookup
        .active_camera
        .as_deref()
        .and_then(|id| committed(snapshot, id));
    let active_viewport = active.as_ref().and_then(|active| match active.output {
        Some(CameraOutput::Viewport {
            rect,
            primary: true,
            ..
        }) => Some(*rect),
        _ => None,
    });
    let others = snapshot.lookup.cameras.iter().any(|slot| {
        slot.authored_enabled
            && !slot.primary
            && effectively_enabled(snapshot, slot.owner)
            && committed(snapshot, &slot.id)
                .is_some_and(|camera| matches!(camera.output, Some(CameraOutput::Viewport { .. })))
    });
    Some(GameScreen {
        size,
        split: active_viewport.is_some() || others,
        active_aspect: active.and_then(|active| fixed_aspect(active.view)),
        active_viewport,
    })
}

impl CameraHandle {
    /// The committed pose and the rectangle it draws into, or `None` when
    /// it has no place on a screen.
    fn screen_view(
        &self,
        snapshot: &CallbackSnapshot,
        name: &str,
    ) -> mlua::Result<Option<(TransformCameraPose, ScreenView)>> {
        if self.index_in(snapshot).is_none() {
            return Err(mlua::Error::runtime(format!(
                "{name} requires a Camera from the current Play session"
            )));
        }
        let Some(camera) = committed(snapshot, &self.id) else {
            return Ok(None);
        };
        let Some(pose) = camera.pose else {
            return Ok(None);
        };
        let screen = game_screen(snapshot);
        Ok(
            ScreenView::resolve(screen.as_ref(), target(camera.output), pose.aspect_ratio)
                .map(|view| (pose, view)),
        )
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(value) => Some(*value as f64),
        Value::Number(value) => Some(*value),
        _ => None,
    }
    .filter(|value| value.is_finite())
}

fn vector(lua: &Lua, values: [f64; 3]) -> mlua::Result<Value> {
    Ok(Value::Table(lua.create_sequence_from(values)?))
}

const SHAKE_USAGE: &str = "shake takes { strength = 0 to 10, seconds = 0 to 60, \
     frequency = 0 to 60 (default 15), seed = whole number (optional) }";

/// Read `{ strength, seconds, frequency, seed }`; zero or negative
/// strength or seconds are refused rather than ignored.
fn shake_write(id: &str, options: &Value) -> mlua::Result<super::super::runtime_shake::ShakeWrite> {
    use rot_scene::camera_shake::{DEFAULT_FREQUENCY, MAX_FREQUENCY, MAX_SECONDS, MAX_STRENGTH};
    let refuse = || mlua::Error::runtime(SHAKE_USAGE);
    let Value::Table(table) = options else {
        return Err(refuse());
    };
    for pair in table.pairs::<Value, Value>() {
        let (key, _) = pair?;
        let known = match &key {
            Value::String(key) => matches!(
                key.to_str()?.as_ref(),
                "strength" | "seconds" | "frequency" | "seed"
            ),
            _ => false,
        };
        if !known {
            return Err(refuse());
        }
    }
    let field = |name: &str, max: f64, default: Option<f64>| -> mlua::Result<f64> {
        match table.raw_get::<Value>(name)? {
            Value::Nil => default.ok_or_else(refuse),
            value => number(&value)
                .filter(|value| *value > 0.0 && *value <= max)
                .ok_or_else(refuse),
        }
    };
    let seed = match table.raw_get::<Value>("seed")? {
        Value::Nil => None,
        Value::Integer(seed) if seed >= 0 => Some(seed as u64),
        Value::Number(seed) if seed >= 0.0 && seed.fract() == 0.0 && seed < 9.0e15 => {
            Some(seed as u64)
        }
        _ => return Err(refuse()),
    };
    Ok(super::super::runtime_shake::ShakeWrite {
        camera: id.into(),
        strength: field("strength", MAX_STRENGTH, None)?,
        seconds: field("seconds", MAX_SECONDS, None)?,
        frequency: field("frequency", MAX_FREQUENCY, Some(DEFAULT_FREQUENCY))?,
        seed,
    })
}

pub(super) fn add_methods<M: UserDataMethods<CameraHandle>>(methods: &mut M) {
    methods.add_method("shake", |lua, handle, options: Value| {
        let snapshot = current_callback(lua)?;
        if handle.index_in(&snapshot).is_none() {
            return Err(mlua::Error::runtime(
                "shake requires a Camera from the current Play session",
            ));
        }
        let write = shake_write(&handle.id, &options)?;
        snapshot.writes_dirty.set(true);
        snapshot.writes.borrow_mut().cameras.shakes.push(write);
        Ok(())
    });
    methods.add_method(
        "screen_ray",
        |lua, handle, (x, y): (Value, Value)| -> mlua::Result<MultiValue> {
            let snapshot = current_callback(lua)?;
            // `camera:screen_ray(host.mouse_position())` with no pointer.
            if x.is_nil() {
                return Ok(MultiValue::from_vec(vec![Value::Nil]));
            }
            let (Some(x), Some(y)) = (number(&x), number(&y)) else {
                return Err(mlua::Error::runtime(
                    "screen_ray requires finite pixel coordinates x, y",
                ));
            };
            let ray = handle
                .screen_view(&snapshot, "screen_ray")?
                .and_then(|(pose, view)| camera_screen::screen_ray(&pose, &view, [x, y]));
            Ok(MultiValue::from_vec(match ray {
                Some(ray) => vec![vector(lua, ray.origin)?, vector(lua, ray.direction)?],
                None => vec![Value::Nil],
            }))
        },
    );
    methods.add_method(
        "world_to_screen",
        |lua, handle, point: Value| -> mlua::Result<MultiValue> {
            let snapshot = current_callback(lua)?;
            let point = match &point {
                Value::Table(table) if table.raw_len() == 3 => {
                    let mut values = [0.0; 3];
                    for (index, value) in values.iter_mut().enumerate() {
                        *value = number(&table.raw_get::<Value>(index as i64 + 1)?).ok_or_else(
                            || {
                                mlua::Error::runtime(
                                    "world_to_screen requires a point {x, y, z} of finite numbers",
                                )
                            },
                        )?;
                    }
                    values
                }
                _ => {
                    return Err(mlua::Error::runtime(
                        "world_to_screen requires a point {x, y, z} of finite numbers",
                    ))
                }
            };
            let Some(screen) = handle
                .screen_view(&snapshot, "world_to_screen")?
                .and_then(|(pose, view)| camera_screen::world_to_screen(&pose, &view, point))
            else {
                return Ok(MultiValue::from_vec(vec![Value::Nil]));
            };
            let [x, y] = screen.pixel.map_or([Value::Nil, Value::Nil], |[x, y]| {
                [Value::Number(x), Value::Number(y)]
            });
            Ok(MultiValue::from_vec(vec![
                x,
                y,
                Value::Number(screen.depth),
                Value::Boolean(screen.visible),
            ]))
        },
    );
}
