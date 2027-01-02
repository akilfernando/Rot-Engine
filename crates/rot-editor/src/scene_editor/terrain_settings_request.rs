//! What `terrain_settings` asks for: the buttons of Terrain Settings, on the
//! object that shows the terrain.
use super::component_collider::terrain_sculpt::shown_mesh;
use super::terrain_settings_window::{side_name, Settings};
use super::terrain_shape_request::{invalid, number, take, whole, Failure};
use super::ComponentWorkspace;
use crate::scene_editor::project_assets::TerrainEdit;
use crate::strings::Text;
use rot_assets::{TerrainSide, MAX_TERRAIN_SAMPLES, TERRAIN_EXTENT};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// A request that has been read and checked, waiting for the object's file.
#[derive(Debug, PartialEq)]
pub(super) enum SettingsRequest {
    /// What is left out stays as the file has it.
    Change {
        size: Option<[f32; 2]>,
        height: Option<f32>,
        columns: Option<usize>,
        rows: Option<usize>,
    },
    Neighbor(TerrainSide),
    /// Every side, or this one alone.
    Match(Option<TerrainSide>),
}

/// The job, the asset and file it changes, or the object and side a new
/// terrain goes to.
type SettingsJob = (
    TerrainEdit,
    Option<(String, PathBuf)>,
    Option<(String, TerrainSide)>,
);

fn optional<T>(
    map: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<Option<T>, Failure> {
    let mut found = None;
    take(map, key, &mut found, |value| read(value).map(Some))?;
    Ok(found)
}

/// Read a `terrain_settings` request: the object and the one thing to do.
pub(super) fn request(args: &Value) -> Result<(String, SettingsRequest), Failure> {
    let map = args
        .as_object()
        .ok_or_else(|| invalid("Expected object arguments"))?;
    let needs_terrain = || invalid("object_id must name an object that shows a terrain");
    let object = map
        .get("object_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or_else(needs_terrain)?;
    let [mut change, mut neighbor, mut meet] = [false; 3];
    for key in map.keys() {
        match key.as_str() {
            "size" | "height" | "columns" | "rows" => change = true,
            "add_neighbor" => neighbor = true,
            "match_edges" => meet = true,
            "expected_session_token"
            | "expected_revision"
            | "expected_asset_revision"
            | "object_id" => {}
            key => return Err(invalid(format!("Unknown argument {key}"))),
        }
    }
    let side = |key: &str| {
        let named = map[key].as_str();
        (TerrainSide::ALL.into_iter()).find(|side| Some(side_name(*side)) == named)
    };
    let request = match (change, neighbor, meet) {
        (true, false, false) => {
            let extent =
                |value: &Value| number(value).filter(|number| TERRAIN_EXTENT.contains(number));
            let samples =
                |value: &Value| whole(value).filter(|n| (2..=MAX_TERRAIN_SAMPLES).contains(n));
            SettingsRequest::Change {
                size: optional(map, "size", |value| match value.as_array()?.as_slice() {
                    [x, z] => Some([extent(x)?, extent(z)?]),
                    _ => None,
                })?,
                height: optional(map, "height", extent)?,
                columns: optional(map, "columns", samples)?,
                rows: optional(map, "rows", samples)?,
            }
        }
        (false, true, false) => SettingsRequest::Neighbor(
            side("add_neighbor").ok_or_else(|| invalid("add_neighbor must be -X, +X, -Z or +Z"))?,
        ),
        (false, false, true) if map["match_edges"] == true => SettingsRequest::Match(None),
        (false, false, true) => SettingsRequest::Match(Some(
            side("match_edges")
                .ok_or_else(|| invalid("match_edges must be true, -X, +X, -Z or +Z"))?,
        )),
        _ => {
            return Err(invalid(
                "Give size, height, columns or rows, or add_neighbor, or match_edges",
            ))
        }
    };
    Ok((object.into(), request))
}

impl ComponentWorkspace {
    pub(super) fn terrain_settings_job(
        &self,
        object: String,
        request: SettingsRequest,
    ) -> Result<SettingsJob, Failure> {
        if self.runtime.in_play_mode() {
            let why = Text::InputActionsStopPlay.plain();
            return Err(("play_active".into(), why.into()));
        }
        let mut objects = self.session.scene().objects.iter();
        let node = objects.find(|one| one.id == object).ok_or_else(|| {
            let why = format!("object {object} does not exist");
            ("object_not_found".to_owned(), why)
        })?;
        let (asset, source) = shown_mesh(node)
            .and_then(|asset| Some((asset.to_owned(), self.terrain_source(asset)?)))
            .ok_or_else(|| invalid("object_id must name an object that shows a terrain"))?;
        let refused = |why: String| ("terrain_refused".to_owned(), why);
        let edit = match request {
            SettingsRequest::Change {
                size,
                height,
                columns,
                rows,
            } => {
                let store = self.assets.as_ref().expect("it holds the terrain");
                let (terrain, _) =
                    rot_assets::read_project_terrain(store.root(), &source.to_string_lossy())
                        .map_err(|error| ("asset_error".to_owned(), error.to_string()))?;
                let now = Settings::of(&terrain);
                Settings {
                    size: size.unwrap_or(now.size),
                    height: height.unwrap_or(now.height),
                    samples: [
                        columns.unwrap_or(now.samples[0]),
                        rows.unwrap_or(now.samples[1]),
                    ],
                }
                .edit(source.clone())
            }
            SettingsRequest::Match(side) => self
                .match_terrain_edges(&object, source.clone(), side)
                .map_err(refused)?,
            SettingsRequest::Neighbor(side) => {
                let edit = self
                    .neighbor_terrain(&object, source, side)
                    .map_err(refused)?;
                return Ok((edit, None, Some((object, side))));
            }
        };
        Ok((edit, Some((asset, source)), None))
    }
}

#[cfg(test)]
#[path = "terrain_settings_request_tests.rs"]
mod tests;
