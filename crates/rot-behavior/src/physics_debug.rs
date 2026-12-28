//! Immutable, bounded diagnostics from an accepted component physics step.

/// An actual collider shape participating in a physics pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub object: String,
    pub component: String,
    pub layer: u8,
    pub is_sensor: bool,
}

/// The normal points away from the second shape and toward the receiving first shape.
#[derive(Clone, Debug)]
pub struct Contact {
    pub shapes: [Shape; 2],
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

#[derive(Clone, Debug)]
pub struct Sensor {
    pub shapes: [Shape; 2],
    pub center: [f64; 3],
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub owner: String,
    pub connected: Option<String>,
    pub component: String,
    pub layers: [Option<u8>; 2],
    pub anchors: [[f64; 3]; 2],
    pub axis: Option<[f64; 3]>,
}

/// A Vehicle wheel: its suspension top and where the tyre meets the
/// ground, or would at full extension when it is in the air.
#[derive(Clone, Debug)]
pub struct Wheel {
    /// The Vehicle's object.
    pub object: String,
    pub top: [f64; 3],
    pub bottom: [f64; 3],
    pub grounded: bool,
    pub layer: u8,
}

/// A Nav Agent's way ahead, for Navigation Paths.
#[derive(Clone, Debug, PartialEq)]
pub struct NavPath {
    /// The agent's object.
    pub object: String,
    /// Where the agent is now, then each point still ahead.
    pub points: Vec<[f64; 3]>,
    pub destination: Option<[f64; 3]>,
    /// `idle`, `moving`, `arrived` or `unreachable`, as Lua reads it.
    pub status: &'static str,
}

/// A Navigation Area as it applies this tick.
#[derive(Clone, Debug, PartialEq)]
pub struct NavArea {
    pub object: String,
    /// The box's corners in world space; bit 0 of the index is +x, bit 1
    /// is +y and bit 2 is +z in the box's own axes.
    pub corners: [[f64; 3]; 8],
    pub cost: f32,
    pub blocked: bool,
}

/// An enabled Force Volume as it applies this tick.
#[derive(Clone, Debug, PartialEq)]
pub struct ForceVolume {
    pub object: String,
    /// The box's corners in world space; bit 0 of the index is +x, bit 1
    /// is +y and bit 2 is +z in the box's own axes.
    pub corners: [[f64; 3]; 8],
    /// The middle of the box.
    pub centre: [f64; 3],
    /// The push in the world at full strength: an acceleration or newtons.
    pub push: [f64; 3],
}

#[derive(Debug, Default)]
pub struct Snapshot {
    pub tick: u64,
    pub commit_revision: u64,
    pub epoch: u64,
    pub contacts: Vec<Contact>,
    pub sweeps: Vec<Contact>,
    pub sensors: Vec<Sensor>,
    pub joints: Vec<Joint>,
    /// The edges of the ground a Nav Agent can stand on, as world-space
    /// segments. Empty until an agent has asked for a path.
    pub walkable: Vec<[[f64; 3]; 2]>,
    /// Every Vehicle's wheels.
    pub wheels: Vec<Wheel>,
    pub truncated: bool,
    /// Every enabled Nav Agent's path, in scene order.
    pub nav_paths: Vec<NavPath>,
    /// Every enabled Navigation Area, in scene order.
    pub nav_areas: Vec<NavArea>,
    /// Every enabled Force Volume, in scene order.
    pub force_volumes: Vec<ForceVolume>,
}

impl Snapshot {
    pub(super) const CONTACT_LIMIT: usize = 256;
    pub(super) const CATEGORY_LIMIT: usize = 128;
    pub(super) const SCAN_LIMIT: usize = 4096;
    // Two object/component IDs per record, at most 640 records.
    pub(super) const ID_LIMIT: usize = 256;
    /// Walkable-ground edges kept, in Play and in the editor's outline.
    pub const WALKABLE_LIMIT: usize = 4096;
    /// Nav Agent paths, Navigation Areas and Force Volumes kept, each.
    pub const NAV_LIMIT: usize = 256;
}
