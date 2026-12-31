//! What import rules would change on textures and sounds that are already
//! imported. Nothing is written: the caller publishes the edits as one
//! batch, with the guards and the Undo step of any other import edit.
use super::addresses::address_key;
use super::first_import::apply;
use super::*;
use crate::AssetInfo;

/// The edits rules ask for, and what they do not change.
#[derive(Debug, Default)]
pub struct PlannedImports {
    pub edits: Vec<ImportEdit>,
    /// Textures and sounds the rules were asked about.
    pub asked: usize,
    /// Assets left as they are, by source, and why.
    pub refused: Vec<(String, String)>,
    /// Textures whose rules give another role. A role is chosen at the
    /// first import: materials refer to the texture as what it was then.
    pub kept_roles: usize,
}

impl AssetStore {
    /// Ask `rules` about each texture and sound of `ids`. Other assets are
    /// left out. A refused asset does not hold up the others. `keep` gets
    /// how many are done, and ends the work by returning false.
    pub fn plan_import_rules(
        &self,
        ids: &[String],
        rules: &dyn ImportRules,
        keep: impl Fn(usize) -> bool,
    ) -> Result<PlannedImports, AssetError> {
        let mut assets: Vec<_> = ids
            .iter()
            .filter_map(|id| self.asset_info(id))
            .filter(|info| {
                info.source.starts_with("Assets/")
                    && matches!(info.kind, AssetKind::Texture | AssetKind::Sound)
                    && matches!(Importer::from_path(&info.source), Some(Importer::Asset(kind)) if kind == info.kind)
            })
            .collect();
        // Several imports of one image are asked about once.
        assets.sort_by(|a, b| (&a.source, &a.id).cmp(&(&b.source, &b.id)));
        assets.dedup_by(|a, b| a.id == b.id);
        let mut plan = PlannedImports {
            asked: assets.len(),
            ..Default::default()
        };
        let mut addresses = None;
        let mut last: Option<(&str, Result<Vec<ChosenSettings>, String>)> = None;
        for (index, info) in assets.into_iter().enumerate() {
            if !keep(index) {
                return Err(edits::cancelled());
            }
            let source = info.source.as_str();
            if last.as_ref().is_none_or(|(asked, _)| *asked != source) {
                let importer = Importer::Asset(info.kind);
                let answer = rules.choose(NewSource {
                    path: source,
                    kind: importer.name(),
                });
                let answer = match answer {
                    Ok(chosen) => Ok(chosen),
                    Err(ImportRefusal::Refused(message)) => Err(message),
                    Err(ImportRefusal::Stopped) => return Err(edits::cancelled()),
                };
                last = Some((source, answer));
            }
            let (_, answer) = last.as_ref().expect("asked above");
            let planned = match answer {
                Ok(chosen) => self.plan_asset(info, chosen, &mut addresses),
                Err(message) => Err(message.clone()),
            };
            match planned {
                Ok((edits, kept_role)) => {
                    plan.edits.extend(edits);
                    plan.kept_roles += usize::from(kept_role);
                }
                Err(message) => plan.refused.push((source.to_owned(), message)),
            }
        }
        Ok(plan)
    }

    fn plan_asset(
        &self,
        info: &AssetInfo,
        chosen: &[ChosenSettings],
        addresses: &mut Option<BTreeMap<String, (String, String)>>,
    ) -> Result<(Vec<ImportEdit>, bool), String> {
        if info.status != AssetStatus::Ready {
            return Err("it did not import; fix the file first".into());
        }
        let source = info.source.as_str();
        let before = self
            .sidecar_entries(source)
            .into_iter()
            .find(|entry| entry.id == info.id)
            .ok_or("its .rotmeta file does not have it; refresh Assets and retry")?;
        let mut after = before.clone();
        for ChosenSettings { script, settings } in chosen {
            after = apply(source, Importer::Asset(info.kind), after, settings)
                .map_err(|error| format!("{script}: {error}"))?;
        }
        let role = |entry: &Metadata| entry.texture_role.unwrap_or(TextureRole::BaseColor);
        let kept_role = role(&after) != role(&before);
        after.texture_role = before.texture_role;
        encode_metadata(std::slice::from_ref(&after)).map_err(|error| error.to_string())?;
        if after.address != before.address {
            let addresses = addresses.get_or_insert_with(|| self.address_owners());
            let key = address_key(&after.address);
            if let Some((_, other)) = addresses.get(&key).filter(|(id, _)| *id != info.id) {
                return Err(format!(
                    "The import scripts give it the address {:?}, which {other} has.",
                    after.address
                ));
            }
            addresses.remove(&address_key(&before.address));
            if !after.address.is_empty() {
                addresses.insert(key, (info.id.clone(), source.to_owned()));
            }
        }
        let values = [
            (
                ImportValue::Texture(before.texture_settings()),
                ImportValue::Texture(after.texture_settings()),
            ),
            (
                ImportValue::Sound(before.sound_settings()),
                ImportValue::Sound(after.sound_settings()),
            ),
            (
                ImportValue::Labels(before.labels),
                ImportValue::Labels(after.labels),
            ),
            (
                ImportValue::Address(before.address),
                ImportValue::Address(after.address),
            ),
        ];
        let edits = values
            .into_iter()
            .filter(|(before, after)| before != after)
            .map(|(before, after)| ImportEdit {
                id: info.id.clone(),
                source: source.to_owned(),
                before,
                after,
            });
        Ok((edits.collect(), kept_role))
    }

    /// The asset ID and source that have each address, by [`address_key`].
    pub(super) fn address_owners(&self) -> BTreeMap<String, (String, String)> {
        self.noted_entries()
            .into_iter()
            .filter(|(_, entry)| !entry.address.is_empty())
            .map(|(source, entry)| (address_key(&entry.address), (entry.id, source)))
            .collect()
    }
}

#[cfg(test)]
#[path = "project_import_plan_tests.rs"]
mod tests;
