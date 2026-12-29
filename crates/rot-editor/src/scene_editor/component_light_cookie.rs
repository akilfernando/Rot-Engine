//! A light's Cookie: the picture a Spot or Directional Light shines through.
use super::component_field;
use super::component_game_ui::texture_row;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetStore, TextureRole};
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::{LightCookie, LightKind, COOKIE_SIZE, MAX_COOKIES};
use std::collections::{BTreeMap, BTreeSet};

/// The Cookie picker, a sun's Cookie Size, and why it does not show.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    kind: &LightKind,
    cookie: &mut Option<LightCookie>,
    assets: Option<&AssetStore>,
    legacy_display: bool,
    past_limit: bool,
) -> bool {
    if !kind.takes_cookie() {
        return false;
    }
    let mut texture = cookie.as_ref().map(|cookie| cookie.texture.clone());
    if texture_row(
        ui,
        &mut texture,
        assets,
        false,
        (Text::LightCookie, Text::LightCookieTip),
    ) {
        *cookie = texture.map(|texture| LightCookie {
            size: cookie
                .as_ref()
                .map_or(LightCookie::new("").size, |cookie| cookie.size),
            texture,
        });
    }
    let Some(cookie) = cookie else {
        return false;
    };
    let mut submit = false;
    if kind.is_directional() {
        ui_kit::property_row_with_label(ui, Text::LightCookieSize.plain(), |ui, label| {
            let field = component_field::number(
                ui,
                &mut cookie.size,
                Text::LightCookieSize,
                0.05,
                COOKIE_SIZE.0..=COOKIE_SIZE.1,
            )
            .labelled_by(label)
            .on_hover_text(Text::LightCookieSizeTip.plain());
            submit = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        });
    }
    let ready = assets.is_none_or(|store| {
        store
            .texture(&cookie.texture)
            .is_some_and(|texture| texture.role == TextureRole::BaseColor)
    });
    if legacy_display {
        ui.weak(Text::LightCookieSurfaceHdrOnly.plain());
    } else if !ready {
        ui.weak(Text::LightCookieNotReady.plain());
    } else if past_limit {
        ui.weak(Text::LightCookiePastLimit.plain());
    }
    submit
}

/// Whether a light's cookie comes after the pictures a view draws, which
/// are the first different ones of the lit lights by component ID.
pub(in crate::scene_editor) fn past_limit(objects: &[ObjectNode], light: &str) -> bool {
    let cookies: BTreeMap<&str, &str> = objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Light {
                cookie: Some(cookie),
                ..
            } if component.enabled => Some((component.id.as_str(), cookie.texture.as_str())),
            _ => None,
        })
        .collect();
    let Some(own) = cookies.get(light) else {
        return false;
    };
    let mut seen = BTreeSet::new();
    for (id, texture) in &cookies {
        if texture == own {
            return seen.len() >= MAX_COOKIES;
        }
        debug_assert!(*id != light);
        seen.insert(*texture);
    }
    false
}

/// A light's cookie, when an AI app replaces the light without naming it:
/// kept, as its Affects Layers are.
pub(in crate::scene_editor) fn to_keep(
    object: &ObjectNode,
    fields: &serde_json::Value,
) -> Option<(String, LightCookie)> {
    if fields.get("cookie").is_some() || fields["type"] != "light" {
        return None;
    }
    let id = fields["id"].as_str()?;
    object.components.iter().find_map(|part| match &part.kind {
        Component::Light {
            cookie: Some(cookie),
            ..
        } if part.id == id => Some((id.to_owned(), cookie.clone())),
        _ => None,
    })
}

/// Put the cookie back, if the light's new kind takes one.
pub(in crate::scene_editor) fn keep(object: &mut ObjectNode, (id, kept): (String, LightCookie)) {
    for part in object.components.iter_mut().filter(|part| part.id == id) {
        if let Component::Light { kind, cookie, .. } = &mut part.kind {
            *cookie = kind.takes_cookie().then(|| kept.clone());
        }
    }
}

#[cfg(test)]
#[path = "component_light_cookie_tests.rs"]
mod tests;
