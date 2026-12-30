//! Making a World Part ready beside the game.
//!
//! What takes long (its assets, its objects with their own IDs, the collision
//! shapes of its meshes) is done on another thread from the tick that finds
//! the part near. The tick that places it is fixed beforehand, so a slow
//! machine changes no result: that tick takes over work nobody has begun, and
//! waits for work that is under way.
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use glam::{DMat4, DQuat, EulerRot};
use rot_scene::component_scene::{
    Component, ObjectNode, RigidBodyType, RuntimePrefab, RuntimePrefabInstance,
};
use rot_scene::{ColliderShape, Transform};

use crate::part_assets::{PartAssets, PartContent};
use crate::physics::mesh_basis;
use crate::physics_mesh::CookedShapes;
use crate::CollisionMeshes;

/// What to make ready.
#[derive(Clone)]
pub(crate) struct Order {
    pub(crate) prefab: RuntimePrefab,
    pub(crate) asset: String,
    pub(crate) root: String,
    /// The World Part's object, and where it stands.
    pub(crate) owner: String,
    pub(crate) world: DMat4,
    pub(crate) rotation: DQuat,
    pub(crate) meshes: CollisionMeshes,
    /// The part's scene file, and what reads its content.
    pub(crate) scene: String,
    pub(crate) assets: Option<Arc<dyn PartAssets>>,
    /// Stands for a slow disk in tests.
    #[cfg(test)]
    pub(crate) delay: std::time::Duration,
}

/// A part ready to be placed.
pub(crate) struct Prepared {
    pub(crate) instance: RuntimePrefabInstance,
    pub(crate) cooked: Arc<CookedShapes>,
    pub(crate) content: Option<Arc<PartContent>>,
}

enum State {
    Waiting(Box<Order>),
    Running,
    Done(Option<Result<Prepared, String>>),
}

/// One order, done once by whoever takes it first.
pub(crate) struct Job {
    state: Mutex<State>,
    done: Condvar,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Job")
    }
}

impl Job {
    pub(crate) fn new(order: Order) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::Waiting(Box::new(order))),
            done: Condvar::new(),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self) {
        let order = {
            let mut state = self.state();
            if !matches!(*state, State::Waiting(_)) {
                return;
            }
            let State::Waiting(order) = std::mem::replace(&mut *state, State::Running) else {
                unreachable!("checked above");
            };
            order
        };
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepare(*order)))
            .unwrap_or_else(|_| Err("it could not be made ready".into()));
        *self.state() = State::Done(Some(made));
        self.done.notify_all();
    }

    /// The part, waiting for it or making it here when nobody has begun.
    pub(crate) fn finish(&self) -> Result<Prepared, String> {
        self.run();
        let mut state = self.state();
        loop {
            if let State::Done(made) = &mut *state {
                return made
                    .take()
                    .unwrap_or_else(|| Err("it was placed before".into()));
            }
            state = self
                .done
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Begin `jobs` on other threads, at most as many as there are processors.
/// Without a thread each is done by the tick that needs it.
pub(crate) fn begin(jobs: Vec<Arc<Job>>) {
    if jobs.is_empty() {
        return;
    }
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    let jobs: Arc<[_]> = jobs.into();
    for _ in 0..jobs.len().min(processors.saturating_sub(1).max(1)) {
        let jobs = Arc::clone(&jobs);
        let _ = std::thread::Builder::new()
            .name("world-part".into())
            .spawn(move || jobs.iter().for_each(|job| job.run()));
    }
}

fn prepare(order: Order) -> Result<Prepared, String> {
    #[cfg(test)]
    std::thread::sleep(order.delay);
    let content = match &order.assets {
        Some(assets) => Some(assets.load(&order.scene)?),
        None => None,
    };
    let instance = order
        .prefab
        .instantiate(
            &order.asset,
            &order.root,
            Transform::default(),
            Some(order.owner.clone()),
        )
        .map_err(|error| error.to_string())?;
    let mut cooked = CookedShapes::default();
    cook(&instance.objects, &order, content.as_deref(), &mut cooked);
    Ok(Prepared {
        instance,
        cooked: Arc::new(cooked),
        content,
    })
}

/// The shapes of the part's own meshes as they will stand. What is not
/// foreseen here is cooked by the tick that places the part.
fn cook(
    objects: &[ObjectNode],
    order: &Order,
    content: Option<&PartContent>,
    cooked: &mut CookedShapes,
) {
    let row: std::collections::HashMap<&str, usize> = objects
        .iter()
        .enumerate()
        .map(|(row, object)| (object.id.as_str(), row))
        .collect();
    for object in objects {
        let shapes = object.components.iter().filter_map(|component| {
            let Component::Collider { shape, .. } = &component.kind else {
                return None;
            };
            let ColliderShape::Mesh { convex } = shape else {
                return None;
            };
            Some(*convex)
        });
        for convex in shapes {
            let Some(rot_scene::component_scene::Geometry::Imported { asset }) =
                object.collider_geometry()
            else {
                continue;
            };
            let own = content.and_then(|content| content.meshes.get(asset));
            let Some(mesh) = order.meshes.get(asset).or(own) else {
                continue;
            };
            // From the object up to the part's root.
            let chain: Vec<&ObjectNode> = std::iter::successors(Some(object), |object| {
                let parent = object.parent.as_deref()?;
                row.get(parent).map(|&row| &objects[row])
            })
            .collect();
            let (world, rotation) = chain.iter().rev().fold(
                (order.world, order.rotation),
                |(world, rotation), object| {
                    let [x, y, z] = object.transform.rotation.map(f64::from);
                    (
                        world * object.transform.affine_matrix(),
                        rotation * DQuat::from_euler(EulerRot::ZYX, z, y, x),
                    )
                },
            );
            let body = chain
                .iter()
                .flat_map(|object| &object.components)
                .find_map(|component| match &component.kind {
                    Component::RigidBody { body_type, .. } if component.enabled => Some(*body_type),
                    _ => None,
                });
            let convex = convex || body == Some(RigidBodyType::Dynamic);
            cooked.cook(
                mesh,
                mesh_basis(world, rotation),
                convex,
                std::iter::empty(),
            );
        }
    }
}
