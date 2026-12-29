//! The pointer on a Canvas in the world.
//!
//! Who gets a press, in this order: the window's own controls and menus, a
//! control of the Canvas on screen, the nearest canvas in the world that
//! draws something under the pointer, and last the game's Input Actions. A
//! canvas in the world takes it only within its Reach, from the side it
//! reads from (or either, double sided), with no solid collider on its
//! Blocked By layers in front, and only where it has a control. One with no
//! controls at all never takes it, nor keeps it from one behind.
use super::*;
use egui::{Event, PointerButton, Pos2};
use rot_render::GameUiView;
use rot_scene::camera_screen::screen_ray;
use rot_scene::game_ui::world::{UiWorldHit, UiWorldView};
use rot_scene::game_ui::UiSession;

use crate::{GameUiInput, NativeActionInput};

/// Something this close in front of a canvas does not block it: the wall it
/// hangs on, or the door it is part of.
const BLOCK_GAP: f64 = 0.02;

/// Whose events move the pointer.
pub enum WorldPointer<'a> {
    /// Something else has it: a menu, or the window's own controls.
    None,
    /// The window's free pointer.
    Free,
    /// The game locked the mouse: the middle of the view it plays in is the
    /// pointer.
    Locked(&'a mut NativeActionInput),
}

/// A press that began on a canvas, and ends there.
struct Held {
    canvas: String,
    /// The view it began in.
    camera: Option<String>,
    /// Where it last was on the canvas.
    at: Pos2,
}

#[derive(Default)]
pub(super) struct Pointer {
    over: Option<String>,
    held: Option<Held>,
    /// The window's frame this last ran in.
    frame: Option<u64>,
}

/// A canvas under the pointer, and where on its picture.
struct Target {
    canvas: usize,
    camera: Option<String>,
    at: Pos2,
}

impl GameUiWorld {
    /// Whether a press that began on a canvas is still held.
    pub fn owns_pointer(&self) -> bool {
        self.lock()
            .is_some_and(|canvases| canvases.pointer.held.is_some())
    }

    /// Let go of a held press without a click.
    pub fn cancel_input(&mut self) {
        if let Some(mut canvases) = self.lock() {
            canvases.pointer = Pointer::default();
            for canvas in canvases.canvases.values_mut() {
                canvas.navigation = None;
            }
        }
    }

    /// Give this frame's pointer to the canvas under it. What a canvas took
    /// is removed from the window's input, or from the locked mouse's, so
    /// the game's own Input Actions do not see it. Call it after the Canvas
    /// on screen had its turn, with [`Self::painter`] called this frame.
    ///
    /// `views` are the pictures the game shows, topmost last
    /// ([`rot_render::game_ui_views`]). `screen_ui` is the navigation of the
    /// Canvas on screen, while there is one that takes the pointer.
    pub fn interact(
        &mut self,
        ctx: &egui::Context,
        frame: &Arc<UiWorldFrame>,
        views: &[GameUiView],
        screen_ui: Option<&GameUiNavigation>,
        session: &UiSession,
        pointer: WorldPointer<'_>,
    ) -> GameUiInput {
        let Some(mut canvases) = self.lock() else {
            return GameUiInput::default();
        };
        if canvases.pointer.frame == Some(ctx.cumulative_frame_nr()) {
            return GameUiInput {
                pointer: canvases.pointer.held.is_some(),
                ..Default::default()
            };
        }
        canvases.pointer.frame = Some(ctx.cumulative_frame_nr());
        // A paused game leaves its world alone.
        let pointer = if session.paused {
            WorldPointer::None
        } else {
            pointer
        };
        // A locked mouse points at the middle of the player's own view, and
        // not at one drawn over it.
        let mut views = views;
        let mut middle = None;
        let events = match &pointer {
            WorldPointer::None => Vec::new(),
            WorldPointer::Free => pointer_events(ctx),
            WorldPointer::Locked(native) => {
                let own = views.iter().position(|view| view.primary);
                views = own.map_or(&[], |own| &views[own..=own]);
                middle = Some(views.first().map(|view| view.rect.center()));
                native.locked_pointer_events(ctx)
            }
        };
        let scene = Scene {
            frame,
            views,
            screen_ui: screen_ui.filter(|_| middle.is_none()),
            session: UiSession {
                focus: None,
                dropdown: None,
                ..session.clone()
            },
        };
        let mut input = GameUiInput::default();
        let mut taken = Vec::new();
        let mut presses = Vec::new();
        if matches!(pointer, WorldPointer::None) {
            canvases.leave(&scene, &mut input);
        } else {
            let hover = ctx.input(|input| input.pointer.hover_pos());
            let mut place = middle.unwrap_or(hover);
            for (index, event) in events {
                match &event {
                    Event::PointerMoved(at) => {
                        place = middle.unwrap_or(Some(*at));
                        continue;
                    }
                    Event::PointerGone => {
                        place = middle.flatten();
                        continue;
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        ..
                    } => place = middle.unwrap_or(Some(*pos)),
                    Event::MouseWheel { .. } => {}
                    _ => continue,
                }
                if canvases.point(&scene, place, Some(&event), &mut input) {
                    taken.push(index);
                    if let Event::PointerButton {
                        pos, pressed: true, ..
                    } = event
                    {
                        presses.push(pos);
                    }
                }
            }
            // Once more where it is now: the canvas or the camera may have
            // moved under a pointer that did not.
            canvases.point(&scene, middle.unwrap_or(hover), None, &mut input);
            // A finger the system took away does not click what it held.
            if canvases.pointer.held.is_some() && crate::native_touch::finger_cancelled(ctx) {
                canvases.leave(&scene, &mut input);
            }
        }
        // A slider is asked again where the pointer rests, and says the same.
        input.events.dedup_by(|next, last| {
            matches!(next, rot_scene::game_ui::UiInput::ValueChanged(..)) && next == last
        });
        canvases.settle();
        if !taken.is_empty() {
            crate::game_ui_device::note_keyboard(ctx);
            crate::native_touch::note_presses(ctx, &presses);
            match pointer {
                WorldPointer::Locked(native) => native.remove_locked_events(ctx, &taken),
                _ => remove_events(ctx, &taken),
            }
        }
        input.pointer |= canvases.pointer.held.is_some();
        input
    }
}

/// The pointer's events in the window's input, with their places in it.
pub(crate) fn pointer_events(ctx: &egui::Context) -> Vec<(usize, Event)> {
    ctx.input(|input| {
        input
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| {
                matches!(
                    event,
                    Event::PointerMoved(_)
                        | Event::PointerGone
                        | Event::PointerButton { .. }
                        | Event::MouseWheel { .. }
                )
            })
            .map(|(index, event)| (index, event.clone()))
            .collect()
    })
}

pub(crate) fn remove_events(ctx: &egui::Context, taken: &[usize]) {
    ctx.input_mut(|input| {
        let mut index = 0;
        input.events.retain(|_| {
            index += 1;
            !taken.contains(&(index - 1))
        });
    });
}

struct Scene<'a> {
    frame: &'a UiWorldFrame,
    views: &'a [GameUiView],
    /// The Canvas on screen, while the pointer is free: its controls win.
    screen_ui: Option<&'a GameUiNavigation>,
    session: UiSession,
}

impl Scene<'_> {
    /// Where the ray under `at` meets a canvas, through one view.
    fn meet(&self, view: &GameUiView, canvas: usize, at: Pos2) -> Option<UiWorldHit> {
        let entry = &self.frame.plan.canvases[canvas];
        let object = self.frame.objects[canvas].as_ref()?;
        let camera = UiWorldView::from_pose(&view.pose)?;
        let surface = entry.settings.surface(object, &camera)?;
        let ray = screen_ray(
            &view.pose,
            &view.screen(),
            [f64::from(at.x), f64::from(at.y)],
        )?;
        surface.meet(ray.origin.into(), ray.direction.into())
    }

    /// Whether anything keeps the pointer in `view` off a canvas it meets.
    fn out_of_reach(&self, view: &GameUiView, canvas: usize, at: Pos2, hit: &UiWorldHit) -> bool {
        let settings = &self.frame.plan.canvases[canvas].settings;
        let Some(ray) = screen_ray(
            &view.pose,
            &view.screen(),
            [f64::from(at.x), f64::from(at.y)],
        ) else {
            return true;
        };
        let origin = glam::DVec3::from_array(ray.origin);
        // Reach counts from the camera, not from its near plane.
        let start = origin.distance(glam::DVec3::from_array(view.pose.eye.map(f64::from)));
        let start = match view.pose.projection {
            rot_scene::component_scene::TransformProjection::Perspective { .. } => start,
            rot_scene::component_scene::TransformProjection::Orthographic { .. } => 0.0,
        };
        !(hit.front || settings.double_sided)
            || hit.distance + start > f64::from(settings.reach)
            || self.frame.blocker.as_ref().is_some_and(|blocker| {
                let distance = hit.distance - BLOCK_GAP;
                distance > 0.0
                    && blocker.blocks(origin, ray.direction.into(), distance, settings.blocked_by)
            })
    }
}

/// A place on a canvas in its picture's pixels.
fn pixel(at: [f64; 2], pixels: [u32; 2]) -> Pos2 {
    pos2(
        (at[0] * f64::from(pixels[0])) as f32,
        (at[1] * f64::from(pixels[1])) as f32,
    )
}

impl Canvases {
    /// Move the pointer to `place` in the window, and there send `event`: a
    /// button or the wheel. True when a canvas took the event.
    fn point(
        &mut self,
        scene: &Scene<'_>,
        place: Option<Pos2>,
        event: Option<&Event>,
        input: &mut GameUiInput,
    ) -> bool {
        let (press, release) = match event {
            Some(Event::PointerButton { pressed, .. }) => (*pressed, !*pressed),
            _ => (false, false),
        };
        let was_held = self.pointer.held.is_some();
        let target = if was_held {
            self.held_target(scene, place)
        } else {
            place.and_then(|place| self.target(scene, place))
        };
        let Some(target) = target else {
            self.leave(scene, input);
            // Its canvas went away under a held press: the release is still
            // the canvas's, not the game's.
            return was_held && release;
        };
        let object = scene.frame.plan.canvases[target.canvas].object.clone();
        if self.pointer.over.as_ref() != Some(&object) {
            self.gone(scene, input);
            self.pointer.over = Some(object.clone());
        }
        let mut events = vec![Event::PointerMoved(target.at)];
        events.extend(event.map(|event| {
            let mut event = event.clone();
            if let Event::PointerButton { pos, .. } = &mut event {
                *pos = target.at;
            }
            event
        }));
        let took = self.send(scene, target.canvas, events, input);
        if press && took {
            self.pointer.held = Some(Held {
                canvas: object,
                camera: target.camera,
                at: target.at,
            });
        } else if release {
            self.pointer.held = None;
        } else if let Some(held) = &mut self.pointer.held {
            held.at = target.at;
        }
        took || was_held && release
    }

    /// The nearest canvas in reach that draws something at `place`, when a
    /// control or a scrolling group is there.
    fn target(&mut self, scene: &Scene<'_>, place: Pos2) -> Option<Target> {
        if scene.screen_ui.is_some_and(|ui| ui.covers(place)) {
            return None;
        }
        // Views overlap; the pointer is in the one on top.
        let view = scene
            .views
            .iter()
            .rev()
            .find(|view| view.rect.contains(place))?;
        let mut met: Vec<_> = scene
            .frame
            .shown()
            .filter(|(_, entry, _)| entry.takes_pointer() && !view.hides(&entry.object))
            .filter_map(|(canvas, ..)| {
                let hit = scene.meet(view, canvas, place)?;
                hit.inside().then_some((canvas, hit))
            })
            .collect();
        met.sort_by(|a, b| a.1.distance.total_cmp(&b.1.distance));
        for (canvas, hit) in met {
            if scene.out_of_reach(view, canvas, place, &hit) {
                continue;
            }
            let entry = &scene.frame.plan.canvases[canvas];
            let at = pixel(hit.at, entry.settings.pixels());
            self.lay_out(scene, canvas);
            let Some(navigation) = self
                .canvases
                .get(&entry.object)
                .and_then(|canvas| canvas.navigation.as_ref())
            else {
                continue;
            };
            if navigation.covers(at) {
                return Some(Target {
                    canvas,
                    camera: view.camera.clone(),
                    at,
                });
            }
            // A panel in front keeps the pointer from what is behind it.
            if navigation.draws_at(at) {
                return None;
            }
        }
        None
    }

    /// Where a held press is on its canvas, also past the canvas's edges.
    /// None once the canvas is gone.
    fn held_target(&self, scene: &Scene<'_>, place: Option<Pos2>) -> Option<Target> {
        let held = self.pointer.held.as_ref()?;
        let (canvas, entry, _) = scene
            .frame
            .shown()
            .find(|(_, entry, _)| entry.object == held.canvas)?;
        let view = scene
            .views
            .iter()
            .find(|view| view.camera == held.camera)
            .or(scene.views.last());
        let at = view.zip(place).and_then(|(view, place)| {
            let hit = scene.meet(view, canvas, view.rect.clamp(place))?;
            Some(pixel(hit.at, entry.settings.pixels()))
        });
        Some(Target {
            canvas,
            camera: held.camera.clone(),
            at: at.unwrap_or(held.at),
        })
    }

    /// The pointer is on no canvas.
    fn leave(&mut self, scene: &Scene<'_>, input: &mut GameUiInput) {
        self.gone(scene, input);
        self.pointer.over = None;
        if let Some(held) = self.pointer.held.take() {
            if let Some(navigation) = self
                .canvases
                .get_mut(&held.canvas)
                .and_then(|canvas| canvas.navigation.as_mut())
            {
                navigation.cancel_input();
            }
        }
    }

    /// Tell the canvas the pointer was on that it left.
    fn gone(&mut self, scene: &Scene<'_>, input: &mut GameUiInput) {
        let over = self.pointer.over.take();
        let canvas = over.and_then(|over| {
            let mut canvases = scene.frame.plan.canvases.iter();
            canvases.position(|entry| entry.object == over)
        });
        if let Some(canvas) = canvas {
            self.send(scene, canvas, vec![Event::PointerGone], input);
        }
    }

    /// Find a canvas's controls where they are now.
    fn lay_out(&mut self, scene: &Scene<'_>, index: usize) {
        self.settle_fonts();
        let entry = &scene.frame.plan.canvases[index];
        let Some(canvas) = self.canvases.get_mut(&entry.object) else {
            return;
        };
        let pixels = entry.settings.pixels();
        let ui = fitted(
            &mut self.painter,
            &mut canvas.fit,
            &self.context,
            scene.frame.ui(index),
            entry,
            pixels,
        );
        let fresh = canvas.navigation.is_none();
        let navigation = canvas
            .navigation
            .get_or_insert_with(GameUiNavigation::in_the_world);
        // The first pass reads how far its lists have scrolled, and the
        // second places what is on them.
        for _ in 0..=usize::from(fresh) {
            navigation.lay_out(&ui, whole(pixels), &scene.session);
        }
    }

    /// Give events to one canvas's controls. True when one was taken.
    fn send(
        &mut self,
        scene: &Scene<'_>,
        index: usize,
        events: Vec<Event>,
        input: &mut GameUiInput,
    ) -> bool {
        self.lay_out(scene, index);
        let entry = &scene.frame.plan.canvases[index];
        let pixels = entry.settings.pixels();
        let mut result = GameUiInput::default();
        self.pass(events, |canvases, ui| {
            let Some(canvas) = canvases.canvases.get_mut(&entry.object) else {
                return;
            };
            let frame = fitted(
                &mut canvases.painter,
                &mut canvas.fit,
                ui.ctx(),
                scene.frame.ui(index),
                entry,
                pixels,
            );
            if let Some(navigation) = &mut canvas.navigation {
                let sent = navigation.interact(
                    ui,
                    whole(pixels),
                    Some(&frame),
                    &scene.session,
                    None,
                    false,
                    true,
                    false,
                );
                result.events.extend(sent.events);
                result.pointer |= sent.pointer;
            }
        });
        input.events.append(&mut result.events);
        input.pointer |= result.pointer;
        result.pointer
    }

    /// Forget the controls of canvases the pointer has left, once the game
    /// has answered what they told it.
    fn settle(&mut self) {
        let over = self.pointer.over.as_deref();
        for (id, canvas) in &mut self.canvases {
            if over != Some(id) && canvas.navigation.as_ref().is_some_and(|ui| ui.settled()) {
                canvas.navigation = None;
            }
        }
    }
}

#[cfg(test)]
#[path = "game_ui_world_input_tests.rs"]
mod tests;
