//! The assets a game can load by address, as a build lists them.
use std::collections::BTreeSet;

use rot_assets::AddressKind;
use serde::{Deserialize, Serialize};

use crate::part_assets::AssetFiles;

/// One asset with an address, and all that comes with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressedAsset {
    /// As the creator wrote it.
    pub address: String,
    pub kind: AddressKind,
    pub id: String,
    /// The prefabs and scenes it can place, by their key in a scene's
    /// `runtime_prefabs`: itself and those its scripts name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub prefabs: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "AssetFiles::is_empty")]
    pub files: AssetFiles,
}

impl AddressedAsset {
    pub fn new(address: String, kind: AddressKind, id: String) -> Self {
        Self {
            address,
            kind,
            id,
            prefabs: BTreeSet::new(),
            files: AssetFiles::default(),
        }
    }
}
