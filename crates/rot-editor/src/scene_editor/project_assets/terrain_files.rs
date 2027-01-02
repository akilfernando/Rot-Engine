//! Terrain files on the project worker: new ones, and rewrites of one file
//! that the editor keeps as one Undo step. Every write goes through
//! `rot-assets`, which needs nothing of the platform, so Linux and Windows
//! share this.
use super::{Job, ProjectAssets};
use crate::strings::Text;
use rot_assets::{
    AssetStateIdentity, AssetStore, Terrain, TerrainNeighbor, TerrainPaintRules, TerrainPicture,
    TerrainShape, TerrainSide, TextureSourceFormat,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;

/// What Create Terrain may be told. Anything left out takes its default:
/// 64 by 64 units, 8 high, one sample per pixel up to the largest grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::scene_editor) struct TerrainSettings {
    pub(in crate::scene_editor) size: Option<[f32; 2]>,
    pub(in crate::scene_editor) height: Option<f32>,
    pub(in crate::scene_editor) columns: Option<usize>,
    pub(in crate::scene_editor) rows: Option<usize>,
}

/// Footprint and height a new terrain starts with. Edit the file, or scale
/// the object, to change them.
pub(in crate::scene_editor) const NEW_TERRAIN_SIZE: [f32; 2] = [64.0, 64.0];
pub(in crate::scene_editor) const NEW_TERRAIN_HEIGHT: f32 = 8.0;
/// Samples along each side of a terrain made without an image: half a unit
/// apart over the default 64 units.
pub(in crate::scene_editor) const NEW_TERRAIN_SAMPLES: usize = 129;

pub(in crate::scene_editor) enum TerrainEdit {
    /// Write a `.terrain` beside an image, with heights from its pixels, or
    /// without one a flat `Assets/Terrain.terrain` (then `Terrain 2`, ...).
    Create {
        image: Option<PathBuf>,
        settings: TerrainSettings,
    },
    /// Apply a stroke of 1 to 256 brush stamps, in order, with one write.
    Sculpt {
        source: PathBuf,
        brushes: Vec<rot_assets::TerrainBrush>,
        /// What the stroke's Stamp brushes press.
        picture: Option<StampPicture>,
    },
    /// Shape the whole terrain, paint it by slope and height, or both.
    Shape {
        source: PathBuf,
        shape: Option<TerrainShape>,
        paint: Option<TerrainPaintRules>,
    },
    /// Write bytes that are ready, only over the bytes they were made from.
    Replace {
        source: PathBuf,
        before: Arc<[u8]>,
        after: Arc<[u8]>,
        label: Text,
    },
    /// Give a terrain another size, height range or number of samples.
    Resample {
        source: PathBuf,
        size: [f32; 2],
        height: f32,
        columns: usize,
        rows: usize,
    },
    /// Write a new terrain that carries another one on past one side, under
    /// the next free name beside it.
    Neighbor { source: PathBuf, side: TerrainSide },
    /// Change a terrain's edges to meet the terrains that stand there.
    Match {
        source: PathBuf,
        neighbors: Vec<Beside>,
    },
    /// Level a terrain along a line with one write.
    Level {
        source: PathBuf,
        path: rot_assets::TerrainPath,
    },
}

/// A terrain file that stands on one side of another.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor) struct Beside {
    pub(in crate::scene_editor) side: TerrainSide,
    pub(in crate::scene_editor) source: PathBuf,
    /// How much higher it stands.
    pub(in crate::scene_editor) rise: f32,
}

/// What a stroke's Stamp brushes press.
#[derive(Debug)]
pub(in crate::scene_editor) enum StampPicture {
    Ready(Arc<TerrainPicture>),
    /// An image of the project, read when the stroke is written.
    Image(String),
}

/// A `.terrain` file's bytes before and after one write, for one step on
/// Edit > Undo.
#[derive(Debug)]
pub(in crate::scene_editor) struct TerrainStroke {
    pub(in crate::scene_editor) source: PathBuf,
    pub(in crate::scene_editor) before: Arc<[u8]>,
    pub(in crate::scene_editor) after: Arc<[u8]>,
    /// What the step on Undo is called.
    pub(in crate::scene_editor) label: Text,
}

pub(super) struct TerrainJob {
    pub(super) edit: TerrainEdit,
    pub(super) catalog: AssetStateIdentity,
    pub(super) result: SyncSender<super::ImportResult>,
}

pub(super) enum Written {
    New(PathBuf),
    Changed(TerrainStroke),
    /// The file is already as asked, which the text says. Nothing failed.
    Unchanged(Text),
}

impl ProjectAssets {
    /// Queue one terrain write. The result carries the bytes before and
    /// after once the file has imported.
    pub(in crate::scene_editor) fn edit_terrain(
        &self,
        edit: TerrainEdit,
        catalog: AssetStateIdentity,
    ) -> Result<Receiver<super::ImportResult>, String> {
        let (result, reply) = mpsc::sync_channel(1);
        self.submit(Job::Terrain(Box::new(TerrainJob {
            edit,
            catalog,
            result,
        })))?;
        Ok(reply)
    }
}

pub(super) fn write(
    store: &AssetStore,
    edit: TerrainEdit,
    active: impl Fn() -> bool,
) -> Result<Written, String> {
    match edit {
        TerrainEdit::Create { image, settings } => {
            create(store, image.as_deref(), settings, active).map(Written::New)
        }
        TerrainEdit::Level { source, path } => change(
            store,
            source,
            Text::PathMeshFlatten,
            |terrain| terrain.level_along(&path),
            active,
        ),
        TerrainEdit::Shape {
            source,
            shape,
            paint,
        } => {
            let label = if shape.is_none() {
                Text::HistoryPaintTerrain
            } else {
                Text::LabelShapeTerrain
            };
            change(
                store,
                source,
                label,
                |terrain| {
                    match terrain.shaped(shape.as_ref(), paint.as_ref(), &mut |_| active())? {
                        // The project closed, which `publish` refuses.
                        None => Ok(true),
                        Some(shaped) => {
                            let changed = shaped.terrain != *terrain;
                            *terrain = shaped.terrain;
                            Ok(changed)
                        }
                    }
                },
                &active,
            )
        }
        TerrainEdit::Replace {
            source,
            before,
            after,
            label,
        } => publish(store, source, label, before, after, active),
        TerrainEdit::Resample {
            source,
            size,
            height,
            columns,
            rows,
        } => {
            let (terrain, before) = read(store, &source)?;
            let made = terrain
                .resampled(size, height, columns, rows)
                .map_err(|error| error.to_string())?;
            if made == terrain {
                return Ok(Written::Unchanged(Text::TerrainShapeSame));
            }
            let after = made.to_bytes().map_err(|error| error.to_string())?;
            let label = Text::HistoryTerrainSettings;
            publish(store, source, label, before.into(), after.into(), active)
        }
        TerrainEdit::Neighbor { source, side } => {
            let (terrain, _) = read(store, &source)?;
            let bytes = terrain
                .neighbor(side)
                .and_then(|made| made.to_bytes())
                .map_err(|error| error.to_string())?;
            let made = free_name(store.root(), &numbered_from(&source)?)?;
            write_new(store, made, &bytes, active).map(Written::New)
        }
        TerrainEdit::Match { source, neighbors } => {
            let (terrain, before) = read(store, &source)?;
            let others = neighbors
                .iter()
                .map(|beside| read(store, &beside.source).map(|(terrain, _)| terrain))
                .collect::<Result<Vec<_>, _>>()?;
            let beside: Vec<_> = neighbors
                .iter()
                .zip(&others)
                .map(|(beside, terrain)| TerrainNeighbor {
                    side: beside.side,
                    terrain,
                    rise: beside.rise,
                })
                .collect();
            let Some(made) = terrain
                .matched(&beside)
                .map_err(|error| error.to_string())?
            else {
                return Ok(Written::Unchanged(Text::TerrainMatchSame));
            };
            let after = made.to_bytes().map_err(|error| error.to_string())?;
            let label = Text::TerrainMatchEdges;
            publish(store, source, label, before.into(), after.into(), active)
        }
        TerrainEdit::Sculpt {
            source,
            brushes,
            picture,
        } => {
            let picture = match picture {
                None => None,
                Some(StampPicture::Ready(picture)) => Some(picture),
                Some(StampPicture::Image(image)) => {
                    Some(Arc::new(read_picture(store.root(), &image)?))
                }
            };
            // Every stamp painted a layer; none moved the ground.
            let label = if brushes.iter().all(|brush| brush.mode.paints()) {
                Text::HistoryPaintTerrain
            } else {
                Text::TerrainSculpt
            };
            change(
                store,
                source,
                label,
                |terrain| terrain.sculpt_stroke_with(&brushes, picture.as_deref()),
                active,
            )
        }
    }
}

fn read(store: &AssetStore, source: &Path) -> Result<(Terrain, Vec<u8>), String> {
    let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
    rot_assets::read_project_terrain(store.root(), relative).map_err(|error| error.to_string())
}

fn change(
    store: &AssetStore,
    source: PathBuf,
    label: Text,
    change: impl FnOnce(&mut Terrain) -> Result<bool, rot_assets::AssetError>,
    active: impl Fn() -> bool,
) -> Result<Written, String> {
    let (mut terrain, before) = read(store, &source)?;
    if !change(&mut terrain).map_err(|error| error.to_string())? {
        return Err(Text::TerrainSculptNothing.plain().into());
    }
    let after = terrain.to_bytes().map_err(|error| error.to_string())?;
    publish(store, source, label, before.into(), after.into(), active)
}

fn publish(
    store: &AssetStore,
    source: PathBuf,
    label: Text,
    before: Arc<[u8]>,
    after: Arc<[u8]>,
    active: impl Fn() -> bool,
) -> Result<Written, String> {
    if !active() {
        return Err("Project closed before the terrain was changed.".into());
    }
    let relative = source.to_str().ok_or("Asset path must be Unicode.")?;
    rot_assets::publish_project_terrain(store.root(), relative, &before, &after)
        .map_err(|error| error.to_string())?;
    Ok(Written::Changed(TerrainStroke {
        source,
        before,
        after,
        label,
    }))
}

/// A stamp's picture from an image of the project.
pub(in crate::scene_editor) fn read_picture(
    root: &Path,
    source: &str,
) -> Result<TerrainPicture, String> {
    let format = TextureSourceFormat::from_path(Path::new(source))
        .ok_or("A stamp needs a PNG, JPEG or TGA image.")?;
    let bytes = rot_assets::read_project_image(root, source).map_err(|error| error.to_string())?;
    picture_from_bytes(format, &bytes)
}

pub(in crate::scene_editor) fn picture_from_bytes(
    format: TextureSourceFormat,
    bytes: &[u8],
) -> Result<TerrainPicture, String> {
    // The red channel is the height; gray images expand to equal channels.
    let texture =
        rot_assets::decode_texture_source(format, bytes, rot_assets::TextureRole::BaseColor)
            .map_err(|error| error.to_string())?;
    TerrainPicture::from_texture(&texture).map_err(|error| error.to_string())
}

/// The flat terrain Create Terrain makes when it is given no image.
fn flat_terrain(settings: TerrainSettings) -> Result<Terrain, String> {
    Terrain::flat(
        settings.size.unwrap_or(NEW_TERRAIN_SIZE),
        settings.height.unwrap_or(NEW_TERRAIN_HEIGHT),
        settings.columns.unwrap_or(NEW_TERRAIN_SAMPLES),
        settings.rows.unwrap_or(NEW_TERRAIN_SAMPLES),
    )
    .map_err(|error| error.to_string())
}

/// Heights for a new terrain from an image's bytes: one sample per pixel, up
/// to the largest grid.
fn terrain_from_image(
    source: &Path,
    bytes: &[u8],
    settings: TerrainSettings,
) -> Result<Terrain, String> {
    let format = rot_assets::TextureSourceFormat::from_path(source)
        .ok_or("A terrain needs a PNG, JPEG or TGA image.")?;
    // The red channel is the height; gray images expand to equal channels.
    let texture =
        rot_assets::decode_texture_source(format, bytes, rot_assets::TextureRole::BaseColor)
            .map_err(|error| error.to_string())?;
    let fit = |pixels: u32| (pixels as usize).clamp(2, rot_assets::MAX_TERRAIN_SAMPLES);
    Terrain::from_texture(
        &texture,
        settings.size.unwrap_or(NEW_TERRAIN_SIZE),
        settings.height.unwrap_or(NEW_TERRAIN_HEIGHT),
        settings.columns.unwrap_or(fit(texture.width)),
        settings.rows.unwrap_or(fit(texture.height)),
    )
    .map_err(|error| error.to_string())
}

fn create(
    store: &AssetStore,
    image: Option<&Path>,
    settings: TerrainSettings,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let (terrain, source) = match image {
        Some(image) => {
            let relative = image.to_str().ok_or("Asset path must be Unicode.")?;
            let bytes = rot_assets::read_project_image(store.root(), relative)
                .map_err(|error| error.to_string())?;
            // Asset paths have `/` on every platform.
            let (stem, _) = relative
                .rsplit_once('.')
                .ok_or("A terrain needs a PNG, JPEG or TGA image.")?;
            (
                terrain_from_image(image, &bytes, settings)?,
                format!("{stem}.terrain"),
            )
        }
        None => (
            flat_terrain(settings)?,
            free_name(store.root(), "Assets/Terrain")?,
        ),
    };
    let bytes = terrain.to_bytes().map_err(|error| error.to_string())?;
    write_new(store, source, &bytes, active)
}

fn write_new(
    store: &AssetStore,
    source: String,
    bytes: &[u8],
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    if !active() {
        return Err("Project closed before the asset was created.".into());
    }
    store
        .create_project_terrain(&source, bytes)
        .map_err(|error| error.to_string())?;
    Ok(source.into())
}

/// A terrain file's path without its extension and without a number after it,
/// so the neighbor of `Hills 2` is `Hills 3`.
fn numbered_from(source: &Path) -> Result<String, String> {
    let source = source.to_str().ok_or("Asset path must be Unicode.")?;
    let stem = source.strip_suffix(".terrain").unwrap_or(source);
    let name = match stem.rsplit_once(' ') {
        Some((name, number))
            if !name.is_empty()
                && !name.ends_with('/')
                && number.bytes().all(|digit| digit.is_ascii_digit()) =>
        {
            name
        }
        _ => stem,
    };
    Ok(name.to_owned())
}

/// `{name}.terrain`, or the first free `{name} N.terrain`.
fn free_name(root: &Path, name: &str) -> Result<String, String> {
    (1..=10_000)
        .map(|attempt| {
            if attempt == 1 {
                format!("{name}.terrain")
            } else {
                format!("{name} {attempt}.terrain")
            }
        })
        .find(|source| {
            let free = |path: &str| root.join(path).symlink_metadata().is_err();
            free(source) && free(&format!("{source}.rotmeta"))
        })
        .ok_or_else(|| "Assets already holds too many terrains of that name.".into())
}

#[cfg(test)]
#[path = "terrain_files_tests.rs"]
mod tests;
