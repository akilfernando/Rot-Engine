//! Walkable Ground while editing: the outline of the scene as authored,
//! baked on a worker thread. An edit makes the outline stale; the bake for
//! it starts once edits settle, and the old outline stays until it is done.
use super::super::super::ComponentWorkspace;
use crate::{console::Level, strings::Text};
use eframe::egui;
use rot_behavior::{
    nav_preview::{walkable_outline, WalkablePreview},
    physics_debug::Snapshot,
    CollisionMeshes,
};
use rot_scene::component_scene::ComponentScene;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// Scene revision and asset revision an outline was baked for.
type Key = (u64, u64);
type Outcome = Result<WalkablePreview, String>;

/// How long the scene must stay unchanged before a new bake starts.
const SETTLE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct NavOverlay {
    shown: Option<(Key, WalkablePreview)>,
    job: Option<Job>,
    /// The key the scene changed to, and when.
    settling: Option<(Key, Instant)>,
    /// The last key a bake finished for, with an outline or an error.
    finished: Option<Key>,
}

struct Job {
    key: Key,
    cancel: Arc<AtomicBool>,
    result: Receiver<Outcome>,
}

impl Drop for Job {
    /// The worker sees the flag within one row of cells and ends; nothing
    /// waits for it.
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Poll {
    Idle,
    /// Check again after this long.
    Wait(Duration),
    /// The bake for the current scene failed.
    Failed(String),
}

impl NavOverlay {
    pub(super) fn outline(&self) -> Option<&WalkablePreview> {
        self.shown.as_ref().map(|(_, preview)| preview)
    }

    pub(super) fn current(&self, key: Key) -> Option<&WalkablePreview> {
        self.shown
            .as_ref()
            .filter(|(baked, _)| *baked == key)
            .map(|(_, preview)| preview)
    }

    /// Cancel any bake and start no other.
    pub(super) fn stop(&mut self) {
        self.job = None;
        self.settling = None;
    }

    /// Collect a finished bake and start the one `key` needs. `spawn`
    /// starts a bake that sends its outcome once, and stops early when its
    /// flag is set.
    pub(super) fn poll(
        &mut self,
        key: Key,
        now: Instant,
        spawn: impl FnOnce(Arc<AtomicBool>) -> Receiver<Outcome>,
    ) -> Poll {
        let mut failed = None;
        let outcome = self
            .job
            .as_ref()
            .and_then(|job| match job.result.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(String::new())),
            });
        if let Some(outcome) = outcome {
            let job = self.job.take().expect("a job sent its outcome");
            // A bake for an older scene is discarded.
            if job.key == key {
                self.finished = Some(key);
                match outcome {
                    Ok(preview) => self.shown = Some((key, preview)),
                    Err(error) => {
                        self.shown = None;
                        failed = Some(error);
                    }
                }
            }
        }
        if self.job.as_ref().is_some_and(|job| job.key != key) {
            self.job = None;
        }
        if let Some(error) = failed {
            return Poll::Failed(error);
        }
        if self.finished == Some(key) || self.job.is_some() {
            self.settling = None;
            return Poll::Idle;
        }
        // The first outline starts at once; after an edit, wait for the
        // scene to settle.
        if self.finished.is_some() {
            let since = match self.settling {
                Some((settling, since)) if settling == key => since,
                _ => {
                    self.settling = Some((key, now));
                    now
                }
            };
            let waited = now.saturating_duration_since(since);
            if waited < SETTLE {
                return Poll::Wait(SETTLE - waited);
            }
        }
        self.settling = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let result = spawn(Arc::clone(&cancel));
        self.job = Some(Job {
            key,
            cancel,
            result,
        });
        Poll::Idle
    }
}

/// Bake on a new thread; the repaint shows the outline when it lands.
fn spawn_bake(
    scene: Arc<ComponentScene>,
    meshes: CollisionMeshes,
    ctx: egui::Context,
    cancel: Arc<AtomicBool>,
) -> Receiver<Outcome> {
    let (sender, result) = mpsc::channel();
    let failed = sender.clone();
    let spawned = std::thread::Builder::new()
        .name("walkable-ground".into())
        .spawn(move || {
            let outcome = walkable_outline(&scene, &meshes, Snapshot::WALKABLE_LIMIT, &cancel);
            if sender.send(outcome).is_ok() {
                ctx.request_repaint();
            }
        });
    if let Err(error) = spawned {
        let _ = failed.send(Err(error.to_string()));
    }
    result
}

impl ComponentWorkspace {
    /// Bake while editing a selected crossing or showing Walkable Ground.
    pub(in crate::scene_editor::component_workspace) fn walkable_ground_frame(
        &mut self,
        ctx: &egui::Context,
        editing: bool,
    ) {
        let selected_crossing = self
            .selected_index
            .and_then(|owner| self.session.scene().objects.get(owner))
            .is_some_and(|owner| {
                owner.components.iter().any(|component| {
                    matches!(
                        component.kind,
                        rot_scene::component_scene::Component::NavLink(_)
                    )
                })
            });
        let active = editing && (self.physics_debug.walkable || selected_crossing);
        // Hidden while a drag or scrub shows a pose the scene does not have
        // yet. A component number being dragged leaves the saved outline.
        self.physics_debug.preview_visible = active && !self.edit_pending_beside_value();
        if !active {
            self.physics_debug.preview.stop();
            return;
        }
        let key = (self.session.revision(), self.material_asset_revision());
        let (session, meshes) = (&self.session, &self.meshes);
        let preview = &mut self.physics_debug.preview;
        let poll = preview.poll(key, Instant::now(), |cancel| {
            spawn_bake(
                Arc::new(session.scene().clone()),
                Arc::new(meshes.clone()),
                ctx.clone(),
                cancel,
            )
        });
        match poll {
            Poll::Idle => {}
            Poll::Wait(after) => ctx.request_repaint_after(after),
            Poll::Failed(error) => self.console.push(
                Level::Warning,
                Text::PhysicsDebugWalkable.plain(),
                format!("{} {error}", Text::PhysicsDebugWalkableFailed.plain())
                    .trim_end()
                    .to_owned(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(edges: usize) -> WalkablePreview {
        WalkablePreview {
            segments: vec![[[0.0; 3], [1.0, 0.0, 0.0]]; edges],
            ..Default::default()
        }
    }

    /// Stands in for the worker: the test sends each bake's outcome itself.
    #[derive(Default)]
    struct Bakes(Vec<(Arc<AtomicBool>, mpsc::Sender<Outcome>)>);

    impl Bakes {
        fn spawn(&mut self) -> impl FnOnce(Arc<AtomicBool>) -> Receiver<Outcome> + '_ {
            |cancel| {
                let (sender, result) = mpsc::channel();
                self.0.push((cancel, sender));
                result
            }
        }
    }

    #[test]
    fn an_edit_invalidates_the_outline_and_a_second_edit_discards_the_first_bake() {
        let mut overlay = NavOverlay::default();
        let mut bakes = Bakes::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        // Ticking the box bakes at once.
        assert_eq!(overlay.poll((1, 0), at(0), bakes.spawn()), Poll::Idle);
        assert_eq!(bakes.0.len(), 1);
        assert_eq!(overlay.poll((1, 0), at(5), bakes.spawn()), Poll::Idle);
        assert_eq!(bakes.0.len(), 1, "one worker at a time");
        bakes.0[0].1.send(Ok(outline(1))).unwrap();
        overlay.poll((1, 0), at(10), bakes.spawn());
        assert_eq!(overlay.outline(), Some(&outline(1)));

        // An edit: the old outline stays while the scene settles.
        assert_eq!(
            overlay.poll((2, 0), at(20), bakes.spawn()),
            Poll::Wait(SETTLE)
        );
        assert_eq!(
            overlay.poll((2, 0), at(120), bakes.spawn()),
            Poll::Wait(Duration::from_millis(50))
        );
        assert_eq!(bakes.0.len(), 1);
        assert_eq!(overlay.outline(), Some(&outline(1)));
        assert_eq!(overlay.poll((2, 0), at(170), bakes.spawn()), Poll::Idle);
        assert_eq!(bakes.0.len(), 2, "the settled edit bakes");

        // A second edit during that bake cancels it; its outline is never
        // shown, even when it arrives.
        overlay.poll((3, 0), at(180), bakes.spawn());
        assert!(bakes.0[1].0.load(Relaxed), "the stale bake is cancelled");
        let _ = bakes.0[1].1.send(Ok(outline(2)));
        overlay.poll((3, 0), at(200), bakes.spawn());
        assert_eq!(overlay.outline(), Some(&outline(1)));
        // An asset change is an edit too.
        assert!(matches!(
            overlay.poll((3, 1), at(250), bakes.spawn()),
            Poll::Wait(_)
        ));
        overlay.poll((3, 1), at(400), bakes.spawn());
        assert_eq!(bakes.0.len(), 3);
        bakes.0[2].1.send(Ok(outline(3))).unwrap();
        overlay.poll((3, 1), at(410), bakes.spawn());
        assert_eq!(overlay.outline(), Some(&outline(3)));

        // A failed bake is reported once and not retried for that scene.
        overlay.poll((4, 1), at(420), bakes.spawn());
        overlay.poll((4, 1), at(600), bakes.spawn());
        bakes.0[3].1.send(Err("bad collider".into())).unwrap();
        assert_eq!(
            overlay.poll((4, 1), at(610), bakes.spawn()),
            Poll::Failed("bad collider".into())
        );
        assert_eq!(overlay.outline(), None);
        assert_eq!(overlay.poll((4, 1), at(900), bakes.spawn()), Poll::Idle);
        assert_eq!(bakes.0.len(), 4);

        // Unticking cancels a running bake.
        overlay.poll((5, 1), at(910), bakes.spawn());
        overlay.poll((5, 1), at(1100), bakes.spawn());
        assert_eq!(bakes.0.len(), 5);
        overlay.stop();
        assert!(bakes.0[4].0.load(Relaxed));
    }
}
