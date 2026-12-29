//! The project's `strings.csv` and `localized-assets.csv`: each is read with
//! the project's identity checked and replaced only while it is still what
//! was read.
use super::*;
use rot_scene::localization::assets::{LanguageAssets, ASSETS_FILE};
use std::sync::Arc;

pub(crate) const ASSETS_CHANGED: &str =
    "localized-assets.csv changed. Refresh Localization and try again.";

/// The bytes of `localized-assets.csv` and the table they parse to.
pub(crate) type LanguageAssetsFile = Parsed<LanguageAssets>;

type Parsed<T> = (Arc<[u8]>, Arc<T>);

struct TableFile {
    name: &'static str,
    changed: &'static str,
    too_large: &'static str,
    check: fn(&[u8]) -> Result<(), String>,
}

const STRINGS: TableFile = TableFile {
    name: STRINGS_FILE,
    changed: STRINGS_CHANGED,
    too_large: "strings.csv exceeds the 4 MiB size limit.",
    check: |bytes| StringTable::parse_bytes(bytes).map(drop),
};
const ASSETS: TableFile = TableFile {
    name: ASSETS_FILE,
    changed: ASSETS_CHANGED,
    too_large: "localized-assets.csv exceeds the 4 MiB size limit.",
    check: |bytes| LanguageAssets::parse_bytes(bytes).map(drop),
};

impl ProjectDirectory {
    pub(crate) fn read_strings(&self) -> Result<Option<StringsFile>, String> {
        Observation::rooted(&self.root, Some(&self.identity))?.string_table()
    }

    pub(crate) fn read_language_assets(&self) -> Result<Option<LanguageAssetsFile>, String> {
        Observation::rooted(&self.root, Some(&self.identity))?.language_assets()
    }

    pub(crate) fn replace_strings(&self, edit: &ProjectStringsEdit) -> Result<(), String> {
        self.replace_table(&STRINGS, edit)
    }

    pub(crate) fn replace_language_assets(&self, edit: &ProjectStringsEdit) -> Result<(), String> {
        self.replace_table(&ASSETS, edit)
    }

    fn replace_table(&self, table: &TableFile, edit: &ProjectStringsEdit) -> Result<(), String> {
        let observed = Observation::rooted(&self.root, Some(&self.identity))?;
        observed.with_project_lock(|| {
            let before = edit.before.as_deref();
            let current = observed.read_table(table)?;
            if current.as_ref().map(|file| file.bytes.as_slice()) != before {
                return Err(table.changed.into());
            }
            let verify = || {
                observed.verify_root()?;
                if observed.read_table(table)? != current {
                    return Err(table.changed.into());
                }
                Ok(())
            };
            match edit.after.as_deref() {
                after if after == before => Ok(()),
                Some(bytes) => {
                    (table.check)(bytes)?;
                    observed.publish_sibling(table.name, before.is_some(), bytes, verify)
                }
                None => {
                    verify()?;
                    observed.remove_sibling(table.name)
                }
            }
        })
    }
}

impl Observation {
    /// The bytes of the project's `strings.csv` and the table they parse to,
    /// or `None` when the project has no such file. A malformed file is an
    /// error that names the line.
    pub(crate) fn string_table(&self) -> Result<Option<StringsFile>, String> {
        self.parsed_table(&STRINGS, StringTable::parse_bytes)
    }

    /// As [`Self::string_table`], for `localized-assets.csv`.
    pub(crate) fn language_assets(&self) -> Result<Option<LanguageAssetsFile>, String> {
        self.parsed_table(&ASSETS, LanguageAssets::parse_bytes)
    }

    fn parsed_table<T>(
        &self,
        table: &TableFile,
        parse: fn(&[u8]) -> Result<T, String>,
    ) -> Result<Option<Parsed<T>>, String> {
        let result = self
            .read_table(table)?
            .map(|file| {
                let parsed = parse(&file.bytes)?;
                Ok((file.bytes.into(), parsed.into()))
            })
            .transpose();
        self.verify_root()?;
        result
    }

    fn read_table(&self, table: &TableFile) -> Result<Option<ObservedFile>, String> {
        self.read_sibling(
            table.name,
            MAX_FILE_BYTES as u64,
            table.changed,
            table.too_large,
        )
        .map_err(|failure| {
            if failure == table.changed {
                failure
            } else {
                format!("Could not read {}: {failure}", table.name)
            }
        })
    }
}
