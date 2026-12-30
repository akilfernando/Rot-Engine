//! Sprite Atlas files (`.atlas`) and their packing: the small pictures of a
//! project copied into a few large pages, so sprites that use them draw
//! together.
//!
//! Pictures go on shelves by the first-fit decreasing-height rule described
//! in https://en.wikipedia.org/wiki/Strip_packing_problem: tallest first,
//! each on the first shelf with room, a new shelf when none has. Ties go by
//! width and then by asset ID, and everything is whole numbers, so the same
//! pictures make the same bytes on every computer.
use crate::texture::{build_texture, cooked, TextureCompression, TextureFormat};
use crate::{error, AssetError, Texture, TextureEdgeMode, TextureFilterMode, TextureRole};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const SPRITE_ATLAS_EXTENSION: &str = ".atlas";
pub const MAX_SPRITE_ATLAS_BYTES: usize = 1024 * 1024;
/// Starts the asset ID of every page; the rest is a digest of its content.
pub const ATLAS_PAGE_PREFIX: &str = "atlas-page-";

/// One `.atlas` file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteAtlas {
    /// Pictures to pack, by asset ID.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<String>,
    /// Pack every Base Color picture in this file's folder and below too.
    #[serde(default)]
    pub folder: bool,
    /// Pixels of its own edge around each picture.
    #[serde(default = "default_padding")]
    pub padding: u32,
    /// The longest edge of a page, in pixels.
    #[serde(default = "default_max_size")]
    pub max_size: u32,
}

const fn default_padding() -> u32 {
    4
}

const fn default_max_size() -> u32 {
    2048
}

impl Default for SpriteAtlas {
    fn default() -> Self {
        Self {
            textures: Vec::new(),
            folder: false,
            padding: default_padding(),
            max_size: default_max_size(),
        }
    }
}

impl SpriteAtlas {
    /// A padding of 2ⁿ holds for n mip levels, which are the ones a page
    /// draws.
    pub const PADDINGS: [u32; 4] = [2, 4, 8, 16];
    pub const MAX_SIZES: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];
    pub const MAX_TEXTURES: usize = 4096;

    pub fn read_json(bytes: &[u8]) -> Result<Self, AssetError> {
        if bytes.len() > MAX_SPRITE_ATLAS_BYTES {
            return Err(error("Sprite Atlas file is larger than 1 MiB"));
        }
        let atlas: Self = serde_json::from_slice(bytes)
            .map_err(|failure| error(format!("Sprite Atlas file: {failure}")))?;
        atlas.validate()?;
        Ok(atlas)
    }

    pub fn validate(&self) -> Result<(), AssetError> {
        if !Self::PADDINGS.contains(&self.padding) {
            return Err(error("Sprite Atlas padding must be 2, 4, 8 or 16"));
        }
        if !Self::MAX_SIZES.contains(&self.max_size) {
            return Err(error(
                "Sprite Atlas max_size must be a power of two from 256 to 8192",
            ));
        }
        if self.textures.len() > Self::MAX_TEXTURES {
            return Err(error("Sprite Atlas lists more than 4096 textures"));
        }
        let mut seen = BTreeSet::new();
        for id in &self.textures {
            crate::validate_id(id)?;
            if !seen.insert(id) {
                return Err(error(format!("Sprite Atlas lists texture {id} twice")));
            }
        }
        Ok(())
    }

    /// The file text: pretty JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a Sprite Atlas serializes");
        text.push('\n');
        text
    }

    /// Whether `source`, a texture's path, is in the folder of the atlas
    /// file `file` or below it.
    pub fn folder_holds(&self, file: &str, source: &str) -> bool {
        let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
        self.folder
            && source
                .strip_prefix(folder)
                .is_some_and(|rest| folder.is_empty() || rest.starts_with('/'))
    }
}

/// Why a picture is not in its atlas. It draws from its own texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// No texture has this asset ID, or its file could not be read.
    Missing,
    /// It is imported as something other than Base Color.
    NotBaseColor,
    Hdr,
    /// It does not fit on a page with its padding.
    TooLarge,
    /// A material draws it, over a surface that may repeat it.
    UsedByMaterial,
    /// The atlas file at this path packs it already.
    OtherAtlas(String),
    /// A language draws another picture in its place.
    Localized,
}

/// Whether pages can hold a picture at all.
pub fn admits(texture: Option<&Arc<Texture>>) -> Result<&Arc<Texture>, LeftOut> {
    let texture = texture.ok_or(LeftOut::Missing)?;
    if texture.role != TextureRole::BaseColor {
        return Err(LeftOut::NotBaseColor);
    }
    match texture.format {
        TextureFormat::Rgba8Srgb => Ok(texture),
        TextureFormat::Rgba16Float => Err(LeftOut::Hdr),
        _ => Err(LeftOut::NotBaseColor),
    }
}

/// A picture to pack: its asset ID, pixels and import Compression.
pub struct Member<'a> {
    pub id: &'a str,
    pub texture: &'a Arc<Texture>,
    pub compression: TextureCompression,
}

/// One packed page.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Its asset ID, from its pixels and what is where.
    pub id: String,
    pub texture: Arc<Texture>,
    pub compression: TextureCompression,
    /// The atlas's padding: how many mip levels the page can draw.
    pub padding: u32,
    /// Left, top, width and height in pixels, by the picture's asset ID.
    pub sprites: BTreeMap<String, [u32; 4]>,
}

impl Page {
    /// The deepest mip level the padding holds for.
    pub fn levels(&self) -> u8 {
        self.padding.trailing_zeros() as u8
    }

    /// Check a page read from a package.
    pub fn validate(&self) -> Result<(), AssetError> {
        crate::validate_id(&self.id)?;
        crate::validate_texture(&self.texture)?;
        let [width, height] = [self.texture.width, self.texture.height];
        let inside = |at: u32, edge: u32, page: u32| {
            edge > 0 && at.checked_add(edge).is_some_and(|end| end <= page)
        };
        for (id, [x, y, wide, high]) in &self.sprites {
            crate::validate_id(id)?;
            if !inside(*x, *wide, width) || !inside(*y, *high, height) {
                return Err(error(format!("Picture {id} is outside its atlas page")));
            }
        }
        if self.texture.role != TextureRole::BaseColor
            || !SpriteAtlas::PADDINGS.contains(&self.padding)
        {
            return Err(error(
                "An atlas page needs the Base Color role and a known padding",
            ));
        }
        Ok(())
    }

    /// The file a build ships and its extension: compression blocks, or a
    /// PNG when the page's pictures ask for exact pixels.
    pub fn encode(
        &self,
        cache: &crate::cook_cache::CookCache<'_>,
    ) -> Result<(&'static str, Vec<u8>), AssetError> {
        let format = is_compressed(self.compression)
            .then(|| cooked::select_format(&self.texture))
            .flatten();
        let Some(format) = format else {
            let bytes = crate::texture::encode_rgb_source(&self.texture)?;
            if bytes.len() > crate::texture::MAX_TEXTURE_SOURCE_BYTES {
                return Err(error(
                    "A Sprite Atlas page is over 32 MiB as a PNG; choose a smaller Largest Page",
                ));
            }
            return Ok(("png", bytes));
        };
        // The ID is a digest of the page, so it stands for its content.
        let content = self.id.as_bytes();
        let bytes = match cooked::cached(cache, &self.texture, format, content, None, None) {
            Some(bytes) => bytes,
            None => {
                let pin = Sha256::digest(content).into();
                cooked::cook(cache, &self.texture, format, content, None, pin)?
            }
        };
        Ok((cooked::EXTENSION, bytes))
    }

    /// The share of the page its pictures cover, padding left out.
    pub fn fill(&self) -> f32 {
        let covered: u64 = (self.sprites.values())
            .map(|[_, _, width, height]| u64::from(*width) * u64::from(*height))
            .sum();
        covered as f32 / (f64::from(self.texture.width) * f64::from(self.texture.height)) as f32
    }
}

/// Cells start on a multiple of this many pixels. At every level a page
/// draws, a texel then lies in one cell, and so does a 4 by 4 compression
/// block of a page that has them.
const fn cell_step(padding: u32, compressed: bool) -> u32 {
    if compressed {
        4 * padding
    } else {
        padding
    }
}

/// A picture's edge with its padding.
const fn cell_edge(padding: u32, compressed: bool, edge: u32) -> u32 {
    (edge + 2 * padding).next_multiple_of(cell_step(padding, compressed))
}

fn is_compressed(compression: TextureCompression) -> bool {
    compression == TextureCompression::Automatic
}

fn fits(atlas: &SpriteAtlas, texture: &Texture, compression: TextureCompression) -> bool {
    let edge = texture.width.max(texture.height);
    cell_edge(atlas.padding, is_compressed(compression), edge) <= atlas.max_size
}

struct Cell<'a> {
    member: &'a Member<'a>,
    width: u32,
    height: u32,
}

/// The rows of one page: top, height and the next free column.
struct Shelves {
    size: [u32; 2],
    rows: Vec<[u32; 3]>,
}

impl Shelves {
    fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            rows: Vec::new(),
        }
    }

    /// Where the cell goes; cells come tallest first.
    fn place(&mut self, cell: &Cell<'_>) -> Option<[u32; 2]> {
        let [page_width, page_height] = self.size;
        if cell.width > page_width {
            return None;
        }
        let open = (self.rows.iter_mut())
            .find(|[_, height, next]| cell.height <= *height && next + cell.width <= page_width);
        if let Some([top, _, next]) = open {
            let left = *next;
            *next += cell.width;
            return Some([left, *top]);
        }
        let top = self.rows.last().map_or(0, |[top, height, _]| top + height);
        (top + cell.height <= page_height).then(|| {
            self.rows.push([top, cell.height, cell.width]);
            [0, top]
        })
    }
}

/// The pages of the pictures [`plan`] gives an atlas. Pictures with another
/// Filter or Compression go on pages of their own.
pub fn pack(atlas: &SpriteAtlas, members: &[Member<'_>]) -> Result<Vec<Page>, AssetError> {
    atlas.validate()?;
    let mut pages = Vec::new();
    let mut groups: BTreeMap<(TextureFilterMode, bool), Vec<Cell<'_>>> = BTreeMap::new();
    for member in members {
        if !fits(atlas, member.texture, member.compression) {
            return Err(error(format!("Picture {} is too large to pack", member.id)));
        }
        let compressed = is_compressed(member.compression);
        let [width, height] = [member.texture.width, member.texture.height]
            .map(|edge| cell_edge(atlas.padding, compressed, edge));
        groups
            .entry((member.texture.sampling.filter, compressed))
            .or_default()
            .push(Cell {
                member,
                width,
                height,
            });
    }
    for ((filter, compressed), mut cells) in groups {
        cells.sort_by(|a, b| {
            (b.height, b.width, a.member.id).cmp(&(a.height, a.width, b.member.id))
        });
        let step = cell_step(atlas.padding, compressed);
        while !cells.is_empty() {
            let size = page_size(&cells, step, atlas.max_size);
            let mut shelves = Shelves::new(size);
            let (mut placed, mut rest) = (Vec::new(), Vec::new());
            for cell in cells {
                match shelves.place(&cell) {
                    Some(at) => placed.push((at, cell)),
                    None => rest.push(cell),
                }
            }
            pages.push(draw_page(size, atlas.padding, filter, compressed, &placed)?);
            cells = rest;
        }
    }
    Ok(pages)
}

/// The smallest page that holds every cell, square or twice as wide, or the
/// largest page when none does.
fn page_size(cells: &[Cell<'_>], step: u32, most: u32) -> [u32; 2] {
    let area: u64 = (cells.iter())
        .map(|cell| u64::from(cell.width) * u64::from(cell.height))
        .sum();
    let mut height = step.next_power_of_two();
    while height <= most {
        for width in [height, height * 2] {
            if width <= most && u64::from(width) * u64::from(height) >= area {
                let mut shelves = Shelves::new([width, height]);
                if cells.iter().all(|cell| shelves.place(cell).is_some()) {
                    return [width, height];
                }
            }
        }
        height *= 2;
    }
    [most; 2]
}

fn draw_page(
    [width, height]: [u32; 2],
    padding: u32,
    filter: TextureFilterMode,
    compressed: bool,
    placed: &[([u32; 2], Cell<'_>)],
) -> Result<Page, AssetError> {
    let row = width as usize * 4;
    let mut pixels = vec![0; row * height as usize];
    let mut sprites = BTreeMap::new();
    for ([left, top], cell) in placed {
        let source = cell.member.texture;
        let level = &source.mips[0];
        // Past an edge the padding goes on with the edge's own pixels, which
        // is what a sprite's sampler reads there.
        let from = |at: u32, edge: u32| at.saturating_sub(padding).min(edge - 1) as usize;
        for y in 0..cell.height {
            let line = from(y, source.height) * source.width as usize * 4;
            let mut to = (top + y) as usize * row + *left as usize * 4;
            for x in 0..cell.width {
                let at = line + from(x, source.width) * 4;
                pixels[to..to + 4].copy_from_slice(&level.bytes[at..at + 4]);
                to += 4;
            }
        }
        sprites.insert(
            cell.member.id.to_owned(),
            [left + padding, top + padding, source.width, source.height],
        );
    }
    let mut hash = Sha256::new();
    hash.update(b"rot-atlas-page-v1");
    for number in [width, height, padding, filter as u32, u32::from(compressed)] {
        hash.update(number.to_le_bytes());
    }
    for (id, rect) in &sprites {
        hash.update((id.len() as u64).to_le_bytes());
        hash.update(id);
        for edge in rect {
            hash.update(edge.to_le_bytes());
        }
    }
    hash.update(&pixels);
    let digest = hash.finalize();
    let mut id = ATLAS_PAGE_PREFIX.to_owned();
    for byte in &digest[..16] {
        id.push_str(&format!("{byte:02x}"));
    }
    let mut texture = build_texture(TextureRole::BaseColor, width, height, pixels)?;
    texture.sampling.filter = filter;
    texture.sampling.edges = TextureEdgeMode::Clamp;
    Ok(Page {
        id,
        texture: Arc::new(texture),
        compression: if compressed {
            TextureCompression::Automatic
        } else {
            TextureCompression::None
        },
        padding,
        sprites,
    })
}

/// A project texture, for [`plan`].
pub struct Source<'a> {
    pub id: &'a str,
    /// Its file, from the project folder.
    pub path: &'a str,
    pub texture: Option<&'a Arc<Texture>>,
    pub compression: TextureCompression,
}

/// What one atlas file packs.
pub struct Planned<'a> {
    pub members: Vec<Member<'a>>,
    /// The pictures it cannot pack, by asset ID.
    pub left_out: BTreeMap<String, LeftOut>,
}

/// Which pictures each atlas file packs. A picture that two files hold goes
/// to the one whose path comes first. `keep` says why a picture must stay a
/// texture of its own.
pub fn plan<'a>(
    files: &BTreeMap<String, SpriteAtlas>,
    sources: &[Source<'a>],
    keep: impl Fn(&str) -> Option<LeftOut>,
) -> BTreeMap<String, Planned<'a>> {
    let by_id: BTreeMap<&str, &Source<'a>> =
        sources.iter().map(|source| (source.id, source)).collect();
    let mut taken: BTreeMap<String, String> = BTreeMap::new();
    let mut planned = BTreeMap::new();
    for (file, atlas) in files {
        // A folder's normal maps and other data are not pictures to report.
        let folder = (sources.iter())
            .filter(|source| atlas.folder_holds(file, source.path))
            .filter(|source| admits(source.texture) != Err(LeftOut::NotBaseColor))
            .map(|source| source.id);
        let ids: BTreeSet<&str> = (atlas.textures.iter().map(String::as_str))
            .chain(folder)
            .collect();
        let mut plan = Planned {
            members: Vec::new(),
            left_out: BTreeMap::new(),
        };
        for id in ids {
            let source = by_id.get(id);
            let reason = match admits(source.and_then(|source| source.texture)) {
                Err(reason) => Some(reason),
                Ok(_) => keep(id).or_else(|| taken.get(id).cloned().map(LeftOut::OtherAtlas)),
            };
            match (reason, source) {
                (None, Some(source)) => {
                    let texture = source.texture.expect("an admitted texture");
                    // One too large for this atlas is still free for others.
                    if fits(atlas, texture, source.compression) {
                        taken.insert(id.to_owned(), file.clone());
                        plan.members.push(Member {
                            id: source.id,
                            texture,
                            compression: source.compression,
                        });
                    } else {
                        plan.left_out.insert(id.to_owned(), LeftOut::TooLarge);
                    }
                }
                (reason, _) => {
                    let reason = reason.unwrap_or(LeftOut::Missing);
                    plan.left_out.insert(id.to_owned(), reason);
                }
            }
        }
        planned.insert(file.clone(), plan);
    }
    planned
}

/// Where one picture is on a page.
#[derive(Clone, Debug)]
pub struct Placed {
    pub page: Arc<Page>,
    /// Left, top, width and height as shares of the page.
    pub share: [f32; 4],
    /// The texture it was packed from, when that is still at hand.
    source: Option<Arc<Texture>>,
}

impl Placed {
    /// The page's part of a transform from a quad's coordinates to those of
    /// the picture.
    pub fn compose(&self, [scale_x, scale_y, x, y]: [f32; 4]) -> [f32; 4] {
        let [left, top, width, height] = self.share;
        [
            scale_x * width,
            scale_y * height,
            x * width + left,
            y * height + top,
        ]
    }
}

/// Every packed picture by asset ID, for drawing sprites and tiles.
#[derive(Clone, Debug, Default)]
pub struct AtlasMap {
    pictures: BTreeMap<String, Placed>,
    pages: BTreeMap<String, Arc<Page>>,
}

impl AtlasMap {
    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }

    /// Add a page. `textures` are the ones it was packed from, or the few a
    /// package holds beside it.
    pub fn insert(&mut self, page: &Arc<Page>, textures: &BTreeMap<String, Arc<Texture>>) {
        let (width, height) = (page.texture.width as f32, page.texture.height as f32);
        for (id, rect) in &page.sprites {
            let [left, top, wide, high] = rect.map(|edge| edge as f32);
            let placed = Placed {
                page: page.clone(),
                share: [left / width, top / height, wide / width, high / height],
                source: textures.get(id).cloned(),
            };
            self.pictures.insert(id.clone(), placed);
        }
        self.pages.insert(page.id.clone(), page.clone());
    }

    /// Whether a page holds the picture.
    pub fn holds(&self, id: &str) -> bool {
        self.pictures.contains_key(id)
    }

    /// Where `id` is, while `shown`, the texture under that ID, is still the
    /// one that was packed. A changed picture, or another language's, draws
    /// from its own texture.
    pub fn get(&self, id: &str, shown: Option<&Arc<Texture>>) -> Option<&Placed> {
        (self.pictures.get(id)).filter(|placed| match (shown, &placed.source) {
            (None, _) => true,
            (Some(shown), Some(source)) => Arc::ptr_eq(shown, source),
            (Some(_), None) => false,
        })
    }

    pub fn page(&self, id: &str) -> Option<&Arc<Page>> {
        self.pages.get(id)
    }

    pub fn pages(&self) -> impl Iterator<Item = &Arc<Page>> {
        self.pages.values()
    }

    /// Take over what `other` packs of `ids`, for objects that come from
    /// another scene.
    pub fn extend_from<'a>(&mut self, other: &Self, ids: impl IntoIterator<Item = &'a String>) {
        for id in ids {
            if let (false, Some(placed)) = (self.holds(id), other.pictures.get(id)) {
                let page = &placed.page;
                self.pages.insert(page.id.clone(), page.clone());
                self.pictures.insert(id.clone(), placed.clone());
            }
        }
    }
}

#[cfg(test)]
#[path = "atlas_tests.rs"]
mod tests;
