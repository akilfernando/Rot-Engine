//! Settings chosen for a source the first time it is imported. This crate
//! runs no scripts: the editor passes in who chooses, as [`ImportRules`].
//! A choice is checked here as a sidecar is, before anything is written.
use super::addresses::{address_key, checked_address, AddressKind};
use super::*;
use serde_json::{Map, Value};
use std::time::SystemTime;

/// A source without a sidecar or an accepted import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewSource<'a> {
    /// Root-relative, such as `Assets/Textures/brick.png`.
    pub path: &'a str,
    /// `texture`, `mesh`, `sound`, `script` or `model`.
    pub kind: &'static str,
}

/// What one script chose, under the names a `.rotmeta` file uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChosenSettings {
    /// Names the script in a message about its settings.
    pub script: String,
    pub settings: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRefusal {
    /// The file is not imported. Kept until the file or the rules change.
    Refused(String),
    /// The rules were stopped before they answered. Nothing is kept.
    Stopped,
}

/// Chooses settings for new sources. Later entries win, setting by setting.
pub trait ImportRules: Send + Sync {
    fn choose(&self, source: NewSource) -> Result<Vec<ChosenSettings>, ImportRefusal>;
}

/// A refused file as it was, and why.
struct Refused {
    file: Option<(u64, Option<SystemTime>)>,
    message: String,
}

/// Who chooses settings for new sources, and which files were refused. The
/// caller keeps it between scans.
#[derive(Default)]
pub struct FirstImports {
    rules: Option<Arc<dyn ImportRules>>,
    refused: BTreeMap<String, Refused>,
    /// Files a stopped choice left without an answer.
    stopped: BTreeSet<String>,
    /// Addresses in the project's sidecars, read when a rule first gives
    /// one in a scan.
    addresses: Option<BTreeMap<String, String>>,
    /// Sources imported for the first time with no rules.
    pub without_rules: usize,
}

impl FirstImports {
    pub fn new(rules: Option<Arc<dyn ImportRules>>) -> Self {
        Self {
            rules,
            ..Default::default()
        }
    }

    /// Use other rules. Returns the sources the last ones refused or left:
    /// a scan of them asks again.
    pub fn set_rules(&mut self, rules: Option<Arc<dyn ImportRules>>) -> BTreeSet<PathBuf> {
        self.rules = rules;
        let refused = std::mem::take(&mut self.refused).into_keys();
        refused
            .chain(std::mem::take(&mut self.stopped))
            .map(PathBuf::from)
            .collect()
    }

    /// Who chooses now, for an import the caller makes outside a scan.
    pub fn rules(&self) -> Option<Arc<dyn ImportRules>> {
        self.rules.clone()
    }

    pub(super) fn begin_scan(&mut self) {
        self.addresses = None;
    }

    /// A sidecar was written; `is_new` for a first import.
    pub(super) fn count(&mut self, is_new: bool) {
        if is_new && self.rules.is_none() {
            self.without_rules += 1;
        }
    }

    /// Forget refused files that are gone or were imported.
    pub(super) fn end_scan(&mut self, root: &Path) {
        self.refused.retain(|source, _| {
            let path = root.join(source);
            path.is_file() && !sidecar_path(&path).is_file()
        });
    }

    /// The settings for `entry`, which holds the defaults. An error leaves
    /// the source without a sidecar.
    pub(super) fn choose(
        &mut self,
        store: &AssetStore,
        source: &str,
        importer: Importer,
        entry: Metadata,
    ) -> Result<Metadata, AssetError> {
        let Some(rules) = self.rules.clone() else {
            return Ok(entry);
        };
        let file = fs::symlink_metadata(store.root.join(source))
            .ok()
            .map(|file| (file.len(), file.modified().ok()));
        if let Some(refused) = self.refused.get(source) {
            if refused.file == file {
                return Err(error(refused.message.clone()));
            }
        }
        self.refused.remove(source);
        let chosen = match rules.choose(NewSource {
            path: source,
            kind: importer.name(),
        }) {
            Ok(chosen) => {
                self.stopped.remove(source);
                chosen
            }
            Err(ImportRefusal::Stopped) => {
                self.stopped.insert(source.to_owned());
                return Err(error("The import scripts were stopped."));
            }
            Err(ImportRefusal::Refused(message)) => {
                return Err(self.refuse(source, file, message));
            }
        };
        let mut result = entry;
        for ChosenSettings { script, settings } in &chosen {
            result = apply(source, importer, result, settings)
                .map_err(|error| self.refuse(source, file, format!("{script}: {error}")))?;
        }
        encode_metadata(std::slice::from_ref(&result))
            .map_err(|error| self.refuse(source, file, error.to_string()))?;
        if !result.address.is_empty() {
            // Another file has it now and may not at the next scan, so this
            // refusal is not kept. Two assets with one address would take it
            // from both.
            let addresses = self
                .addresses
                .get_or_insert_with(|| store.address_sources());
            let key = address_key(&result.address);
            if let Some(other) = addresses.get(&key).filter(|other| *other != source) {
                return Err(error(format!(
                    "The import scripts give it the address {:?}, which {other} has.",
                    result.address
                )));
            }
            addresses.insert(key, source.to_owned());
        }
        Ok(result)
    }

    fn refuse(
        &mut self,
        source: &str,
        file: Option<(u64, Option<SystemTime>)>,
        message: String,
    ) -> AssetError {
        let refused = Refused {
            file,
            message: message.clone(),
        };
        self.refused.insert(source.to_owned(), refused);
        error(message)
    }
}

impl Importer {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Asset(AssetKind::Texture) => "texture",
            Self::Asset(AssetKind::Mesh) => "mesh",
            Self::Asset(AssetKind::Sound) => "sound",
            Self::Asset(AssetKind::Script) => "script",
            Self::Model => "model",
        }
    }

    /// The settings a source of this kind has, by their names in a sidecar.
    fn setting_names(self, source: &str) -> Vec<&'static str> {
        let mut names: Vec<&str> = match self {
            Self::Asset(AssetKind::Texture) => vec![
                "texture_role",
                "texture_max_size",
                "texture_filter",
                "texture_edges",
                "texture_compression",
            ],
            // As the Inspector: only an OBJ has an Import Scale.
            Self::Asset(AssetKind::Mesh) if source.ends_with(".obj") => {
                vec!["mesh_normal_policy", "import_scale"]
            }
            Self::Asset(AssetKind::Mesh) => vec!["mesh_normal_policy"],
            Self::Asset(AssetKind::Sound) => {
                vec!["sound_load_type", "sound_encoding", "sound_beat"]
            }
            Self::Asset(AssetKind::Script) => Vec::new(),
            Self::Model => vec!["import_scale", "lods", "retarget_from", "humanoid"],
        };
        names.push("labels");
        if AddressKind::of(source).is_some() {
            names.push("address");
        }
        names
    }
}

/// `entry` with `settings` over it, each checked under its own name.
pub(super) fn apply(
    source: &str,
    importer: Importer,
    entry: Metadata,
    settings: &Map<String, Value>,
) -> Result<Metadata, AssetError> {
    let names = importer.setting_names(source);
    let mut result = entry;
    for (name, value) in settings {
        if !names.contains(&name.as_str()) {
            return Err(error(format!(
                "a {} has no setting {name:?}; it has {}",
                importer.name(),
                names.join(", ")
            )));
        }
        let mut fields = serde_json::to_value(&result)?;
        // An empty Lua table does not say whether it is a list.
        let empty = value.as_object().is_some_and(Map::is_empty);
        let list = matches!(name.as_str(), "labels" | "lods" | "retarget_from");
        fields[name] = if empty && list {
            Value::Array(Vec::new())
        } else {
            value.clone()
        };
        result = serde_json::from_value(fields).map_err(|err| error(format!("{name}: {err}")))?;
    }
    result.set_texture_settings(result.texture_settings());
    result.labels = edits::checked_labels(&result.labels)?;
    if !result.address.is_empty() {
        result.address = checked_address(&result.address)?;
    }
    match importer {
        Importer::Asset(kind) => {
            super::settings(kind, &result)?;
        }
        Importer::Model => {
            if let Some(scale) = result.import_scale {
                scale.validate()?;
            }
            crate::validate_lods(&result.lods)?;
            validate_retarget_from(&result.id, &result.retarget_from)?;
        }
    }
    result.import_scale = result
        .import_scale
        .and_then(|scale| ImportScale::stored(scale.0));
    Ok(result)
}

#[cfg(test)]
#[path = "project_first_import_tests.rs"]
mod tests;
