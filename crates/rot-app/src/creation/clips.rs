//! Animation clips decoded once per load, with their pins and total cost.
use super::CreationManifest;
use crate::ResourceRoot;
use rot_assets::ResourcePin;
use rot_scene::Clip;
use std::{collections::BTreeMap, sync::Arc};

/// One accepted clip: the decoded data and the pin of the exact payload bytes.
#[derive(Clone)]
struct LoadedClip {
    clip: Arc<Clip>,
    /// `None` for clips that were decoded elsewhere (tests, editor catalogs);
    /// those are never reused by a later load.
    pin: Option<ResourcePin>,
    encoded_bytes: u64,
}

/// Cumulative cost of the clips one load holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipCost {
    /// Accepted `rot-clip` payload bytes, summed with checked arithmetic.
    pub encoded_bytes: u64,
    /// Heap bytes of the decoded clips ([`Clip::heap_bytes`]), summed with
    /// checked arithmetic.
    pub decoded_bytes: u64,
    /// Clips this load decoded.
    pub decoded: usize,
    /// Clips this load took from the previous load because the ID and the
    /// payload's SHA-256 both matched.
    pub reused: usize,
}

/// The decoded animation clips of one scene package, keyed by clip resource ID.
/// Encoded payloads are dropped once their pins are taken.
#[derive(Clone, Default)]
pub struct LoadedClips {
    entries: BTreeMap<String, LoadedClip>,
    cost: ClipCost,
}

impl std::fmt::Debug for LoadedClips {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedClips")
            .field("ids", &self.entries.keys().collect::<Vec<_>>())
            .field("cost", &self.cost)
            .finish()
    }
}

impl LoadedClips {
    /// The decoded clips for the behavior engine. Cloning shares the clips.
    pub fn clips(&self) -> rot_behavior::Clips {
        self.entries
            .iter()
            .map(|(id, entry)| (id.clone(), entry.clip.clone()))
            .collect()
    }

    /// Pins of the exact payloads, for resource identity.
    pub fn pins(&self) -> impl Iterator<Item = (&String, ResourcePin)> {
        self.entries
            .iter()
            .filter_map(|(id, entry)| Some((id, entry.pin?)))
    }

    pub fn cost(&self) -> ClipCost {
        self.cost
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<Clip>> {
        self.entries.get(id).map(|entry| &entry.clip)
    }

    /// Share the clips `ids` names that this load lacks from `previous`,
    /// such as the clips objects kept across a scene change play.
    pub fn adopt_missing<'a>(
        &mut self,
        previous: &LoadedClips,
        ids: impl IntoIterator<Item = &'a String>,
    ) {
        for id in ids {
            if self.entries.contains_key(id) {
                continue;
            }
            if let Some(entry) = previous.entries.get(id) {
                self.cost.decoded_bytes = self
                    .cost
                    .decoded_bytes
                    .saturating_add(entry.clip.heap_bytes() as u64);
                self.cost.reused += 1;
                self.entries.insert(id.clone(), entry.clone());
            }
        }
    }
}

/// Clips decoded elsewhere, such as from the editor's model catalog. They have
/// no pin, so a later package load decodes its own copy.
impl From<rot_behavior::Clips> for LoadedClips {
    fn from(clips: rot_behavior::Clips) -> Self {
        let mut decoded_bytes = 0u64;
        let entries = clips
            .into_iter()
            .map(|(id, clip)| {
                decoded_bytes = decoded_bytes.saturating_add(clip.heap_bytes() as u64);
                let entry = LoadedClip {
                    clip,
                    pin: None,
                    encoded_bytes: 0,
                };
                (id, entry)
            })
            .collect();
        Self {
            entries,
            cost: ClipCost {
                decoded_bytes,
                ..Default::default()
            },
        }
    }
}

fn add(total: u64, bytes: u64, what: &str) -> Result<u64, String> {
    total
        .checked_add(bytes)
        .ok_or_else(|| format!("Application animation clips overflow the {what} byte count"))
}

impl CreationManifest {
    /// Read, strictly validate and decode each accepted `rot-clip` payload
    /// once. A clip whose ID and payload SHA-256 match one in `previous` is
    /// shared instead of decoded again. `previous` is never changed, so a
    /// failed load leaves the caller's clips as they were.
    pub fn load_clips(
        &self,
        root: &ResourceRoot,
        previous: &LoadedClips,
    ) -> Result<LoadedClips, String> {
        self.validate()?;
        self.load_clip_files(root, previous, |_| true)
    }

    pub(super) fn load_clip(&self, root: &ResourceRoot, id: &str) -> Result<Arc<Clip>, String> {
        let path = self
            .animations
            .as_ref()
            .and_then(|clips| clips.get(id))
            .ok_or_else(|| format!("animation clip {id} is not in this build"))?;
        let bytes = root.read(path, rot_scene::MAX_CLIP_BYTES)?;
        let clip = Clip::decode(&bytes).map_err(|error| format!("animation clip {id}: {error}"))?;
        Ok(Arc::new(clip))
    }

    /// The clips whose ID is `wanted`.
    pub(super) fn load_clip_files(
        &self,
        root: &ResourceRoot,
        previous: &LoadedClips,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<LoadedClips, String> {
        let mut loaded = LoadedClips::default();
        let all = self.animations.iter().flatten();
        for (id, path) in all.filter(|(id, _)| wanted(id)) {
            let bytes = root.read(path, rot_scene::MAX_CLIP_BYTES)?;
            let pin = ResourcePin::clip(&bytes);
            let encoded_bytes = bytes.len() as u64;
            let reusable = previous.entries.get(id).filter(|entry| {
                entry.encoded_bytes == encoded_bytes
                    && entry
                        .pin
                        .is_some_and(|old| old.source_sha256() == pin.source_sha256())
            });
            let clip = match reusable {
                Some(entry) => {
                    loaded.cost.reused += 1;
                    entry.clip.clone()
                }
                None => {
                    let clip = Clip::decode(&bytes)
                        .map_err(|error| format!("animation clip {id}: {error}"))?;
                    loaded.cost.decoded += 1;
                    Arc::new(clip)
                }
            };
            drop(bytes);
            loaded.cost.encoded_bytes = add(loaded.cost.encoded_bytes, encoded_bytes, "encoded")?;
            loaded.cost.decoded_bytes = add(
                loaded.cost.decoded_bytes,
                clip.heap_bytes() as u64,
                "decoded",
            )?;
            loaded.entries.insert(
                id.clone(),
                LoadedClip {
                    clip,
                    pin: Some(pin),
                    encoded_bytes,
                },
            );
        }
        Ok(loaded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip_json(end: f32) -> Vec<u8> {
        format!(r#"{{"format":"rot-clip","version":1,"duration":2.0,"tracks":[{{"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,2.0],"values":[[0.0,0.0,0.0],[{end},0.0,0.0]]}}]}}"#).into_bytes()
    }

    fn package(clips: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, ResourceRoot, CreationManifest) {
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir(project.path().join("animations")).unwrap();
        let mut map = serde_json::Map::new();
        for (index, (id, bytes)) in clips.iter().enumerate() {
            let path = format!("animations/{index:04}.json");
            std::fs::write(project.path().join(&path), bytes).unwrap();
            map.insert((*id).into(), path.into());
        }
        let manifest: CreationManifest = serde_json::from_value(serde_json::json!({
            "format": super::super::FORMAT, "version": super::super::VERSION,
            "title": "Clips", "scene": "scene.json", "tick_nanos": 16_666_667,
            "meshes": {}, "texture_roles": {}, "animations": map
        }))
        .unwrap();
        let root = ResourceRoot::new(project.path()).unwrap();
        (project, root, manifest)
    }

    // Unique risk: a load decodes a clip twice, or a later load reuses a clip
    // whose bytes changed under the same ID.
    #[test]
    fn each_load_decodes_once_and_reuses_only_identical_payloads() {
        let (swing, wave) = (clip_json(2.0), clip_json(-1.0));
        let (_dir, root, manifest) = package(&[("swing", swing.clone()), ("wave", wave.clone())]);
        let before = Clip::decodes_on_this_thread();
        let first = manifest.load_clips(&root, &LoadedClips::default()).unwrap();
        assert_eq!(Clip::decodes_on_this_thread() - before, 2);
        let cost = first.cost();
        assert_eq!((cost.decoded, cost.reused), (2, 0));
        assert_eq!(cost.encoded_bytes, (swing.len() + wave.len()) as u64);
        let heap =
            Clip::decode(&swing).unwrap().heap_bytes() + Clip::decode(&wave).unwrap().heap_bytes();
        assert_eq!(cost.decoded_bytes, heap as u64);
        assert!(cost.decoded_bytes > 0);
        // The decoded data, and so every sampled pose, equals a direct decode.
        assert_eq!(**first.get("swing").unwrap(), Clip::decode(&swing).unwrap());
        assert_eq!(first.pins().count(), 2);

        // Same IDs, same bytes: shared, not decoded.
        let before = Clip::decodes_on_this_thread();
        let second = manifest.load_clips(&root, &first).unwrap();
        assert_eq!(Clip::decodes_on_this_thread(), before);
        assert_eq!((second.cost().decoded, second.cost().reused), (0, 2));
        assert_eq!(second.cost().encoded_bytes, cost.encoded_bytes);
        assert!(Arc::ptr_eq(
            second.get("swing").unwrap(),
            first.get("swing").unwrap()
        ));

        // Same ID, changed bytes: decoded again and the new pose wins.
        let changed = clip_json(4.0);
        std::fs::write(root.resolve("animations/0000.json").unwrap(), &changed).unwrap();
        let before = Clip::decodes_on_this_thread();
        let third = manifest.load_clips(&root, &second).unwrap();
        assert_eq!(Clip::decodes_on_this_thread() - before, 1);
        assert_eq!((third.cost().decoded, third.cost().reused), (1, 1));
        assert_eq!(
            **third.get("swing").unwrap(),
            Clip::decode(&changed).unwrap()
        );
        assert!(Arc::ptr_eq(
            third.get("wave").unwrap(),
            first.get("wave").unwrap()
        ));

        // A bad payload fails the load and leaves the previous clips as they were.
        std::fs::write(
            root.resolve("animations/0001.json").unwrap(),
            br#"{"format":"rot-clip","version":1,"duration":2.0,"tracks":[]}"#,
        )
        .unwrap();
        let error = manifest.load_clips(&root, &third).unwrap_err();
        assert!(error.contains("animation clip wave"), "{error}");
        assert_eq!(third.cost().reused, 1);
        assert_eq!(
            **third.get("swing").unwrap(),
            Clip::decode(&changed).unwrap()
        );
    }

    #[test]
    fn cumulative_bytes_use_checked_arithmetic() {
        assert_eq!(add(1, 2, "encoded"), Ok(3));
        assert_eq!(add(u64::MAX - 1, 1, "encoded"), Ok(u64::MAX));
        assert!(add(u64::MAX, 1, "decoded").unwrap_err().contains("decoded"));
    }
}
