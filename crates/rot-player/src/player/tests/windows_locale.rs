use super::*;

#[test]
fn windows_display_languages_select_the_first_available_menu_or_default() {
    use rot_support::platform::locale::languages_from_windows;

    for (list, play) in [
        ("de-DE\0fr-CA\0en-US\0\0", "Jouer"),
        ("en-GB\0fr-FR\0\0", "Play"),
        ("de-DE\0\0", "プレイ"),
        ("fr-FR\0", "プレイ"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(localization_menu(temp.path())),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        app.set_string_table(localization_strings());
        let languages = languages_from_windows(&list.encode_utf16().collect::<Vec<_>>());
        app.set_localization(
            rot_scene::localization::LocalizationSettings {
                default_language: Some("ja".into()),
                ..Default::default()
            },
            languages.into(),
        );
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        assert_eq!(
            localization_texts(&runtime, &["play-text"]),
            [play],
            "{list:?}"
        );
    }
}
