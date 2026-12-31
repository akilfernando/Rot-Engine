//! Addresses: the names by which a script loads assets while the game runs.
//! An asset's address is in its `.rotmeta` file, so it goes with the file.
use super::*;
use std::fmt::Write as _;

/// Bytes in one address.
pub const MAX_ADDRESS_BYTES: usize = 128;

/// The form addresses are found and compared by. Two that differ only in
/// case are one address.
pub fn address_key(address: &str) -> String {
    address.trim().to_lowercase()
}

/// An address as a sidecar stores it, without the space around it. Refuses
/// one that a script could not name in one way only.
pub fn checked_address(address: &str) -> Result<String, AssetError> {
    let address = address.trim();
    if address.is_empty() {
        return Err(error("An address needs at least one character."));
    }
    if address.len() > MAX_ADDRESS_BYTES {
        return Err(error(format!(
            "An address can have at most {MAX_ADDRESS_BYTES} bytes."
        )));
    }
    if address
        .chars()
        .any(|c| c.is_control() || "\"\\".contains(c))
    {
        return Err(error(
            "An address cannot have a quote, a backslash or a control character.",
        ));
    }
    if address
        .split('/')
        .any(|part| part.is_empty() || part.trim() != part)
    {
        return Err(error(
            "An address needs a name on both sides of each slash, without spaces around it.",
        ));
    }
    Ok(address.to_owned())
}

/// What a script gets for an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressKind {
    Prefab,
    Mesh,
    Texture,
    Material,
    Sound,
    Clip,
}

impl AddressKind {
    /// The kind of the assets in `source`, or `None` where they cannot be
    /// loaded by address.
    pub fn of(source: &str) -> Option<Self> {
        if source.ends_with(".prefab") {
            return Some(Self::Prefab);
        }
        if source.ends_with(MATERIAL_EXTENSION) {
            return Some(Self::Material);
        }
        if source.ends_with(ANIMATION_CLIP_EXTENSION) {
            return Some(Self::Clip);
        }
        match Importer::from_path(source)? {
            Importer::Asset(AssetKind::Mesh) => Some(Self::Mesh),
            Importer::Asset(AssetKind::Texture) => Some(Self::Texture),
            Importer::Asset(AssetKind::Sound) => Some(Self::Sound),
            Importer::Asset(AssetKind::Script) | Importer::Model => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Prefab => "prefab",
            Self::Mesh => "mesh",
            Self::Texture => "texture",
            Self::Material => "material",
            Self::Sound => "sound",
            Self::Clip => "clip",
        }
    }
}

/// An asset with an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressedAsset {
    /// As the creator wrote it.
    pub address: String,
    pub id: String,
    pub source: String,
    pub kind: AddressKind,
}

/// The addresses of a project. One that cannot be used takes nothing from
/// the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectAddresses {
    /// By [`address_key`].
    pub assets: BTreeMap<String, AddressedAsset>,
    /// Why an address cannot be used, by [`address_key`]. Two assets with
    /// one address are named here with both paths and are not in `assets`.
    pub problems: BTreeMap<String, String>,
    /// What each asset's sidecar has, usable or not, by asset ID.
    pub written: BTreeMap<String, String>,
}

impl ProjectAddresses {
    pub(super) fn collect(entries: impl IntoIterator<Item = (String, Metadata)>) -> Self {
        let mut found = Self::default();
        let mut by_key = BTreeMap::<String, Vec<(String, Metadata)>>::new();
        for (source, entry) in entries {
            if !entry.address.is_empty() {
                found
                    .written
                    .insert(entry.id.clone(), entry.address.clone());
                by_key
                    .entry(address_key(&entry.address))
                    .or_default()
                    .push((source, entry));
            }
        }
        for (key, mut claims) in by_key {
            let problem = if claims.len() > 1 {
                Some(shared(&claims[0].1.address, &claims))
            } else {
                let (source, entry) = &claims[0];
                let told = |reason: &str| format!("{source}: {reason}");
                match checked_address(&entry.address) {
                    Err(error) => Some(told(&error.to_string())),
                    Ok(_) if AddressKind::of(source).is_none() => Some(told(CANNOT_HAVE_ADDRESS)),
                    Ok(_) => None,
                }
            };
            if let Some(problem) = problem {
                found.problems.insert(key, problem);
                continue;
            }
            let (source, entry) = claims.remove(0);
            let kind = AddressKind::of(&source).expect("checked above");
            let asset = AddressedAsset {
                address: entry.address.trim().to_owned(),
                id: entry.id,
                source,
                kind,
            };
            found.assets.insert(key, asset);
        }
        found
    }

    /// Why the asset `id` cannot be loaded by its address, if it cannot.
    pub fn problem_of(&self, id: &str) -> Option<&str> {
        let key = address_key(self.written.get(id)?);
        self.problems.get(&key).map(String::as_str)
    }
}

const CANNOT_HAVE_ADDRESS: &str =
    "Only prefabs, meshes, textures, materials, sounds and Animation Clips can have an address. For a model, make a prefab.";

fn shared(address: &str, claims: &[(String, Metadata)]) -> String {
    let mut text = format!("The address {address:?} is on more than one asset: ");
    for (index, (source, _)) in claims.iter().enumerate() {
        let comma = if index > 0 { ", " } else { "" };
        let _ = write!(text, "{comma}{source}");
    }
    text.push('.');
    text
}

impl AssetStore {
    /// Every addressed asset in `Assets/`.
    pub fn read_project_addresses(&self) -> ProjectAddresses {
        ProjectAddresses::collect(self.noted_entries())
    }

    /// Which source has each address, by [`address_key`].
    pub(super) fn address_sources(&self) -> BTreeMap<String, String> {
        self.noted_entries()
            .into_iter()
            .filter(|(_, entry)| !entry.address.is_empty())
            .map(|(source, entry)| (address_key(&entry.address), source))
            .collect()
    }

    /// The sidecar entries that have labels or an address, with their
    /// sources. A sidecar that does not read is left out; the scan that
    /// imports it reports why.
    pub(super) fn noted_entries(&self) -> Vec<(String, Metadata)> {
        let has = |bytes: &[u8], name: &[u8]| bytes.windows(name.len()).any(|text| text == name);
        let mut found = Vec::new();
        for sidecar in project_paths(&self.root, METADATA_EXTENSION).unwrap_or_default() {
            let Ok(bytes) = read_bounded(&self.root.join(&sidecar), MAX_PROJECT_SIDECAR_BYTES)
            else {
                continue;
            };
            if !has(&bytes, b"\"labels\"") && !has(&bytes, b"\"address\"") {
                continue;
            }
            let source = sidecar.trim_end_matches(METADATA_EXTENSION);
            for entry in parse_metadata(&bytes).unwrap_or_default() {
                if !entry.labels.is_empty() || !entry.address.is_empty() {
                    found.push((source.to_owned(), entry));
                }
            }
        }
        found
    }

    /// Refuse a batch that would give an address to a second asset or to one
    /// that cannot have it.
    pub(super) fn check_address_edits(&self, edits: &[ImportEdit]) -> Result<(), AssetError> {
        let given: BTreeMap<&str, (&str, &str)> = edits
            .iter()
            .filter_map(|edit| match &edit.after {
                ImportValue::Address(after) => {
                    Some((&*edit.id, (edit.source.as_str(), after.as_str())))
                }
                _ => None,
            })
            .collect();
        if given.values().all(|(_, address)| address.is_empty()) {
            return Ok(());
        }
        let mut taken = BTreeMap::<String, String>::new();
        for (source, entry) in self.noted_entries() {
            if !entry.address.is_empty() && !given.contains_key(entry.id.as_str()) {
                taken.insert(address_key(&entry.address), source);
            }
        }
        for (source, address) in given.values().filter(|(_, address)| !address.is_empty()) {
            let address = checked_address(address)?;
            if AddressKind::of(source).is_none() {
                return Err(error(CANNOT_HAVE_ADDRESS));
            }
            if let Some(other) = taken.insert(address_key(&address), (*source).to_owned()) {
                return Err(error(format!(
                    "{source} cannot have the address {address:?}: {other} has it."
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "project_addresses_tests.rs"]
mod tests;
