//! What was worked out from a mesh, kept for as long as the mesh lives.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use rot_assets::Mesh;

/// Answers by the mesh they were worked out from. A mesh never changes
/// behind its `Arc`, so an answer stays true. An entry keeps only the
/// address of its mesh taken, not the mesh.
pub struct MeshMemory<T> {
    known: Mutex<Option<Known<T>>>,
}

struct Known<T> {
    by_address: HashMap<usize, (Weak<Mesh>, T)>,
    /// The next look for meshes that are gone, in entries.
    tidy_at: usize,
}

/// Entries kept without looking whether their meshes are gone.
const FEW: usize = 64;

impl<T: Clone> MeshMemory<T> {
    pub const fn new() -> Self {
        Self {
            known: Mutex::new(None),
        }
    }

    /// The answer for a mesh, from `find` the first time. Two threads that
    /// ask at once may both work it out; neither waits for the other.
    pub fn get(&self, mesh: &Arc<Mesh>, find: impl FnOnce(&Arc<Mesh>) -> T) -> T {
        // The weak reference holds the address, so no other mesh has it.
        let address = Arc::as_ptr(mesh) as usize;
        let known = || {
            self.known
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
        };
        if let Some((_, answer)) = known()
            .as_ref()
            .and_then(|known| known.by_address.get(&address))
        {
            return answer.clone();
        }
        let answer = find(mesh);
        let mut known = known();
        let known = known.get_or_insert_with(|| Known {
            by_address: HashMap::new(),
            tidy_at: FEW,
        });
        if known.by_address.len() >= known.tidy_at {
            known
                .by_address
                .retain(|_, (mesh, _)| mesh.strong_count() > 0);
            known.tidy_at = (known.by_address.len() * 2).max(FEW);
        }
        known
            .by_address
            .insert(address, (Arc::downgrade(mesh), answer.clone()));
        answer
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.known
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |known| known.by_address.len())
    }
}

impl<T: Clone> Default for MeshMemory<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mesh_is_asked_about_once_and_forgotten_when_it_is_gone() {
        let memory = MeshMemory::new();
        let mesh = |height: f32| {
            let mut mesh = crate::builtin_cube().clone();
            mesh.vertices[0].position[1] = height;
            Arc::new(mesh)
        };
        let height = |mesh: &Arc<Mesh>| mesh.vertices[0].position[1];
        // More live meshes than are kept without a look: all stay known.
        let live: Vec<_> = (0..3 * FEW).map(|index| mesh(index as f32)).collect();
        for mesh in &live {
            assert_eq!(memory.get(mesh, height), height(mesh));
        }
        for mesh in &live {
            assert_eq!(memory.get(mesh, |_| panic!("known already")), height(mesh));
        }
        // Meshes that come and go do not pile up, nor lend their answers.
        for index in 0..20 * FEW {
            let brief = mesh(-(index as f32));
            assert_eq!(memory.get(&brief, height), height(&brief));
        }
        assert!(memory.len() <= 2 * live.len() + FEW, "{}", memory.len());
    }
}
