//! The build packs the fonts listed in Project Settings → Localization.
use super::{BuildFailure, BuildFailureKind};
use rot_app::creation::PlayerWindow;
use std::path::Path;

/// The build folder that holds the packed fonts.
pub(super) const PACKED_FONTS: &str = "fonts";

/// Read and check each listed font, and point the profile at the packed
/// copies, `fonts/<n>-<name>`, in the same order. A font that cannot be read
/// or used fails the build and is named.
pub(super) fn pack_fonts(
    player: &mut PlayerWindow,
    project_root: &Path,
) -> Result<Vec<(String, Vec<u8>)>, BuildFailure> {
    let listed = &player.localization.fonts;
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let root = rot_app::ResourceRoot::new(project_root)
        .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
    let loaded = rot_app::game_fonts::load(listed, |path, limit| root.read(path, limit));
    if let Some(problem) = loaded.problems.first() {
        return Err(BuildFailureKind::AssetUnavailable.detail(problem));
    }
    let mut packed = Vec::with_capacity(listed.len());
    for (index, path) in listed.iter().enumerate() {
        let name = path.rsplit('/').next().unwrap_or(path);
        let name: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let bytes = root
            .read(path, rot_app::game_fonts::MAX_FONT_BYTES)
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        packed.push((format!("{PACKED_FONTS}/{index}-{name}"), bytes));
    }
    player.localization.fonts = packed.iter().map(|(name, _)| name.clone()).collect();
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_font() -> Vec<u8> {
        let definitions = eframe::egui::FontDefinitions::default();
        let name = &definitions.families[&eframe::egui::FontFamily::Proportional][0];
        definitions.font_data[name].bytes().to_vec()
    }

    #[test]
    fn listed_fonts_are_packed_in_order_and_a_bad_one_fails_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Assets/Fonts")).unwrap();
        let font = real_font();
        std::fs::write(dir.path().join("Assets/Fonts/Main Font.ttf"), &font).unwrap();
        std::fs::write(dir.path().join("Assets/Fonts/Extra.otf"), &font).unwrap();
        std::fs::write(dir.path().join("Assets/Fonts/Bad.ttf"), b"nope").unwrap();
        let mut player = PlayerWindow::default();
        assert!(pack_fonts(&mut player, dir.path()).unwrap().is_empty());
        player.localization.fonts = vec![
            "Assets/Fonts/Main Font.ttf".into(),
            "Assets/Fonts/Extra.otf".into(),
        ];
        let packed = pack_fonts(&mut player, dir.path()).unwrap();
        let names: Vec<_> = packed.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["fonts/0-Main_Font.ttf", "fonts/1-Extra.otf"]);
        assert_eq!(player.localization.fonts, names);
        assert_eq!(packed[0].1, font);
        player.localization.fonts = vec!["Assets/Fonts/Bad.ttf".into()];
        let failure = pack_fonts(&mut player, dir.path()).unwrap_err();
        assert!(
            failure.diagnostic.contains("Assets/Fonts/Bad.ttf"),
            "{failure:?}"
        );
        player.localization.fonts = vec!["Assets/Fonts/Gone.ttf".into()];
        let failure = pack_fonts(&mut player, dir.path()).unwrap_err();
        assert!(
            failure.diagnostic.contains("Assets/Fonts/Gone.ttf"),
            "{failure:?}"
        );
    }
}
