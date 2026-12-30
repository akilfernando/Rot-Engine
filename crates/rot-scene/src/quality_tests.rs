use super::*;

#[test]
fn render_scale_accepts_its_range_and_names_the_refusal() {
    assert_eq!(RenderScale::new(0.5).unwrap().get(), 0.5);
    assert!(RenderScale::new(1.0).unwrap().is_full());
    assert!(!RenderScale::new(0.75).unwrap().is_full());
    for refused in [0.49, 1.01, f64::NAN, f64::INFINITY, -1.0, 0.0] {
        assert_eq!(
            RenderScale::new(refused).unwrap_err(),
            "Render scale must be a number from 0.5 to 1"
        );
    }
    assert_eq!(
        serde_json::from_str::<RenderScale>("0.75").unwrap(),
        RenderScale::new(0.75).unwrap()
    );
    assert!(serde_json::from_str::<RenderScale>("2").is_err());
    assert_eq!(serde_json::to_string(&RenderScale::FULL).unwrap(), "1.0");
    assert_eq!(ResolvedQuality::default().render_scale, RenderScale::FULL);
}

#[test]
fn default_and_high_draw_as_before_levels() {
    let project = QualitySettings::default();
    let default = project.resolve(project.start());
    assert_eq!(default, ResolvedQuality::default());
    assert_eq!(default.anti_aliasing, None);
    assert_eq!(default.shadow_resolution, None);
    assert_eq!(default.lod_bias.get(), 1.0);
    // High is today's High: four samples, full scale, the largest Sun map
    // (no cap below what a light can ask for) and no LOD bias.
    let high = project.resolve(QualityChoice {
        level: PlayerQuality::High,
        render_scale: None,
    });
    assert_eq!(high.anti_aliasing, Some(4));
    assert!(high.render_scale.is_full());
    assert_eq!(high.shadow_resolution, Some(2048));
    assert_eq!(high.lod_bias.get(), 1.0);
    // Nor do Default and High lower a scene's Light Shafts.
    assert_eq!(default.light_shafts, None);
    assert_eq!(high.light_shafts, Some(crate::ShaftLimit::High));
    assert_eq!(default.screen_reflections, None);
    assert_eq!(high.screen_reflections, Some(crate::ReflectionLimit::High));
    // The samples each level asked for before levels could be edited.
    assert_eq!(PlayerQuality::Default.samples(), None);
    assert_eq!(PlayerQuality::Low.samples(), Some(1));
    assert_eq!(PlayerQuality::Medium.samples(), Some(2));
    assert_eq!(PlayerQuality::High.samples(), Some(4));
}

#[test]
fn a_level_switch_changes_each_of_its_values() {
    let project = QualitySettings::default();
    let at = |level| {
        project.resolve(QualityChoice {
            level,
            render_scale: None,
        })
    };
    let (low, medium, high) = (
        at(PlayerQuality::Low),
        at(PlayerQuality::Medium),
        at(PlayerQuality::High),
    );
    for (a, b) in [(low, medium), (medium, high), (low, high)] {
        assert_ne!(a.anti_aliasing, b.anti_aliasing);
        assert_ne!(a.render_scale, b.render_scale);
        assert_ne!(a.shadow_resolution, b.shadow_resolution);
        assert_ne!(a.lod_bias, b.lod_bias);
        assert_ne!(a.light_shafts, b.light_shafts);
        assert_ne!(a.screen_reflections, b.screen_reflections);
    }
    assert_eq!(
        (
            low.anti_aliasing,
            low.render_scale.get(),
            low.shadow_resolution
        ),
        (Some(1), 0.7, Some(512))
    );
    assert_eq!(low.lod_bias.get(), 0.5);
    // A render scale chosen after the level wins until the next level.
    let scaled = project.resolve(QualityChoice {
        level: PlayerQuality::High,
        render_scale: Some(RenderScale::new(0.6).unwrap()),
    });
    assert_eq!(scaled.render_scale.get(), 0.6);
    assert_eq!(scaled.anti_aliasing, Some(4));
}

#[test]
fn edited_levels_keep_only_their_edits_in_the_file() {
    let mut levels = QualityLevels::default();
    let mut low = levels.level(PlayerQuality::Low);
    low.render_scale = Some(RenderScale::new(0.5).unwrap());
    levels.set_edits(PlayerQuality::Low, low);
    assert_eq!(
        serde_json::to_value(levels).unwrap(),
        serde_json::json!({"low": {"render_scale": 0.5}})
    );
    assert_eq!(levels.level(PlayerQuality::Low).anti_aliasing, Some(1));
    // Putting the default back removes the edit.
    levels.set_edits(PlayerQuality::Low, PlayerQuality::Low.defaults());
    assert!(levels.is_default());
    let project = QualitySettings {
        start: PlayerQuality::Medium,
        render_scale: RenderScale::new(0.9).unwrap(),
        levels: serde_json::from_value(serde_json::json!({
            "medium": {"anti_aliasing": 4, "shadow_resolution": 256, "lod_bias": 2,
                "light_shafts": "off", "screen_reflections": "low"}
        }))
        .unwrap(),
    };
    let medium = project.resolve(project.start());
    assert_eq!(medium.anti_aliasing, Some(4));
    assert_eq!(medium.shadow_resolution, Some(256));
    assert_eq!(medium.lod_bias.get(), 2.0);
    assert_eq!(medium.light_shafts, Some(crate::ShaftLimit::Off));
    assert_eq!(medium.screen_reflections, Some(crate::ReflectionLimit::Low));
    assert_eq!(medium.render_scale.get(), 0.85, "Medium's own scale");
    for refused in [
        r#"{"low":{"anti_aliasing":3}}"#,
        r#"{"low":{"shadow_resolution":300}}"#,
        r#"{"low":{"lod_bias":0.1}}"#,
        r#"{"low":{"render_scale":0.2}}"#,
        r#"{"low":{"light_shafts":"ultra"}}"#,
        r#"{"low":{"screen_reflections":true}}"#,
        r#"{"low":{"render_scale":null}}"#,
        r#"{"ultra":{}}"#,
        r#"{"low":{"textures":1}}"#,
    ] {
        assert!(
            serde_json::from_str::<QualityLevels>(refused).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn level_names_parse_without_case() {
    assert_eq!(PlayerQuality::parse("low"), Some(PlayerQuality::Low));
    assert_eq!(PlayerQuality::parse("HIGH"), Some(PlayerQuality::High));
    assert_eq!(
        PlayerQuality::parse("Default"),
        Some(PlayerQuality::Default)
    );
    assert_eq!(PlayerQuality::parse("Ultra"), None);
    assert_eq!(PlayerQuality::parse(""), None);
}
