//! Lines, boxes, spheres and labels a running game's scripts draw to show
//! what they are doing (`host.debug`). They travel on the draw frame to the
//! renderer and to runtime inspection only: nothing reads them back into
//! the game, and they are never saved.
use std::sync::Arc;

/// Shapes drawn in one frame at most. Calls past it are dropped with one
/// warning per Play session.
pub const MAX_SHAPES: usize = 2048;
/// The longest a shape stays, in seconds of game time. Longer is shortened.
pub const MAX_DURATION: f64 = 600.0;
/// Bytes of one label; longer text is cut at a character boundary.
pub const MAX_TEXT_BYTES: usize = 256;
/// Positions and sizes beyond this many units from zero are ignored.
pub const MAX_COORDINATE: f64 = 1.0e6;
/// Straight pieces in each of a sphere's three circles.
pub const SPHERE_SEGMENTS: usize = 24;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DebugShapeKind {
    Line {
        from: [f32; 3],
        to: [f32; 3],
    },
    /// Drawn from `origin` to `origin + direction`.
    Ray {
        origin: [f32; 3],
        direction: [f32; 3],
    },
    /// Lined up with the world axes.
    Box {
        center: [f32; 3],
        size: [f32; 3],
    },
    Sphere {
        center: [f32; 3],
        radius: f32,
    },
    Text {
        position: [f32; 3],
        text: Arc<str>,
    },
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct DebugShape {
    #[serde(flatten)]
    pub kind: DebugShapeKind,
    /// Red, green, blue and alpha from 0 to 1, as shown on screen (sRGB).
    pub color: [f32; 4],
    /// Hidden behind nearer geometry instead of drawn on top.
    pub depth_test: bool,
}

/// One world-space line piece the renderer draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugSegment {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub color: [f32; 4],
    pub depth_test: bool,
}

/// Every shape a frame shows, in the order scripts drew them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct DebugShapes {
    pub shapes: Vec<DebugShape>,
}

impl DebugShape {
    /// The line pieces this shape is drawn with; none for a label.
    pub fn segments(&self, mut out: impl FnMut(DebugSegment)) {
        let mut piece = |from: [f32; 3], to: [f32; 3]| {
            out(DebugSegment {
                from,
                to,
                color: self.color,
                depth_test: self.depth_test,
            })
        };
        match &self.kind {
            DebugShapeKind::Line { from, to } => piece(*from, *to),
            DebugShapeKind::Ray { origin, direction } => piece(
                *origin,
                std::array::from_fn(|axis| origin[axis] + direction[axis]),
            ),
            DebugShapeKind::Box { center, size } => {
                let corner = |index: usize| -> [f32; 3] {
                    std::array::from_fn(|axis| {
                        let sign = if index >> axis & 1 == 0 { -0.5 } else { 0.5 };
                        center[axis] + sign * size[axis]
                    })
                };
                // The 12 edges: each corner joined to the corners one axis away.
                for index in 0..8 {
                    for axis in 0..3 {
                        if index >> axis & 1 == 0 {
                            piece(corner(index), corner(index | 1 << axis));
                        }
                    }
                }
            }
            DebugShapeKind::Sphere { center, radius } => {
                // One circle around each world axis.
                for plane in 0..3 {
                    let point = |step: usize| -> [f32; 3] {
                        let angle = step as f32 / SPHERE_SEGMENTS as f32 * std::f32::consts::TAU;
                        let (sin, cos) = angle.sin_cos();
                        let mut point = *center;
                        point[(plane + 1) % 3] += radius * cos;
                        point[(plane + 2) % 3] += radius * sin;
                        point
                    };
                    for step in 0..SPHERE_SEGMENTS {
                        piece(point(step), point(step + 1));
                    }
                }
            }
            DebugShapeKind::Text { .. } => {}
        }
    }

    /// How many line pieces [`segments`](Self::segments) gives.
    pub fn segment_count(&self) -> usize {
        match self.kind {
            DebugShapeKind::Line { .. } | DebugShapeKind::Ray { .. } => 1,
            DebugShapeKind::Box { .. } => 12,
            DebugShapeKind::Sphere { .. } => 3 * SPHERE_SEGMENTS,
            DebugShapeKind::Text { .. } => 0,
        }
    }
}

impl DebugShapes {
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    pub fn segment_count(&self) -> usize {
        self.shapes.iter().map(DebugShape::segment_count).sum()
    }

    /// Labels with their positions and colours.
    pub fn texts(&self) -> impl Iterator<Item = (&[f32; 3], &str, [f32; 4])> {
        self.shapes.iter().filter_map(|shape| match &shape.kind {
            DebugShapeKind::Text { position, text } => Some((position, &**text, shape.color)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(kind: DebugShapeKind) -> DebugShape {
        DebugShape {
            kind,
            color: [1.0; 4],
            depth_test: false,
        }
    }

    #[test]
    fn each_shape_gives_its_stated_pieces() {
        for kind in [
            DebugShapeKind::Line {
                from: [0.0; 3],
                to: [1.0; 3],
            },
            DebugShapeKind::Ray {
                origin: [1.0, 0.0, 0.0],
                direction: [0.0, 2.0, 0.0],
            },
            DebugShapeKind::Box {
                center: [0.0; 3],
                size: [2.0, 4.0, 6.0],
            },
            DebugShapeKind::Sphere {
                center: [0.0; 3],
                radius: 2.0,
            },
            DebugShapeKind::Text {
                position: [0.0; 3],
                text: "hit".into(),
            },
        ] {
            let shape = shape(kind);
            let mut pieces = Vec::new();
            shape.segments(|segment| pieces.push(segment));
            assert_eq!(pieces.len(), shape.segment_count(), "{shape:?}");
            match shape.kind {
                DebugShapeKind::Ray { .. } => {
                    assert_eq!(pieces[0].to, [1.0, 2.0, 0.0]);
                }
                DebugShapeKind::Box { .. } => {
                    // Every edge runs along one axis, half the size from the centre.
                    for piece in &pieces {
                        let changed = (0..3).filter(|&a| piece.from[a] != piece.to[a]).count();
                        assert_eq!(changed, 1);
                        assert_eq!(piece.from[0].abs(), 1.0);
                        assert_eq!(piece.to[2].abs(), 3.0);
                    }
                }
                DebugShapeKind::Sphere { .. } => {
                    for piece in &pieces {
                        let length = piece.from.iter().map(|v| v * v).sum::<f32>().sqrt();
                        assert!((length - 2.0).abs() < 1e-4);
                    }
                }
                _ => {}
            }
        }
    }
}
