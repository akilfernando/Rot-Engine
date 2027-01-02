//! A grey picture pressed into the ground: white is the stamp's full height
//! and black leaves the ground as it is.
use super::{check, sin_cos, smooth, Ground, TerrainBrush};
use crate::{error, AssetError, Texture, TextureFormat};

/// Longest side kept of a picture. A terrain has at most 513 samples a side.
const MAX_SIDE: usize = 512;

/// The grey of a picture from 0 to 1, with smaller copies for stamps whose
/// pixels would be finer than the ground's samples.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPicture {
    pub(super) levels: Vec<Level>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Level {
    pub(super) width: usize,
    pub(super) height: usize,
    /// Row by row from the top.
    grey: Vec<f32>,
}

impl Level {
    fn pixel(&self, x: i64, y: i64) -> f64 {
        let x = x.clamp(0, self.width as i64 - 1) as usize;
        let y = y.clamp(0, self.height as i64 - 1) as usize;
        f64::from(self.grey[y * self.width + x])
    }

    /// Averages of `block` by `block` pixels.
    fn reduced(width: usize, height: usize, block: usize, at: impl Fn(usize) -> f64) -> Self {
        let (wide, tall) = (width.div_ceil(block), height.div_ceil(block));
        let mut grey = Vec::with_capacity(wide * tall);
        for y in 0..tall {
            for x in 0..wide {
                let (mut total, mut count) = (0.0, 0.0);
                for row in y * block..((y + 1) * block).min(height) {
                    for column in x * block..((x + 1) * block).min(width) {
                        total += at(row * width + column);
                        count += 1.0;
                    }
                }
                grey.push((total / count) as f32);
            }
        }
        Self {
            width: wide,
            height: tall,
            grey,
        }
    }

    /// The grey at a place from 0 to 1 across the picture, through a cubic
    /// B-spline: it rounds off the steps between 256 greys, which a straight
    /// blend would leave in the ground as terraces.
    fn at(&self, u: f64, v: f64) -> f64 {
        let split = |along: f64, count: usize| {
            let along = along * count as f64 - 0.5;
            let first = along.floor();
            let t = along - first;
            let other = 1.0 - t;
            let shares = [
                other * other * other / 6.0,
                (4.0 - 6.0 * t * t + 3.0 * t * t * t) / 6.0,
                (4.0 - 6.0 * other * other + 3.0 * other * other * other) / 6.0,
                t * t * t / 6.0,
            ];
            (first as i64, shares)
        };
        let ((x, across), (y, down)) = (split(u, self.width), split(v, self.height));
        let mut total = 0.0;
        for (row, down) in (-1..).zip(down) {
            for (column, across) in (-1..).zip(across) {
                total += self.pixel(x + column, y + row) * across * down;
            }
        }
        total
    }
}

impl TerrainPicture {
    /// The red, or only, channel of an 8-bit image.
    pub fn from_texture(texture: &Texture) -> Result<Self, AssetError> {
        let stride = match texture.format {
            TextureFormat::R8Unorm => 1,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm => 4,
            _ => {
                return Err(error(
                    "A stamp needs an 8-bit PNG, JPEG or TGA, not HDR or compressed.",
                ))
            }
        };
        let empty = || error("The stamp's picture has no pixels.");
        let mip = texture.mips.first().ok_or_else(empty)?;
        let (width, height) = (mip.width as usize, mip.height as usize);
        let needed = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(stride));
        if width == 0 || height == 0 || needed.is_none_or(|needed| mip.bytes.len() < needed) {
            return Err(empty());
        }
        let block = width.max(height).div_ceil(MAX_SIDE);
        let mut levels = vec![Level::reduced(width, height, block, |pixel| {
            f64::from(mip.bytes[pixel * stride]) / 255.0
        })];
        while let Some(last) = levels.last().filter(|last| last.width * last.height > 1) {
            levels.push(Level::reduced(last.width, last.height, 2, |pixel| {
                f64::from(last.grey[pixel])
            }));
        }
        Ok(Self { levels })
    }

    /// Width and depth beside the longer side, which is 1.
    fn sides(&self) -> [f64; 2] {
        let (width, height) = (self.levels[0].width as f64, self.levels[0].height as f64);
        let longer = width.max(height);
        [width / longer, height / longer]
    }

    /// The level whose pixels are not finer than the ground's samples.
    fn level(&self, longer: f64, coarse: f64) -> &Level {
        self.levels
            .iter()
            .find(|level| longer / level.width.max(level.height) as f64 >= coarse * 0.75)
            .unwrap_or_else(|| self.levels.last().expect("at least one level"))
    }
}

/// How a stamp meets the ground that is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerrainJoin {
    /// Lift the ground by the stamp.
    #[default]
    Add,
    /// Sink the ground by the stamp.
    Subtract,
    /// Stand the stamp on the ground at its middle and keep the higher.
    Highest,
    /// Dig the stamp from the ground at its middle and keep the lower.
    Lowest,
}

impl TerrainJoin {
    pub const ALL: [Self; 4] = [Self::Add, Self::Subtract, Self::Highest, Self::Lowest];

    /// The name used by tools.
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Highest => "highest",
            Self::Lowest => "lowest",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|join| join.name() == name)
    }
}

/// How a picture is laid on the ground. The brush gives its middle, half its
/// longer side as the radius, and its height as the strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainStamp {
    /// Degrees around the terrain's Y, as an object's Rotation Y.
    pub turn: f32,
    pub join: TerrainJoin,
    /// The share of the picture, from its edges in, that fades into the
    /// ground: 0 for none.
    pub falloff: f32,
}

impl TerrainStamp {
    pub const DEFAULT: Self = Self {
        turn: 0.0,
        join: TerrainJoin::Add,
        falloff: 0.25,
    };
}

impl Default for TerrainStamp {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TerrainStamp {
    pub(super) fn validate(&self) -> Result<(), AssetError> {
        check(
            (-360.0..=360.0).contains(&self.turn) && (0.0..=1.0).contains(&self.falloff),
            "a terrain stamp needs a turn in -360..=360 and a falloff of 0 to 1",
        )
    }

    pub(super) fn press(
        &self,
        ground: &mut Ground,
        brush: &TerrainBrush,
        picture: &TerrainPicture,
    ) {
        let center = brush.center.map(f64::from);
        let radius = f64::from(brush.radius);
        let height = f64::from(brush.strength);
        let sides = picture.sides();
        let level = picture.level(radius * 2.0, ground.coarse());
        let (sine, cosine) = sin_cos(f64::from(self.turn));
        let reach = [
            radius * (sides[0] * cosine.abs() + sides[1] * sine.abs()),
            radius * (sides[0] * sine.abs() + sides[1] * cosine.abs()),
        ];
        let Some([columns, rows]) = ground.around(center, reach) else {
            return;
        };
        let foot = ground.height_at(center);
        let falloff = f64::from(self.falloff);
        let edge = |along: f64| {
            if falloff > 0.0 {
                smooth((1.0 - along.abs()) / falloff)
            } else {
                1.0
            }
        };
        for row in rows {
            for column in columns.clone() {
                let place = ground.place(column, row);
                let (x, z) = (place[0] - center[0], place[1] - center[1]);
                let across = (x * cosine - z * sine) / (radius * sides[0]);
                let down = (x * sine + z * cosine) / (radius * sides[1]);
                if across.abs() > 1.0 || down.abs() > 1.0 {
                    continue;
                }
                let grey = level.at(across * 0.5 + 0.5, down * 0.5 + 0.5);
                let share = edge(across) * edge(down);
                let now = &mut ground.heights[row * ground.columns + column];
                let rise = grey * height;
                // Under the darkest four greys the stamp's foot drops away,
                // so black never moves ground that is not level.
                let drop = (1.0 - (grey * 64.0).min(1.0)) * ground.top;
                *now += share
                    * match self.join {
                        TerrainJoin::Add => rise,
                        TerrainJoin::Subtract => -rise,
                        TerrainJoin::Highest => (foot + rise - drop - *now).max(0.0),
                        TerrainJoin::Lowest => (foot - rise + drop - *now).min(0.0),
                    };
            }
        }
    }
}
