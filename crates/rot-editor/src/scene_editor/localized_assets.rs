//! Checks of `localized-assets.csv` against the project's imports, shared by
//! the Localization page, its Check and Build.
use crate::strings::Text;
use rot_assets::{AssetStore, TextureRole};
use rot_scene::localization::assets::LanguageAssets;

/// What an asset must share with the one it is used instead of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Texture(TextureRole),
    Sound,
}

/// The kind of a picture or sound that is ready to use.
pub(super) fn kind(store: &AssetStore, id: &str) -> Option<Kind> {
    match store.texture(id) {
        Some(texture) => Some(Kind::Texture(texture.role)),
        None => store.sound(id).is_some().then_some(Kind::Sound),
    }
}

/// One entry the game passes over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Problem {
    pub(super) asset: String,
    /// The language of a replacement; none for the original itself.
    pub(super) language: Option<String>,
    /// The asset with the problem.
    pub(super) id: String,
    pub(super) reason: Reason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    /// No picture or sound with this ID is imported and ready.
    Missing,
    /// It is ready, but of another kind than the original.
    DifferentKind,
    /// The column is not a language of `strings.csv`.
    UnknownLanguage,
}

impl Reason {
    /// The kind of row `project_localization_inspect` reports.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Missing => "missing_asset",
            Self::DifferentKind => "different_asset_kind",
            Self::UnknownLanguage => "unknown_asset_language",
        }
    }

    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Missing => Text::LocalizedAssetMissing,
            Self::DifferentKind => Text::LocalizedAssetDifferentKind,
            Self::UnknownLanguage => Text::LocalizedAssetUnknownLanguage,
        }
        .plain()
    }
}

/// An asset's file path, or its ID when nothing has it.
pub(super) fn asset_name<'a>(store: Option<&'a AssetStore>, id: &'a str) -> &'a str {
    store
        .and_then(|store| store.asset_info(id))
        .map_or(id, |info| &info.source)
}

/// What is wrong with one replacement, if anything.
pub(super) fn replacement_reason(
    store: Option<&AssetStore>,
    original: Kind,
    id: &str,
) -> Option<Reason> {
    match store.and_then(|store| kind(store, id)) {
        None => Some(Reason::Missing),
        Some(other) if other != original => Some(Reason::DifferentKind),
        Some(_) => None,
    }
}

/// The project's table; none when there is none or it cannot be read.
pub(super) fn table_of(store: &AssetStore) -> Option<std::sync::Arc<LanguageAssets>> {
    let project = super::project_startup::ProjectDirectory::capture(store.root()).ok()?;
    Some(project.read_language_assets().ok().flatten()?.1)
}

/// The pictures or sounds that other languages use in place of `asset`, with
/// its kind and a line for each that the game passes over. `None` when the
/// asset itself is not ready.
pub(super) fn usable<'a>(
    table: &'a LanguageAssets,
    asset: &str,
    store: &AssetStore,
) -> Option<(Kind, Vec<&'a String>, Vec<String>)> {
    let cells = table.rows.get(asset)?;
    let original = kind(store, asset)?;
    let (mut ids, mut passed_over) = (Vec::new(), Vec::new());
    for (language, id) in table.languages.iter().zip(cells) {
        if id.is_empty() || id == asset {
            continue;
        }
        match replacement_reason(Some(store), original, id) {
            None => ids.push(id),
            Some(reason) => passed_over.push(format!(
                "{} ({language}): {}: {}",
                asset_name(Some(store), asset),
                asset_name(Some(store), id),
                reason.text()
            )),
        }
    }
    Some((original, ids, passed_over))
}

/// Every entry the game passes over, by original and then column order.
/// `languages` are the project's, from `strings.csv`.
pub(super) fn problems(
    table: &LanguageAssets,
    languages: &[String],
    store: Option<&AssetStore>,
) -> Vec<Problem> {
    let mut found = Vec::new();
    for language in &table.languages {
        if !languages.contains(language) {
            found.push(Problem {
                asset: String::new(),
                language: Some(language.clone()),
                id: String::new(),
                reason: Reason::UnknownLanguage,
            });
        }
    }
    for (asset, cells) in &table.rows {
        let Some(original) = store.and_then(|store| kind(store, asset)) else {
            found.push(Problem {
                asset: asset.clone(),
                language: None,
                id: asset.clone(),
                reason: Reason::Missing,
            });
            continue;
        };
        for (language, id) in table.languages.iter().zip(cells) {
            if id.is_empty() || id == asset {
                continue;
            }
            if let Some(reason) = replacement_reason(store, original, id) {
                found.push(Problem {
                    asset: asset.clone(),
                    language: Some(language.clone()),
                    id: id.clone(),
                    reason,
                });
            }
        }
    }
    found
}
