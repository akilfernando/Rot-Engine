//! Import rules on a request to import one file, as an AI app makes it. The
//! settings the request names win over the rules, and a refusal ends it.
use super::addresses::address_key;
use super::first_import::apply;
use super::*;
use crate::AssetRequest;
use serde_json::{Map, Value};

/// A sidecar written ahead of its catalog entry.
pub(crate) struct WrittenImport {
    path: PathBuf,
    before: Option<Vec<Metadata>>,
    after: Vec<Metadata>,
}

impl WrittenImport {
    /// Put the sidecar back when the import failed. One that changed since
    /// is somebody else's, and stays.
    pub(crate) fn undo(self) {
        let current = existing_metadata(&self.path).ok().flatten();
        if current.as_ref() != Some(&self.after) {
            return;
        }
        let _ = match &self.before {
            Some(before) => write_metadata(&self.path, Some(&self.after), before),
            None => fs::remove_file(&self.path).map_err(Into::into),
        };
    }
}

impl AssetRequest {
    /// Whether this imports a file of `Assets/` under a new ID. Only such a
    /// request asks import rules.
    pub fn is_new_import(&self) -> bool {
        requested_import(&self.mutation).is_ok_and(|request| {
            request.is_some_and(|(source, _, entry)| self.is_new(source, &entry.id))
        })
    }

    fn is_new(&self, source: &str, id: &str) -> bool {
        let registry = &self.store.registry;
        source.starts_with("Assets/")
            && !registry.assets.contains_key(id)
            && !registry.models.contains_key(id)
            && !(self.store.sidecar_entries(source).iter()).any(|entry| entry.id == id)
    }

    /// Let `rules` choose the settings of a new import that `named` does not
    /// have. Returns the ones they set; both use the names of a sidecar.
    pub fn choose_settings(
        &mut self,
        rules: &dyn ImportRules,
        named: &[&str],
    ) -> Result<Map<String, Value>, AssetError> {
        let mut applied = Map::new();
        let Some((source, importer, entry)) = requested_import(&self.mutation)? else {
            return Ok(applied);
        };
        if !self.is_new(source, &entry.id) {
            return Ok(applied);
        }
        let chosen = rules
            .choose(NewSource {
                path: source,
                kind: importer.name(),
            })
            .map_err(|refusal| match refusal {
                ImportRefusal::Refused(message) => error(message),
                ImportRefusal::Stopped => {
                    error("The import scripts were stopped or changed. Try again.")
                }
            })?;
        let mut result = entry;
        for ChosenSettings { script, settings } in chosen {
            // Checked whole, so a wrong setting is found whoever imports.
            apply(source, importer, result.clone(), &settings)
                .map_err(|failure| error(format!("{script}: {failure}")))?;
            let settings: Map<_, _> = settings
                .into_iter()
                .filter(|(name, _)| !named.contains(&name.as_str()))
                .collect();
            result = apply(source, importer, result, &settings)
                .map_err(|failure| error(format!("{script}: {failure}")))?;
            applied.extend(settings);
        }
        encode_metadata(std::slice::from_ref(&result))?;
        if !result.address.is_empty() {
            let owners = self.store.address_owners();
            if let Some((_, other)) = owners.get(&address_key(&result.address)) {
                return Err(error(format!(
                    "The import scripts give it the address {:?}, which {other} has.",
                    result.address
                )));
            }
        }
        // As written: trimmed, sorted and with lists as lists.
        let written = serde_json::to_value(&result)?;
        for (name, value) in &mut applied {
            match written.get(name) {
                Some(written) => *value = written.clone(),
                None if value.as_object().is_some_and(Map::is_empty) => {
                    *value = Value::Array(Vec::new());
                }
                None => {}
            }
        }
        // The file may already have an import like the one the rules made.
        let mutation = import_mutation(source, importer, result.clone())?;
        crate::mutations::validate_mutation(&self.store, &mutation)?;
        self.mutation = mutation;
        self.chosen = Some(result);
        Ok(applied)
    }
}

impl AssetStore {
    /// Write the entry rules chose for `mutation`, before the catalog has
    /// it: a stop in between leaves a sidecar the next scan imports.
    pub(crate) fn write_chosen_import(
        &self,
        mutation: &AssetMutation,
        entry: Metadata,
    ) -> Result<WrittenImport, AssetError> {
        let (source, ..) =
            requested_import(mutation)?.ok_or_else(|| error("Nothing to import."))?;
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        let before = existing_metadata(&path)?;
        let mut after = before.clone().unwrap_or_default();
        for registered in self.registered_interpretations(source) {
            if !after.iter().any(|entry| entry.id == registered.id) {
                after.push(registered);
            }
        }
        after.push(entry);
        write_metadata(&path, before.as_deref(), &after)?;
        Ok(WrittenImport {
            path,
            before,
            after,
        })
    }
}

#[cfg(test)]
#[path = "project_import_request_tests.rs"]
mod tests;
