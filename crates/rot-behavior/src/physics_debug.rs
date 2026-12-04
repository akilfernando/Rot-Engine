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
}

impl Snapshot {
    pub(super) const CONTACT_LIMIT: usize = 256;
    pub(super) const CATEGORY_LIMIT: usize = 128;
    pub(super) const SCAN_LIMIT: usize = 4096;
    // Two object/component IDs per record, at most 640 records.
    pub(super) const ID_LIMIT: usize = 256;
    /// Walkable-ground edges kept, in Play and in the editor's outline.
    pub const WALKABLE_LIMIT: usize = 4096;
}
