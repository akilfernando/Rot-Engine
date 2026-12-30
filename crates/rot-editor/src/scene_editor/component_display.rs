//! Native and guarded MCP authoring of a scene-wide display profile.

use super::ComponentWorkspace;
use crate::{
    editor_theme,
    scene_editor::{
        component_field,
        display_ui::{DisplayDraft, DisplayMode},
    },
    strings::Text,
    ui_kit,
};
use eframe::egui;
use rot_scene::post_effects::{MotionBlurQuality, MotionBlurSettings};
use rot_scene::{
    AntiAliasing, AutoExposureSettings, BackgroundColor, BloomSettings, ColorGradingSettings,
    DepthOfFieldSettings, DisplayProfile, Fog, FogMode, PostProcess, SceneError,
    ScreenReflectionSettings, Sky, SkyImage, SsaoSettings, Tonemapper,
};

use std::sync::Arc;

pub(super) const IDENTITY: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return rgb;
}
";

#[derive(Default)]
enum ShaderAction {
    #[default]
    None,
    Apply,
    Clear,
}

struct ShaderDraft {
    text: String,
    original: Option<Arc<str>>,
    pending: Option<(std::path::PathBuf, u64, Arc<str>)>,
    error: Option<String>,
}

impl ShaderDraft {
    fn new(original: Option<Arc<str>>) -> Self {
        Self {
            text: original.as_deref().unwrap_or(IDENTITY).to_owned(),
            original,
            pending: None,
            error: None,
        }
    }

    fn dirty(&self) -> bool {
        self.text != self.original.as_deref().unwrap_or(IDENTITY) || self.pending.is_some()
    }

    fn edit(&mut self, ui: &mut egui::Ui) -> ShaderAction {
        let mut action = ShaderAction::None;
        ui.collapsing(Text::ScreenColorShader.plain(), |ui| {
            let id = ui.make_persistent_id("scene_screen_color_source");
            let enter = ui.memory(|memory| memory.has_focus(id))
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
            let label = ui.label(Text::ScreenColorSource.plain()).id;
            let field = ui
                .add(
                    egui::TextEdit::multiline(&mut self.text)
                        .align(egui::Align2::LEFT_TOP)
                        .id(id)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(6),
                )
                .labelled_by(label);
            if field.changed() {
                self.pending = None;
                self.error = None;
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(self.pending.is_none(), |ui| {
                        ui_kit::button(ui, Text::ScreenColorApply.plain())
                            .on_hover_text(Text::ScreenColorApplyShortcut.plain())
                            .clicked()
                    })
                    .inner
                    || enter
                {
                    action = ShaderAction::Apply;
                }
                if ui
                    .add_enabled_ui(self.original.is_some() || self.dirty(), |ui| {
                        ui_kit::button(ui, Text::ScreenColorClear.plain()).clicked()
                    })
                    .inner
                {
                    action = ShaderAction::Clear;
                }
            });
            if self.pending.is_some() {
                ui.label(Text::ScreenColorPreparing.plain());
            }
            if let Some(error) = &self.error {
                let first_line = error.lines().next().unwrap_or(error);
                let summary = shader_diagnostic_location(error).map(|(line, column)| {
                    let detail = first_line
                        .split_once(": ")
                        .map_or(first_line, |(_, detail)| detail);
                    Text::ScreenColorDiagnostic
                        .plain()
                        .replace("{line}", &line.to_string())
                        .replace("{column}", &column.to_string())
                        .replace("{detail}", detail)
                });
                ui_kit::status_warning(ui, summary.as_deref().unwrap_or(first_line))
                    .on_hover_text(error);
            }
        });
        action
    }
}

pub(super) fn shader_diagnostic_location(message: &str) -> Option<(u32, u32)> {
    let location = message
        .strip_prefix("screen color shader at ")
        .or_else(|| message.split_once("wgsl:").map(|(_, location)| location))?;
    let mut fields = location.splitn(3, ':');
    let line = fields.next()?.parse().ok()?;
    let column = fields.next()?.lines().next()?.trim().parse().ok()?;
    Some((line, column))
}

fn exposure_id() -> egui::Id {
    egui::Id::unique("v23_scene_display_exposure")
}

struct BackgroundDraft {
    solid: bool,
    color: BackgroundColor,
    hex: String,
    invalid_hex: bool,
}

impl BackgroundDraft {
    fn new(value: Option<BackgroundColor>) -> Self {
        let color = value.unwrap_or_else(|| BackgroundColor::new([0.025, 0.035, 0.055]).unwrap());
        Self {
            solid: value.is_some(),
            color,
            hex: srgb_hex(color),
            invalid_hex: false,
        }
    }

    fn value(&self) -> Result<Option<BackgroundColor>, Text> {
        if self.solid && self.invalid_hex {
            return Err(Text::SceneBackgroundHexInvalid);
        }
        Ok(self.solid.then_some(self.color))
    }
}

struct SkyDraft {
    enabled: bool,
    /// The chosen panorama while the sky source is HDRI.
    image: Option<String>,
    rotation: f32,
    /// Imported `.hdr` textures: asset ID to file name.
    panoramas: std::collections::BTreeMap<String, String>,
    sky: Sky,
    intensity: String,
    invalid_intensity: bool,
}

impl SkyDraft {
    fn new(value: Option<Sky>, image: Option<&SkyImage>) -> Self {
        let sky = value.unwrap_or_else(Sky::daylight);
        Self {
            enabled: value.is_some(),
            image: image.map(|image| image.texture.clone()),
            rotation: image.map_or(0.0, |image| image.rotation_degrees),
            panoramas: Default::default(),
            sky,
            intensity: format!("{}", sky.intensity),
            invalid_intensity: false,
        }
    }

    fn set_preset(&mut self, preset: Sky) {
        self.sky = Sky {
            show_backdrop: self.sky.show_backdrop,
            ..preset
        };
        self.intensity = format!("{}", self.sky.intensity);
        self.invalid_intensity = false;
    }

    fn image_value(&self) -> Option<SkyImage> {
        let texture = self.image.clone().filter(|_| self.enabled)?;
        Some(SkyImage {
            texture,
            rotation_degrees: SkyImage::wrap_degrees(self.rotation),
        })
    }

    fn value(&self) -> Result<Option<Sky>, Text> {
        if !self.enabled {
            return Ok(None);
        }
        if self.invalid_intensity {
            return Err(Text::SceneSkyIntensityInvalid);
        }
        let intensity = self
            .intensity
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && (0.0..=8.0).contains(v))
            .ok_or(Text::SceneSkyIntensityInvalid)?;
        Ok(Some(Sky {
            intensity,
            ..self.sky
        }))
    }
}

struct FogDraft {
    enabled: bool,
    fog: Fog,
    density: String,
    start: String,
    end: String,
    height: String,
    height_falloff: String,
    max_opacity: String,
    sky_affect: String,
}

impl FogDraft {
    fn new(value: Option<Fog>) -> Self {
        let fog = value.unwrap_or_else(Fog::mist);
        Self {
            enabled: value.is_some(),
            fog,
            density: format!("{}", fog.density),
            start: format!("{}", fog.start),
            end: format!("{}", fog.end),
            height: format!("{}", fog.height),
            height_falloff: format!("{}", fog.height_falloff),
            max_opacity: format!("{}", fog.max_opacity),
            sky_affect: format!("{}", fog.sky_affect),
        }
    }

    fn set_preset(&mut self, preset: Fog) {
        self.fog = Fog {
            light_shafts: self.fog.light_shafts,
            ..preset
        };
        self.density = format!("{}", preset.density);
        self.start = format!("{}", preset.start);
        self.end = format!("{}", preset.end);
        self.height = format!("{}", preset.height);
        self.height_falloff = format!("{}", preset.height_falloff);
        self.max_opacity = format!("{}", preset.max_opacity);
        self.sky_affect = format!("{}", preset.sky_affect);
    }

    fn value(&self) -> Result<Option<Fog>, Text> {
        if !self.enabled {
            return Ok(None);
        }
        let parse = |raw: &str| raw.trim().parse::<f32>().map_err(|_| Text::SceneFogInvalid);
        let candidate = Fog {
            mode: self.fog.mode,
            color: self.fog.color,
            density: parse(&self.density)?,
            start: parse(&self.start)?,
            end: parse(&self.end)?,
            height: parse(&self.height)?,
            height_falloff: parse(&self.height_falloff)?,
            max_opacity: parse(&self.max_opacity)?,
            sky_affect: parse(&self.sky_affect)?,
            light_shafts: self.fog.light_shafts,
        };
        candidate
            .validate()
            .map(|()| Some(candidate))
            .map_err(|_| Text::SceneFogInvalid)
    }
}

fn edit_fog_field(ui: &mut egui::Ui, text: Text, buf: &mut String) {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        let before = buf.clone();
        let width = ui.available_width();
        let _field =
            component_field::text(ui, buf, |field| field.char_limit(16).desired_width(width))
                .labelled_by(label);
        #[cfg(test)]
        component_field::remember_test_field(ui, text, _field.id);
        if *buf != before {
            component_field::note(ui, text);
        }
    });
}

fn edit_fog(ui: &mut egui::Ui, draft: &mut FogDraft) {
    let selected = if !draft.enabled {
        Text::SceneFogNone
    } else {
        match draft.fog.mode {
            FogMode::Linear => Text::SceneFogLinear,
            FogMode::Exponential => Text::SceneFogExponential,
            FogMode::ExponentialSquared => Text::SceneFogExponentialSquared,
        }
    };
    ui_kit::property_row_with_label(ui, Text::SceneFog.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("fog_mode")
            .selected_text(selected.plain())
            .show_ui(ui, |ui| {
                for (choice, text) in [
                    (None, Text::SceneFogNone),
                    (Some(FogMode::Linear), Text::SceneFogLinear),
                    (Some(FogMode::Exponential), Text::SceneFogExponential),
                    (
                        Some(FogMode::ExponentialSquared),
                        Text::SceneFogExponentialSquared,
                    ),
                ] {
                    let is_current = match choice {
                        None => !draft.enabled,
                        Some(mode) => draft.enabled && draft.fog.mode == mode,
                    };
                    if ui.selectable_label(is_current, text.plain()).clicked() {
                        match choice {
                            None => draft.enabled = false,
                            Some(mode) => {
                                draft.enabled = true;
                                draft.fog.mode = mode;
                            }
                        }
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if !draft.enabled {
        return;
    }
    ui_kit::property_row_with_label(ui, Text::SceneFogPreset.plain(), |ui, _| {
        ui.horizontal(|ui| {
            if ui.button(Text::SceneFogMist.plain()).clicked() {
                draft.set_preset(Fog::mist());
                component_field::note(ui, Text::SceneFogPreset);
            }
            if ui.button(Text::SceneFogGroundHaze.plain()).clicked() {
                draft.set_preset(Fog::ground_haze());
                component_field::note(ui, Text::SceneFogPreset);
            }
            if ui.button(Text::SceneFogLinear.plain()).clicked() {
                draft.set_preset(Fog::linear_distance());
                component_field::note(ui, Text::SceneFogPreset);
            }
        });
    });
    ui_kit::property_row_with_label(ui, Text::SceneFogColor.plain(), |ui, label| {
        let mut color = draft.fog.color;
        if ui
            .color_edit_button_rgb(&mut color)
            .labelled_by(label)
            .changed()
        {
            draft.fog.color = color;
            component_field::note(ui, Text::SceneFogColor);
        }
    });
    if draft.fog.mode == FogMode::Linear {
        edit_fog_field(ui, Text::SceneFogStart, &mut draft.start);
        edit_fog_field(ui, Text::SceneFogEnd, &mut draft.end);
    } else {
        edit_fog_field(ui, Text::SceneFogDensity, &mut draft.density);
        edit_fog_field(ui, Text::SceneFogHeight, &mut draft.height);
        edit_fog_field(ui, Text::SceneFogHeightFalloff, &mut draft.height_falloff);
    }
    edit_fog_field(ui, Text::SceneFogMaxOpacity, &mut draft.max_opacity);
    edit_fog_field(ui, Text::SceneFogSkyAffect, &mut draft.sky_affect);
    super::component_light_shafts::edit_fog_shafts(ui, &mut draft.fog.light_shafts);
}

struct PostProcessDraft {
    enabled: bool,
    anti_aliasing: AntiAliasing,
    tonemapper: Tonemapper,
    ssao_enabled: bool,
    ssao_radius: String,
    ssao_intensity: String,
    ssao_bias: String,
    bloom_enabled: bool,
    bloom_threshold: String,
    bloom_soft_knee: String,
    bloom_intensity: String,
    saturation: String,
    contrast: String,
    temperature: String,
    tint: String,
    vignette: String,
    dof_enabled: bool,
    focus_distance: String,
    focus_range: String,
    blur: String,
    exposure_enabled: bool,
    min_stops: String,
    max_stops: String,
    adapt_speed: String,
    lookup_texture: Option<String>,
    /// Imported lookup table strips by ID, with their file names.
    lookup_tables: std::collections::BTreeMap<String, String>,
    lookup_strength: String,
    grain_strength: String,
    grain_size: String,
    aberration: String,
    motion_strength: String,
    motion_quality: MotionBlurQuality,
    reflections: ScreenReflectionSettings,
}

impl PostProcessDraft {
    fn new(value: Option<PostProcess>) -> Self {
        let enabled = value.is_some();
        let p = value.unwrap_or_default();
        Self {
            enabled,
            anti_aliasing: p.anti_aliasing,
            tonemapper: p.grading.tonemapper,
            ssao_enabled: p.ssao.enabled,
            ssao_radius: format!("{}", p.ssao.radius),
            ssao_intensity: format!("{}", p.ssao.intensity),
            ssao_bias: format!("{}", p.ssao.bias),
            bloom_enabled: p.bloom.enabled,
            bloom_threshold: format!("{}", p.bloom.threshold),
            bloom_soft_knee: format!("{}", p.bloom.soft_knee),
            bloom_intensity: format!("{}", p.bloom.intensity),
            saturation: format!("{}", p.grading.saturation),
            contrast: format!("{}", p.grading.contrast),
            temperature: format!("{}", p.grading.temperature),
            tint: format!("{}", p.grading.tint),
            vignette: format!("{}", p.grading.vignette),
            dof_enabled: p.depth_of_field.enabled,
            focus_distance: format!("{}", p.depth_of_field.focus_distance),
            focus_range: format!("{}", p.depth_of_field.focus_range),
            blur: format!("{}", p.depth_of_field.blur),
            exposure_enabled: p.auto_exposure.enabled,
            min_stops: format!("{}", p.auto_exposure.min_stops),
            max_stops: format!("{}", p.auto_exposure.max_stops),
            adapt_speed: format!("{}", p.auto_exposure.speed),
            lookup_texture: p.color_lookup.texture.clone(),
            lookup_tables: Default::default(),
            lookup_strength: format!("{}", p.color_lookup.strength),
            grain_strength: format!("{}", p.film_grain.strength),
            grain_size: format!("{}", p.film_grain.size),
            aberration: format!("{}", p.chromatic_aberration.strength),
            motion_strength: format!("{}", p.motion_blur.strength),
            motion_quality: p.motion_blur.quality,
            reflections: p.screen_reflections,
        }
    }

    fn set_preset(&mut self, p: PostProcess) {
        self.enabled = true;
        self.anti_aliasing = p.anti_aliasing;
        self.tonemapper = p.grading.tonemapper;
        self.ssao_enabled = p.ssao.enabled;
        self.ssao_radius = format!("{}", p.ssao.radius);
        self.ssao_intensity = format!("{}", p.ssao.intensity);
        self.ssao_bias = format!("{}", p.ssao.bias);
        self.bloom_enabled = p.bloom.enabled;
        self.bloom_threshold = format!("{}", p.bloom.threshold);
        self.bloom_soft_knee = format!("{}", p.bloom.soft_knee);
        self.bloom_intensity = format!("{}", p.bloom.intensity);
        self.saturation = format!("{}", p.grading.saturation);
        self.contrast = format!("{}", p.grading.contrast);
        self.temperature = format!("{}", p.grading.temperature);
        self.tint = format!("{}", p.grading.tint);
        self.vignette = format!("{}", p.grading.vignette);
    }

    fn value(&self) -> Result<Option<PostProcess>, Text> {
        if !self.enabled {
            return Ok(None);
        }
        let parse = |raw: &str| {
            raw.trim()
                .parse::<f32>()
                .map_err(|_| Text::ScenePostInvalid)
        };
        let candidate = PostProcess {
            ssao: SsaoSettings {
                enabled: self.ssao_enabled,
                radius: parse(&self.ssao_radius)?,
                intensity: parse(&self.ssao_intensity)?,
                bias: parse(&self.ssao_bias)?,
            },
            bloom: BloomSettings {
                enabled: self.bloom_enabled,
                threshold: parse(&self.bloom_threshold)?,
                soft_knee: parse(&self.bloom_soft_knee)?,
                intensity: parse(&self.bloom_intensity)?,
            },
            grading: ColorGradingSettings {
                tonemapper: self.tonemapper,
                saturation: parse(&self.saturation)?,
                contrast: parse(&self.contrast)?,
                temperature: parse(&self.temperature)?,
                tint: parse(&self.tint)?,
                vignette: parse(&self.vignette)?,
            },
            anti_aliasing: self.anti_aliasing,
            depth_of_field: DepthOfFieldSettings {
                enabled: self.dof_enabled,
                focus_distance: parse(&self.focus_distance)?,
                focus_range: parse(&self.focus_range)?,
                blur: parse(&self.blur)?,
            },
            auto_exposure: AutoExposureSettings {
                enabled: self.exposure_enabled,
                min_stops: parse(&self.min_stops)?,
                max_stops: parse(&self.max_stops)?,
                speed: parse(&self.adapt_speed)?,
            },
            color_lookup: rot_scene::post_effects::ColorLookupSettings {
                texture: self.lookup_texture.clone(),
                strength: parse(&self.lookup_strength)?,
            },
            film_grain: rot_scene::post_effects::FilmGrainSettings {
                strength: parse(&self.grain_strength)?,
                size: parse(&self.grain_size)?,
            },
            chromatic_aberration: rot_scene::post_effects::ChromaticAberrationSettings {
                strength: parse(&self.aberration)?,
            },
            motion_blur: MotionBlurSettings {
                strength: parse(&self.motion_strength)?,
                quality: self.motion_quality,
            },
            screen_reflections: self.reflections,
        };
        candidate
            .validate()
            .map(|()| Some(candidate))
            .map_err(|_| Text::ScenePostInvalid)
    }
}

fn edit_post_process(ui: &mut egui::Ui, draft: &mut PostProcessDraft) {
    ui_kit::property_row_with_label(ui, Text::ScenePost.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("post_mode")
            .selected_text(
                if draft.enabled {
                    Text::ScenePostCustom
                } else {
                    Text::ScenePostDefault
                }
                .plain(),
            )
            .show_ui(ui, |ui| {
                for (enabled, text) in [
                    (false, Text::ScenePostDefault),
                    (true, Text::ScenePostCustom),
                ] {
                    if ui
                        .selectable_value(&mut draft.enabled, enabled, text.plain())
                        .clicked()
                    {
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if !draft.enabled {
        return;
    }
    ui_kit::property_row_with_label(ui, Text::ScenePostPreset.plain(), |ui, _| {
        ui.horizontal(|ui| {
            if ui.button(Text::ScenePostCinematic.plain()).clicked() {
                draft.set_preset(PostProcess::cinematic());
                component_field::note(ui, Text::ScenePostPreset);
            }
            if ui
                .button(Text::ScenePostPerformance.plain())
                .on_hover_text(Text::ScenePostPerformanceHint.plain())
                .clicked()
            {
                draft.anti_aliasing = AntiAliasing::Fxaa;
                component_field::note(ui, Text::ScenePostAntiAliasing);
            }
        });
    });
    let aa_label = |aa| match aa {
        AntiAliasing::Msaa4x => Text::ScenePostAaMsaa4x,
        AntiAliasing::Msaa2x => Text::ScenePostAaMsaa2x,
        AntiAliasing::Fxaa => Text::ScenePostAaFxaa,
        AntiAliasing::Taa => Text::ScenePostAaTaa,
        AntiAliasing::Off => Text::ScenePostAaOff,
    };
    ui_kit::property_row_with_label(ui, Text::ScenePostAntiAliasing.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("post_aa")
            .selected_text(aa_label(draft.anti_aliasing).plain())
            .show_ui(ui, |ui| {
                for aa in [
                    AntiAliasing::Msaa4x,
                    AntiAliasing::Msaa2x,
                    AntiAliasing::Fxaa,
                    AntiAliasing::Taa,
                    AntiAliasing::Off,
                ] {
                    if ui
                        .selectable_value(&mut draft.anti_aliasing, aa, aa_label(aa).plain())
                        .clicked()
                    {
                        component_field::note(ui, Text::ScenePostAntiAliasing);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    let tm_label = |tm| match tm {
        Tonemapper::PbrNeutral => Text::ScenePostTmPbrNeutral,
        Tonemapper::AcesFitted => Text::ScenePostTmAces,
        Tonemapper::Reinhard => Text::ScenePostTmReinhard,
        Tonemapper::None => Text::ScenePostTmNone,
    };
    ui_kit::property_row_with_label(ui, Text::ScenePostTonemapper.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("post_tm")
            .selected_text(tm_label(draft.tonemapper).plain())
            .show_ui(ui, |ui| {
                for tm in [
                    Tonemapper::PbrNeutral,
                    Tonemapper::AcesFitted,
                    Tonemapper::Reinhard,
                    Tonemapper::None,
                ] {
                    if ui
                        .selectable_value(&mut draft.tonemapper, tm, tm_label(tm).plain())
                        .clicked()
                    {
                        component_field::note(ui, Text::ScenePostTonemapper);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if ui
        .checkbox(&mut draft.ssao_enabled, Text::ScenePostSsao.plain())
        .changed()
    {
        component_field::note(ui, Text::ScenePostSsao);
    }
    if draft.ssao_enabled {
        edit_fog_field(ui, Text::ScenePostRadius, &mut draft.ssao_radius);
        edit_fog_field(ui, Text::ScenePostIntensity, &mut draft.ssao_intensity);
        edit_fog_field(ui, Text::ScenePostBias, &mut draft.ssao_bias);
    }
    super::component_reflections::edit(ui, &mut draft.reflections);
    if ui
        .checkbox(&mut draft.bloom_enabled, Text::ScenePostBloom.plain())
        .changed()
    {
        component_field::note(ui, Text::ScenePostBloom);
    }
    if draft.bloom_enabled {
        edit_fog_field(ui, Text::ScenePostThreshold, &mut draft.bloom_threshold);
        edit_fog_field(ui, Text::ScenePostSoftKnee, &mut draft.bloom_soft_knee);
        edit_fog_field(ui, Text::ScenePostIntensity, &mut draft.bloom_intensity);
    }
    if ui
        .checkbox(&mut draft.dof_enabled, Text::ScenePostDepthOfField.plain())
        .changed()
    {
        component_field::note(ui, Text::ScenePostDepthOfField);
    }
    if draft.dof_enabled {
        edit_fog_field(ui, Text::ScenePostFocusDistance, &mut draft.focus_distance);
        edit_fog_field(ui, Text::ScenePostFocusRange, &mut draft.focus_range);
        edit_fog_field(ui, Text::ScenePostBlur, &mut draft.blur);
    }
    if ui
        .checkbox(
            &mut draft.exposure_enabled,
            Text::ScenePostAutoExposure.plain(),
        )
        .changed()
    {
        component_field::note(ui, Text::ScenePostAutoExposure);
    }
    if draft.exposure_enabled {
        edit_fog_field(ui, Text::ScenePostMinStops, &mut draft.min_stops);
        edit_fog_field(ui, Text::ScenePostMaxStops, &mut draft.max_stops);
        edit_fog_field(ui, Text::ScenePostAdaptSpeed, &mut draft.adapt_speed);
    }
    edit_fog_field(ui, Text::ScenePostSaturation, &mut draft.saturation);
    edit_fog_field(ui, Text::ScenePostContrast, &mut draft.contrast);
    edit_fog_field(ui, Text::ScenePostTemperature, &mut draft.temperature);
    edit_fog_field(ui, Text::ScenePostTint, &mut draft.tint);
    edit_fog_field(ui, Text::ScenePostVignette, &mut draft.vignette);
    edit_post_effects(ui, draft);
}

/// A post-processing number field with a hint on hover.
fn edit_hinted_field(ui: &mut egui::Ui, text: Text, hint: Text, buf: &mut String) {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        let before = buf.clone();
        let width = ui.available_width();
        let _field =
            component_field::text(ui, buf, |field| field.char_limit(16).desired_width(width))
                .labelled_by(label)
                .on_hover_text(hint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, text, _field.id);
        if *buf != before {
            component_field::note(ui, text);
        }
    });
}

/// The lookup table, film grain and chromatic aberration, after grading.
fn edit_post_effects(ui: &mut egui::Ui, draft: &mut PostProcessDraft) {
    ui_kit::property_row_with_label(ui, Text::ScenePostLookup.plain(), |ui, label| {
        let shown = match &draft.lookup_texture {
            None => Text::ScenePostLookupNone.plain().to_owned(),
            Some(id) => draft.lookup_tables.get(id).unwrap_or(id).clone(),
        };
        egui::ComboBox::from_id_salt("post_lookup")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        draft.lookup_texture.is_none(),
                        Text::ScenePostLookupNone.plain(),
                    )
                    .clicked()
                {
                    draft.lookup_texture = None;
                    component_field::note(ui, Text::ScenePostLookup);
                    ui.close();
                }
                for (id, name) in &draft.lookup_tables {
                    let chosen = draft.lookup_texture.as_deref() == Some(id.as_str());
                    if ui.selectable_label(chosen, name).clicked() {
                        draft.lookup_texture = Some(id.clone());
                        component_field::note(ui, Text::ScenePostLookup);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::ScenePostLookupHint.plain());
    });
    if draft.lookup_texture.is_some() {
        edit_hinted_field(
            ui,
            Text::ScenePostLookupStrength,
            Text::ScenePostLookupStrengthHint,
            &mut draft.lookup_strength,
        );
    }
    edit_hinted_field(
        ui,
        Text::ScenePostGrain,
        Text::ScenePostGrainHint,
        &mut draft.grain_strength,
    );
    edit_hinted_field(
        ui,
        Text::ScenePostGrainSize,
        Text::ScenePostGrainSizeHint,
        &mut draft.grain_size,
    );
    edit_hinted_field(
        ui,
        Text::ScenePostAberration,
        Text::ScenePostAberrationHint,
        &mut draft.aberration,
    );
    edit_hinted_field(
        ui,
        Text::ScenePostMotionBlur,
        Text::ScenePostMotionBlurHint,
        &mut draft.motion_strength,
    );
    if draft
        .motion_strength
        .trim()
        .parse::<f32>()
        .is_ok_and(|strength| strength > 0.0)
    {
        edit_motion_quality(ui, &mut draft.motion_quality);
    }
}

fn edit_motion_quality(ui: &mut egui::Ui, quality: &mut MotionBlurQuality) {
    let label = |quality| match quality {
        MotionBlurQuality::Low => Text::PlayerQualityLow,
        MotionBlurQuality::Medium => Text::PlayerQualityMedium,
        MotionBlurQuality::High => Text::PlayerQualityHigh,
    };
    ui_kit::property_row_with_label(ui, Text::ScenePostMotionQuality.plain(), |ui, id| {
        let _combo = egui::ComboBox::from_id_salt("post_motion_quality")
            .selected_text(label(*quality).plain())
            .show_ui(ui, |ui| {
                for choice in [
                    MotionBlurQuality::Low,
                    MotionBlurQuality::Medium,
                    MotionBlurQuality::High,
                ] {
                    if ui
                        .selectable_value(quality, choice, label(choice).plain())
                        .clicked()
                    {
                        component_field::note(ui, Text::ScenePostMotionQuality);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(id)
            .on_hover_text(Text::ScenePostMotionQualityHint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::ScenePostMotionQuality, _combo.id);
    });
}

fn srgb_hex(color: BackgroundColor) -> String {
    let [r, g, b] = color.linear();
    let [r, g, b, _] = egui::Rgba::from_rgb(r, g, b).to_srgba_unmultiplied();
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn from_srgb_hex(value: &str) -> Option<BackgroundColor> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = rgb.to_be_bytes();
    let rgba = egui::Rgba::from(egui::Color32::from_rgb(r, g, b));
    BackgroundColor::new([rgba[0], rgba[1], rgba[2]].map(f64::from)).ok()
}

fn edit_background(ui: &mut egui::Ui, draft: &mut BackgroundDraft) {
    ui_kit::property_row_with_label(ui, Text::SceneBackground.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("background")
            .selected_text(
                if draft.solid {
                    Text::SceneBackgroundSolid
                } else {
                    Text::SceneBackgroundDefault
                }
                .plain(),
            )
            .show_ui(ui, |ui| {
                for (solid, text) in [
                    (false, Text::SceneBackgroundDefault),
                    (true, Text::SceneBackgroundSolid),
                ] {
                    if ui
                        .selectable_value(&mut draft.solid, solid, text.plain())
                        .clicked()
                    {
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if !draft.solid {
        return;
    }
    ui_kit::property_row_with_label(ui, Text::Color.plain(), |ui, label| {
        let mut rgb = draft.color.linear();
        if ui
            .color_edit_button_rgb(&mut rgb)
            .labelled_by(label)
            .changed()
        {
            if let Ok(color) = BackgroundColor::new(rgb.map(f64::from)) {
                draft.color = color;
                draft.hex = srgb_hex(color);
                draft.invalid_hex = false;
                component_field::note(ui, Text::Color);
            }
        }
    });
    ui_kit::property_row_with_label(ui, Text::SceneBackgroundHex.plain(), |ui, label| {
        let before = draft.hex.clone();
        let width = ui.available_width();
        component_field::text(ui, &mut draft.hex, |field| {
            field
                .char_limit(16)
                .desired_width(width)
                .hint_text("#RRGGBB")
        })
        .labelled_by(label);
        if before != draft.hex {
            component_field::note(ui, Text::SceneBackgroundHex);
            let parsed = from_srgb_hex(&draft.hex);
            draft.invalid_hex = parsed.is_none();
            if let Some(parsed) = parsed {
                draft.color = parsed;
            }
        }
    });
}

fn edit_sky(ui: &mut egui::Ui, draft: &mut SkyDraft) {
    ui_kit::property_row_with_label(ui, Text::SceneSky.plain(), |ui, label| {
        let mode = match (draft.enabled, &draft.image) {
            (false, _) => Text::SceneSkyNone,
            (true, None) => Text::SceneSkyProcedural,
            (true, Some(_)) => Text::SceneSkyHdri,
        };
        egui::ComboBox::from_id_salt("sky_mode")
            .selected_text(mode.plain())
            .show_ui(ui, |ui| {
                for text in [Text::SceneSkyNone, Text::SceneSkyProcedural] {
                    if ui.selectable_label(mode == text, text.plain()).clicked() {
                        draft.enabled = text == Text::SceneSkyProcedural;
                        draft.image = None;
                        component_field::note(ui, Text::SceneSky);
                        ui.close();
                    }
                }
                let first = draft.panoramas.keys().next().cloned();
                let hdri = ui
                    .add_enabled(
                        first.is_some(),
                        egui::Button::selectable(
                            mode == Text::SceneSkyHdri,
                            Text::SceneSkyHdri.plain(),
                        ),
                    )
                    .on_disabled_hover_text(Text::SceneSkyHdriUnavailable.plain());
                if hdri.clicked() {
                    draft.enabled = true;
                    if draft.image.is_none() {
                        draft.image = first;
                    }
                    component_field::note(ui, Text::SceneSky);
                    ui.close();
                }
            })
            .response
            .labelled_by(label);
    });
    if !draft.enabled {
        return;
    }
    if draft.image.is_some() {
        ui_kit::property_row_with_label(ui, Text::SceneSkyPanorama.plain(), |ui, label| {
            let current = draft.image.clone().unwrap_or_default();
            let shown = draft.panoramas.get(&current).unwrap_or(&current).clone();
            egui::ComboBox::from_id_salt("sky_panorama")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (id, name) in &draft.panoramas {
                        if ui.selectable_label(*id == current, name).clicked() {
                            draft.image = Some(id.clone());
                            component_field::note(ui, Text::SceneSkyPanorama);
                            ui.close();
                        }
                    }
                })
                .response
                .labelled_by(label);
        });
        ui_kit::property_row_with_label(ui, Text::SceneSkyRotation.plain(), |ui, label| {
            component_field::number(
                ui,
                &mut draft.rotation,
                Text::SceneSkyRotation,
                1.0,
                0.0..=360.0,
            )
            .labelled_by(label);
        });
        edit_sky_strength(ui, draft);
        return;
    }
    ui_kit::property_row_with_label(ui, Text::SceneSkyPreset.plain(), |ui, _| {
        ui.horizontal(|ui| {
            if ui.button(Text::SceneSkyDaylight.plain()).clicked() {
                draft.set_preset(Sky::daylight());
                component_field::note(ui, Text::SceneSkyPreset);
            }
            if ui.button(Text::SceneSkyStudio.plain()).clicked() {
                draft.set_preset(Sky::studio());
                component_field::note(ui, Text::SceneSkyPreset);
            }
            if ui.button(Text::SceneSkySunset.plain()).clicked() {
                draft.set_preset(Sky::sunset());
                component_field::note(ui, Text::SceneSkyPreset);
            }
        });
    });
    for (text, rgb) in [
        (Text::SceneSkyZenith, &mut draft.sky.zenith),
        (Text::SceneSkyHorizon, &mut draft.sky.horizon),
        (Text::SceneSkyGround, &mut draft.sky.ground),
    ] {
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            let mut color = *rgb;
            if ui
                .color_edit_button_rgb(&mut color)
                .labelled_by(label)
                .changed()
            {
                *rgb = color;
                component_field::note(ui, text);
            }
        });
    }
    edit_sky_strength(ui, draft);
}

/// Intensity and backdrop, shared by the procedural and HDRI skies.
fn edit_sky_strength(ui: &mut egui::Ui, draft: &mut SkyDraft) {
    ui_kit::property_row_with_label(ui, Text::SceneSkyIntensity.plain(), |ui, label| {
        let before = draft.intensity.clone();
        let width = ui.available_width();
        component_field::text(ui, &mut draft.intensity, |field| {
            field.char_limit(16).desired_width(width)
        })
        .labelled_by(label);
        if before != draft.intensity {
            component_field::note(ui, Text::SceneSkyIntensity);
            draft.invalid_intensity = draft
                .intensity
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && (0.0..=8.0).contains(v))
                .is_none();
        }
    });
    if ui
        .checkbox(&mut draft.sky.show_backdrop, Text::SceneSkyBackdrop.plain())
        .changed()
    {
        component_field::note(ui, Text::SceneSkyBackdrop);
    }
}

pub(super) struct Draft {
    value: DisplayDraft,
    background: BackgroundDraft,
    sky: SkyDraft,
    fog: FogDraft,
    post_process: PostProcessDraft,
    shader: ShaderDraft,
    shadows: crate::scene_editor::component_shadows::ShadowDistanceDraft,
    wind: super::component_wind::WindDraft,
    opened_frame: Option<u64>,
    error: Option<String>,
}

impl ComponentWorkspace {
    pub(super) fn begin_display(&mut self) {
        if self.prefab_stage.is_some() || self.authored_edit_pending() {
            return;
        }
        self.display_draft = Some(self.display_values());
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
    }

    fn display_values(&self) -> Draft {
        Draft {
            value: DisplayDraft::from_profile(
                self.session.revision(),
                self.session.scene().display,
            ),
            background: BackgroundDraft::new(self.session.scene().background),
            sky: SkyDraft {
                panoramas: self.panoramas(),
                ..SkyDraft::new(
                    self.session.scene().sky,
                    self.session.scene().sky_image.as_ref(),
                )
            },
            fog: FogDraft::new(self.session.scene().fog),
            post_process: PostProcessDraft {
                lookup_tables: self.lookup_tables(),
                ..PostProcessDraft::new(self.session.scene().post_process.clone())
            },
            shader: ShaderDraft::new(self.session.scene().screen_color.clone()),
            shadows: crate::scene_editor::component_shadows::ShadowDistanceDraft::new(
                self.session.scene().shadow_distance,
            ),
            wind: super::component_wind::WindDraft::new(self.session.scene().wind),
            opened_frame: None,
            error: None,
        }
    }

    /// Say once in the Console when the HDRI sky's texture is not loaded.
    /// The renderer shows the sky colors meanwhile.
    pub(super) fn warn_missing_sky_panorama(&mut self) {
        let scene = self.session.scene();
        let missing = scene
            .sky
            .and(scene.sky_image.as_ref())
            .filter(|_| self.assets.is_some())
            .filter(|image| !self.textures.contains_key(&image.texture))
            .map(|image| (image.texture.clone(), self.textures.len()));
        if missing == self.sky_panorama_warned {
            return;
        }
        if let Some((texture, _)) = &missing {
            self.console.push(
                crate::console::Level::Warning,
                Text::SceneSky.plain(),
                format!(
                    "{} {texture} {}",
                    Text::SceneSkyPanorama.plain(),
                    Text::SceneSkyPanoramaMissing.plain()
                ),
            );
        }
        self.sky_panorama_warned = missing;
    }

    /// Imported `.hdr` textures that can serve as an HDRI sky.
    fn panoramas(&self) -> std::collections::BTreeMap<String, String> {
        let Some(assets) = &self.assets else {
            return Default::default();
        };
        assets
            .infos()
            .filter(|info| {
                rot_assets::TextureSourceFormat::from_path(std::path::Path::new(&info.source))
                    == Some(rot_assets::TextureSourceFormat::Hdr)
                    && assets.texture(&info.id).is_some()
            })
            .map(|info| {
                let name = info.source.rsplit('/').next().unwrap_or(&info.source);
                (info.id.clone(), name.to_owned())
            })
            .collect()
    }

    fn is_panorama(&self, id: &str) -> bool {
        self.panoramas().contains_key(id)
    }

    /// Imported textures that can grade the image: Linear data strips.
    fn lookup_tables(&self) -> std::collections::BTreeMap<String, String> {
        let Some(assets) = &self.assets else {
            return Default::default();
        };
        assets
            .infos()
            .filter(|info| {
                rot_render::lookup_table(self.textures.get(&info.id).map(AsRef::as_ref)).is_ok()
            })
            .map(|info| {
                let name = info.source.rsplit('/').next().unwrap_or(&info.source);
                (info.id.clone(), name.to_owned())
            })
            .collect()
    }

    /// Why the scene's lookup table cannot grade the image, if it cannot.
    fn lookup_problem(&self) -> Option<(String, String)> {
        let scene = self.session.scene();
        let id = scene.post_process.as_ref()?.color_lookup.active_texture()?;
        rot_render::lookup_table(self.textures.get(id).map(AsRef::as_ref))
            .err()
            .map(|problem| (id.to_owned(), problem.to_string()))
    }

    /// Say once in the Console when the lookup table cannot be used. The
    /// image is drawn ungraded meanwhile.
    pub(super) fn warn_unusable_lookup_table(&mut self) {
        let unusable = self
            .lookup_problem()
            .filter(|_| self.assets.is_some())
            .map(|(id, problem)| (id, problem, self.textures.len()));
        if unusable == self.lookup_table_warned {
            return;
        }
        if let Some((texture, problem, _)) = &unusable {
            self.console.push(
                crate::console::Level::Warning,
                Text::ScenePost.plain(),
                Text::ScenePostLookupUnusable
                    .plain()
                    .replace("{texture}", texture)
                    .replace("{problem}", problem),
            );
        }
        self.lookup_table_warned = unusable;
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_display(
        &mut self,
        revision: u64,
        display: DisplayProfile,
        background: Option<BackgroundColor>,
        sky: Option<Sky>,
        fog: Option<Fog>,
        post_process: Option<PostProcess>,
        shader: Option<Arc<str>>,
        sky_image: Option<SkyImage>,
    ) -> Result<u64, SceneError> {
        let next = self.session.set_display(
            revision,
            display,
            background,
            sky,
            fog,
            post_process.clone(),
            shader.clone(),
            sky_image.clone(),
        )?;
        if revision != next {
            if let Ok(preview) = &mut self.preview {
                preview.set_display(
                    display,
                    background,
                    sky,
                    fog,
                    post_process,
                    shader,
                    sky_image,
                );
            }
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
            self.observe_runtime();
        }
        Ok(next)
    }

    fn commit_shadow_distance(
        &mut self,
        revision: u64,
        shadow_distance: Option<f32>,
    ) -> Result<u64, SceneError> {
        let next = self
            .session
            .set_shadow_distance(revision, shadow_distance)?;
        if revision != next {
            if let Ok(preview) = &mut self.preview {
                preview.set_shadow_distance(shadow_distance);
            }
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
            self.observe_runtime();
            self.session
                .label_edit(revision, Text::ShadowDistance.plain());
        }
        Ok(next)
    }

    fn commit_shader(
        &mut self,
        revision: u64,
        source: Option<Arc<str>>,
    ) -> Result<u64, SceneError> {
        let scene = self.session.scene();
        let next = self.commit_display(
            revision,
            scene.display,
            scene.background,
            scene.sky,
            scene.fog,
            scene.post_process.clone(),
            source,
            scene.sky_image.clone(),
        )?;
        self.session
            .label_edit(revision, Text::ScreenColorShader.plain());
        Ok(next)
    }

    fn apply_shader_draft(&mut self, draft: &mut Draft, action: ShaderAction, ctx: &egui::Context) {
        match action {
            ShaderAction::Apply => {
                draft.shader.pending = Some((
                    self.path.clone(),
                    draft.value.revision,
                    Arc::from(draft.shader.text.as_str()),
                ));
                draft.shader.error = None;
            }
            ShaderAction::Clear => {
                draft.shader.pending = None;
                match self.commit_shader(draft.value.revision, None) {
                    Ok(revision) => {
                        draft.value.revision = revision;
                        draft.shader = ShaderDraft::new(None);
                    }
                    Err(error) => draft.shader.error = Some(error.to_string()),
                }
                return;
            }
            ShaderAction::None => {}
        }
        let Some((path, revision, source)) = &draft.shader.pending else {
            return;
        };
        if path != &self.path
            || *revision != self.session.revision()
            || source.as_ref() != draft.shader.text
        {
            draft.shader.pending = None;
            draft.shader.error = Some(Text::ComponentDisplayDraftChanged.plain().into());
            return;
        }
        let result = match &self.screen_color_renderer {
            Some(render) => self.screen_color.request(render, ctx, source),
            None => Some(Err(Text::ScreenColorUnavailable.plain().into())),
        };
        if let Some(result) = result {
            let (_, revision, source) = draft.shader.pending.take().expect("pending shader draft");
            match result.and_then(|_| {
                self.commit_shader(revision, Some(source.clone()))
                    .map_err(|error| error.to_string())
            }) {
                Ok(revision) => {
                    draft.value.revision = revision;
                    draft.shader = ShaderDraft::new(Some(source));
                }
                Err(error) => draft.shader.error = Some(error),
            }
            ctx.request_repaint();
        }
    }

    pub(super) fn defer_display_close(&mut self, ctx: &egui::Context) -> bool {
        let Some(draft) = &mut self.display_draft else {
            return false;
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        draft.error = Some(Text::ComponentDisplayClosePending.plain().into());
        true
    }

    pub(super) fn show_display_draft(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.display_draft.take() else {
            return;
        };
        let frame = ctx.cumulative_frame_nr();
        let opening = draft.opened_frame.is_none();
        let profile_before = draft.value.profile;
        let response = egui::Modal::new(egui::Id::unique("v23_scene_display"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(360.));
                let top = ui.cursor().top();
                ui.heading(Text::SceneDisplay.plain());
                ui_kit::property_row_with_label(
                    ui,
                    Text::ComponentDisplayProfile.plain(),
                    |ui, label| {
                        let field = egui::ComboBox::from_id_salt("profile")
                            .selected_text(match draft.value.profile {
                                DisplayMode::Legacy => Text::LegacySdr.plain(),
                                DisplayMode::Surface => Text::SurfaceHdr.plain(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut draft.value.profile,
                                    DisplayMode::Legacy,
                                    Text::LegacySdr.plain(),
                                );
                                ui.selectable_value(
                                    &mut draft.value.profile,
                                    DisplayMode::Surface,
                                    Text::SurfaceHdr.plain(),
                                );
                            })
                            .response
                            .labelled_by(label);
                        if opening && draft.value.profile == DisplayMode::Legacy {
                            field.request_focus();
                        }
                    },
                );
                if draft.value.profile == DisplayMode::Surface {
                    ui_kit::property_row_with_label(ui, Text::ExposureEv.plain(), |ui, label| {
                        let width = ui.available_width();
                        let before = draft.value.exposure_stops.clone();
                        let exposure = component_field::text_with_id(
                            ui,
                            exposure_id(),
                            &mut draft.value.exposure_stops,
                            |field| field.desired_width(width),
                        )
                        .labelled_by(label)
                        .on_hover_text(Text::DisplayUiAdjustBrightnessInExposure.plain());
                        if draft.value.exposure_stops != before {
                            component_field::note(ui, Text::ExposureEv);
                        }
                        if opening || draft.value.profile != profile_before {
                            exposure.request_focus();
                        }
                    });
                }
                use ui_kit::tokens::{CONTROL_HEIGHT, ROW_HEIGHT, SPACE_L};
                // Leave room for the dialog margins, status text, and Close at any UI scale.
                let header_height = ui.cursor().top() - top;
                let body_height =
                    (ctx.content_rect().height() - header_height - CONTROL_HEIGHT - 4.0 * SPACE_L)
                        .clamp(ROW_HEIGHT, 520.0);
                let scroll = egui::ScrollArea::vertical()
                    .id_salt("scene_display_fields")
                    .max_height(body_height)
                    .auto_shrink([false, true]);
                let shader_action = ui_kit::visible_scrollbar(ui, scroll, |ui| {
                    crate::focus::scroll_focus_into_view(ui);
                    edit_background(ui, &mut draft.background);
                    edit_sky(ui, &mut draft.sky);
                    edit_fog(ui, &mut draft.fog);
                    crate::scene_editor::component_shadows::edit_shadow_distance(
                        ui,
                        &mut draft.shadows,
                    );
                    super::component_wind::edit_wind(ui, &mut draft.wind);
                    edit_post_process(ui, &mut draft.post_process);
                    draft.shader.edit(ui)
                })
                .inner;
                if let Some(error) = &draft.error {
                    ui_kit::status_warning(ui, error);
                }
                let done = ui_kit::button(ui, Text::ComponentCloseEditor.plain()).clicked();
                (done, component_field::take_label(ui), shader_action)
            });
        let (done, label, shader_action) = response.inner;
        let escape = response.is_top_modal
            && !response.any_popup_open
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            if draft.shader.dirty() || draft.shader.error.is_some() {
                draft.shader = ShaderDraft::new(self.session.scene().screen_color.clone());
                draft.error = None;
                self.display_draft = Some(draft);
                ctx.request_repaint();
            }
            return;
        }
        let candidate = draft
            .value
            .value()
            .map_err(|_| Text::ComponentDisplayExposureInvalid)
            .and_then(|display| {
                Ok((
                    display,
                    draft.background.value()?,
                    draft.sky.value()?,
                    draft.fog.value()?,
                    draft.post_process.value()?,
                    draft.sky.image_value(),
                ))
            });
        let prior = self.session.scene();
        let mut error = None;
        match candidate {
            Ok((display, background, sky, fog, post_process, sky_image)) => {
                let label = label.unwrap_or_else(|| {
                    if display != prior.display {
                        Text::ComponentDisplayProfile
                    } else if background != prior.background {
                        Text::SceneBackground
                    } else if sky != prior.sky || sky_image != prior.sky_image {
                        Text::SceneSky
                    } else if fog != prior.fog {
                        Text::SceneFog
                    } else {
                        Text::ScenePost
                    }
                });
                if (display, background, sky, fog, &post_process)
                    != (
                        prior.display,
                        prior.background,
                        prior.sky,
                        prior.fog,
                        &prior.post_process,
                    )
                    || sky_image != prior.sky_image
                {
                    match self.commit_display(
                        draft.value.revision,
                        display,
                        background,
                        sky,
                        fog,
                        post_process,
                        prior.screen_color.clone(),
                        sky_image,
                    ) {
                        Ok(revision) => {
                            self.session.label_edit(draft.value.revision, label.plain());
                            draft.value.revision = revision;
                            draft.error = None;
                        }
                        Err(err) => error = Some(err.to_string()),
                    }
                }
            }
            Err(invalid) => error = Some(invalid.plain().to_owned()),
        }
        if error.is_none() {
            match draft.shadows.value() {
                Ok(distance) if distance != self.session.scene().shadow_distance => {
                    match self.commit_shadow_distance(draft.value.revision, distance) {
                        Ok(revision) => {
                            draft.value.revision = revision;
                            draft.error = None;
                        }
                        Err(err) => error = Some(err.to_string()),
                    }
                }
                Ok(_) => {}
                Err(invalid) => error = Some(invalid.plain().to_owned()),
            }
        }
        let wind = draft.wind.value();
        if error.is_none() && wind != self.session.scene().wind {
            match self.commit_wind(draft.value.revision, wind) {
                Ok(revision) => {
                    draft.value.revision = revision;
                    draft.error = None;
                }
                Err(err) => error = Some(err.to_string()),
            }
        }
        if let Some(error) = error {
            let shader = draft.shader;
            draft = self.display_values();
            draft.shader = shader;
            draft.error = Some(error);
            ctx.request_repaint();
        }
        self.apply_shader_draft(&mut draft, shader_action, ctx);
        if done && draft.shader.dirty() {
            draft.error = Some(Text::ScreenColorClosePending.plain().into());
        } else if !draft.shader.dirty()
            && draft.error.as_deref() == Some(Text::ScreenColorClosePending.plain())
        {
            draft.error = None;
        }
        if !done || draft.shader.dirty() {
            draft.opened_frame = Some(frame);
            self.display_draft = Some(draft);
        }
    }

    #[cfg(any(unix, windows))]
    pub(super) fn display_command(
        &mut self,
        token: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, (String, String)> {
        use crate::scene_editor::material_commands::{exact_keys, number};
        use serde_json::json;

        let fail = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        if !args.as_object().is_some_and(|map| {
            exact_keys(
                map,
                &["expected_session_token", "expected_revision"],
                &[
                    "display",
                    "background",
                    "sky",
                    "fog",
                    "post_process",
                    "screen_color",
                    "sky_image",
                    "shadow_distance",
                    "wind",
                ],
            ) && (map.contains_key("display")
                || map.contains_key("shadow_distance")
                || map.contains_key("wind")
                || map.contains_key("sky_image")
                || map.contains_key("background")
                || map.contains_key("sky")
                || map.contains_key("fog")
                || map.contains_key("post_process")
                || map.contains_key("screen_color"))
        }) {
            return Err(fail("invalid_arguments", "Check the Scene Display fields."));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        let revision = number(&args["expected_revision"])?;
        if self.session.revision() != revision {
            return Err(fail(
                "stale_revision",
                "Inspect the current scene revision again.",
            ));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(fail(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        let scene = self.session.scene();
        let candidate = args
            .get("display")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|error| ("invalid_arguments".into(), error.to_string()))?
            .unwrap_or(scene.display);
        let background = match args.get("background") {
            None => scene.background,
            Some(value) if value.is_null() => None,
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|error| ("invalid_arguments".into(), error.to_string()))?,
            ),
        };
        let sky = match args.get("sky") {
            None => scene.sky,
            Some(value) if value.is_null() => None,
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|error| ("invalid_arguments".into(), error.to_string()))?,
            ),
        };
        let sky_image: Option<SkyImage> = match args.get("sky_image") {
            None => scene.sky_image.clone(),
            Some(value) if value.is_null() => None,
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|error| ("invalid_arguments".into(), error.to_string()))?,
            ),
        };
        if let Some(image) = sky_image
            .as_ref()
            .filter(|image| args.get("sky_image").is_some() && !self.is_panorama(&image.texture))
        {
            return Err(fail(
                "texture_unavailable",
                &format!(
                    "{} is not an imported .hdr texture. Inspect the project assets.",
                    image.texture
                ),
            ));
        }
        let mut fog = match args.get("fog") {
            None => scene.fog,
            Some(value) if value.is_null() => None,
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|error| ("invalid_arguments".into(), error.to_string()))?,
            ),
        };
        if let Some(sent) = args.get("fog") {
            super::component_light_shafts::keep_in_fog(scene.fog.as_ref(), sent, &mut fog);
        }
        let post_process: Option<PostProcess> = match args.get("post_process") {
            None => scene.post_process.clone(),
            Some(value) if value.is_null() => None,
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|error| ("invalid_arguments".into(), error.to_string()))?,
            ),
        };
        if let Some(id) = post_process
            .as_ref()
            .filter(|_| args.get("post_process").is_some())
            .and_then(|post| post.color_lookup.texture.as_deref())
        {
            if let Err(problem) = rot_render::lookup_table(self.textures.get(id).map(AsRef::as_ref))
            {
                return Err(fail(
                    "texture_unavailable",
                    &format!("Lookup table {id} {problem}. Inspect the project assets."),
                ));
            }
        }
        let shader = match args.get("screen_color") {
            None => scene.screen_color.clone(),
            Some(value) if value.is_null() => None,
            Some(value) => {
                let source = value.as_str().ok_or_else(|| {
                    fail(
                        "invalid_arguments",
                        "Screen Color Shader must be a string or null.",
                    )
                })?;
                if source.len() > rot_render::MAX_SCREEN_COLOR_BYTES {
                    return Err(fail("invalid_shader", "Screen Color Shader exceeds 8 KiB."));
                }
                let source: Arc<str> = Arc::from(source);
                let renderer = self.screen_color_renderer.as_ref();
                let ctx = self.screen_color_context.as_ref();
                let (Some(renderer), Some(ctx)) = (renderer, ctx) else {
                    return Err(fail(
                        "shader_unavailable",
                        Text::ScreenColorUnavailable.plain(),
                    ));
                };
                match self.screen_color.request(renderer, ctx, &source) {
                    None => return Err(fail("shader_preparing", "Shader compilation is pending. Retry the identical request with the original scene guards.")),
                    Some(Err(error)) => return Err(("invalid_shader".into(), error)),
                    Some(Ok(_)) => Some(source),
                }
            }
        };
        let shadow_distance = match args.get("shadow_distance") {
            None => scene.shadow_distance,
            Some(value) if value.is_null() => None,
            Some(value) => {
                let metres = value
                    .as_f64()
                    .map(|metres| metres as f32)
                    .filter(|metres| rot_scene::validate_shadow_distance(Some(*metres)).is_ok())
                    .ok_or_else(|| {
                        fail(
                            "invalid_arguments",
                            "shadow_distance must be null or a number from 1 to 1000 metres.",
                        )
                    })?;
                Some(metres)
            }
        };
        let wind = super::component_wind::wind_argument(scene.wind, args.get("wind"))?;
        let next = self
            .commit_display(
                revision,
                candidate,
                background,
                sky,
                fog,
                post_process.clone(),
                shader,
                sky_image.clone(),
            )
            .map_err(|error| {
                let code = match error {
                    SceneError::RevisionOverflow => "revision_exhausted",
                    _ => "invalid_arguments",
                };
                (code.into(), error.to_string())
            })?;
        let next = self
            .commit_shadow_distance(next, shadow_distance)
            .map_err(|error| {
                let code = match error {
                    SceneError::RevisionOverflow => "revision_exhausted",
                    _ => "invalid_arguments",
                };
                (code.into(), error.to_string())
            })?;
        let next = self.commit_wind(next, wind).map_err(|error| {
            let code = match error {
                SceneError::RevisionOverflow => "revision_exhausted",
                _ => "invalid_arguments",
            };
            (code.into(), error.to_string())
        })?;
        Ok(json!({
            "shadow_distance":shadow_distance,
            "wind":wind,
            "screen_color":self.session.scene().screen_color, "display":candidate, "background":background, "sky":sky, "sky_image":sky_image, "fog":fog, "post_process":post_process, "changed":next != revision, "dirty":self.session.is_dirty(),
        }))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use serde_json::json;

    #[test]
    fn screen_color_inspect_clear_and_undo_share_exact_source() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let source = include_str!("../../../../examples/content/screen-color.wgsl");
        scene.screen_color = Some(Arc::from(source));
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let inspect = |editor: &mut ComponentWorkspace| {
            editor.ai_command("scene", "scene_inspect", &json!({"screen_color":true}))
        };
        let before = inspect(&mut editor);
        assert_eq!(
            before["result"],
            json!({
                "document":{"kind":"scene", "scene_id":scene.id},
                "screen_color":source, "session_token":"scene", "revision":"0"
            })
        );
        let candidate = json!({
            "screen_color":null, "expected_session_token":"scene", "expected_revision":"0"
        });
        editor.begin_display();
        let blocked = editor.ai_command("scene", "scene_display_set", &candidate);
        assert_eq!(blocked["error"]["code"], "drafts_pending");
        assert_eq!(inspect(&mut editor), before);
        editor.display_draft = None;
        let cleared = editor.ai_command("scene", "scene_display_set", &candidate);
        assert_eq!(cleared["result"]["changed"], true);
        assert_eq!(
            inspect(&mut editor)["result"]["screen_color"],
            serde_json::Value::Null
        );
        assert!(editor
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .screen_color
            .is_none());
        let stale = editor.ai_command("scene", "scene_display_set", &candidate);
        assert_eq!(stale["error"]["code"], "stale_revision");
        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({
                "expected_session_token":"scene", "expected_revision":"1"
            }),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(inspect(&mut editor)["result"]["screen_color"], source);
        assert_eq!(
            editor
                .preview
                .as_ref()
                .unwrap()
                .scene()
                .screen_color
                .as_deref(),
            Some(source)
        );
    }

    #[test]
    #[ignore = "requires a Vulkan adapter to compile the screen color shader"]
    fn screen_color_neighbour_shader_compiles_and_applies_in_one_undo_step() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let render = rot_render::benchmark::offscreen_render_state().unwrap();
        eprintln!("adapter: {}", render.adapter.get_info().name);
        rot_render::install(&render);
        editor.set_screen_color_renderer(Some(render));
        let ctx = egui::Context::default();
        // Compile and Apply, then wait for the compiler thread.
        let apply = |editor: &mut ComponentWorkspace, source: &str| {
            editor.begin_display();
            let mut draft = editor.display_draft.take().unwrap();
            draft.shader.text = source.to_owned();
            editor.apply_shader_draft(&mut draft, ShaderAction::Apply, &ctx);
            for _ in 0..3000 {
                if draft.shader.pending.is_none() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                editor.apply_shader_draft(&mut draft, ShaderAction::None, &ctx);
            }
            assert!(draft.shader.pending.is_none(), "the compiler answered");
            draft.shader.error
        };
        let taps = |count: usize| {
            let sum = vec!["scene_color(uv + vec2<f32>(0.01, 0.0) * sin(time))"; count].join(" + ");
            format!(
                "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>, time: f32) -> vec3<f32> {{\n    return ({sum}) / {count}.0;\n}}"
            )
        };
        // The 17th neighbour read is refused with the count; nothing changes.
        let error = apply(&mut editor, &taps(17)).expect("17 calls are refused");
        assert!(error.contains("17 times; at most 16"), "{error}");
        assert_eq!(editor.session.revision(), 0);
        // Nine taps and the clock compile and apply as one edit.
        let source = taps(9);
        assert_eq!(apply(&mut editor, &source), None);
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.scene().screen_color.as_deref(),
            Some(source.as_str())
        );
        assert_eq!(
            editor
                .preview
                .as_ref()
                .unwrap()
                .scene()
                .screen_color
                .as_deref(),
            Some(source.as_str())
        );
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().screen_color, None, "one Undo step");
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn screen_color_compiler_diagnostic_retains_location() {
        assert_eq!(
            shader_diagnostic_location("screen color shader at 2:18: invalid"),
            Some((2, 18))
        );
        assert_eq!(
            shader_diagnostic_location(
                "error: expected ';'
  ┌─ wgsl:3:1
  │"
            ),
            Some((3, 1))
        );
        assert_eq!(
            shader_diagnostic_location("screen color shader exceeds 8 KiB"),
            None
        );
    }

    #[test]
    fn screen_reflections_set_by_an_app_show_in_the_dialog_and_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut set = |revision: &str, reflections: serde_json::Value| {
            let args = json!({"expected_session_token":"scene", "expected_revision":revision,
                "post_process":{"screen_reflections":reflections}});
            let answer = editor.ai_command("scene", "scene_display_set", &args);
            (answer, editor.session.scene().post_process.clone())
        };
        let (refused, _) = set("0", json!({"enabled":true, "thickness":0.0}));
        assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
        let (changed, post) = set(
            "0",
            json!({"enabled":true, "distance":8.0, "quality":"high"}),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let post = post.unwrap();
        let expected = ScreenReflectionSettings {
            enabled: true,
            distance: 8.0,
            quality: rot_scene::ReflectionQuality::High,
            ..Default::default()
        };
        assert_eq!(post.screen_reflections, expected);
        // The dialog holds them and gives the same back.
        let draft = PostProcessDraft::new(Some(post));
        assert_eq!(draft.reflections, expected);
        editor.session.undo(1).unwrap();
        let post = editor.session.scene().post_process.clone();
        assert!(!post.unwrap_or_default().screen_reflections.enabled);
    }

    #[test]
    fn background_edits_preserve_omitted_fields_and_reset_with_shared_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let scene_display = |editor: &mut ComponentWorkspace,
                             revision,
                             patch: serde_json::Value| {
            let mut args = json!({"expected_session_token":"scene", "expected_revision":revision});
            args.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            editor.ai_command("scene", "scene_display_set", &args)
        };

        let hex = from_srgb_hex("#3366CC").unwrap();
        assert_eq!(srgb_hex(hex), "#3366CC");
        assert!(from_srgb_hex("#1234567").is_none());
        assert!((hex.linear()[0] - 0.033_104_766).abs() < 1e-7);
        let invalid = scene_display(&mut editor, "0", json!({"background":[1.000000000001,0,0]}));
        assert_eq!(invalid["error"]["code"], "invalid_arguments");
        let changed = scene_display(&mut editor, "0", json!({"background":hex}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(changed["result"]["display"], json!({"type":"legacy_sdr"}));
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().background,
            Some(hex)
        );
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        assert_eq!(
            engine
                .reset_component(editor.session.scene(), 0)
                .unwrap()
                .scene()
                .background,
            Some(hex)
        );

        let changed = scene_display(
            &mut editor,
            "1",
            json!({"display":{"type":"surface_hdr","exposure_stops":2}}),
        );
        assert_eq!(changed["result"]["background"], json!(hex));
        let reset = scene_display(&mut editor, "2", json!({"background":null}));
        assert_eq!(reset["result"]["background"], serde_json::Value::Null);
        assert_eq!(reset["result"]["display"]["exposure_stops"], 2.0);
        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({"expected_session_token":"scene","expected_revision":"3"}),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().background,
            Some(hex)
        );

        let persisted = directory.path().join("solid.scene.json");
        editor.session.scene().save_new(&persisted).unwrap();
        assert_eq!(
            ComponentSession::open(&persisted)
                .unwrap()
                .scene()
                .background,
            Some(hex)
        );
        let legacy_json = serde_json::to_value(legacy.scene()).unwrap();
        assert!(legacy_json.get("background").is_none());
    }

    #[test]
    fn scene_display_tabs_to_the_last_field_and_keeps_the_footer_visible() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.background = Some(BackgroundColor::new([0.52, 0.73, 0.86]).unwrap());
        scene.sky = Some(Sky::daylight());
        scene.fog = Some(Fog::mist());
        scene.post_process = Some(PostProcess::cinematic());
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.begin_display();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut time = 0.0;
        let mut frame = |tab| {
            time += 0.3;
            let events = if tab {
                vec![true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let mut out = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    crate::focus::track_focus(ui.ctx());
                    editor.show_display_draft(ui.ctx());
                },
            );
            out.textures_delta.clear();
            out.shapes
        };
        let fully_visible = |shapes: &[egui::epaint::ClippedShape], label: Text| {
            shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.job.text == label.plain()
                        && shape.clip_rect.contains_rect(text.visual_bounding_rect()) =>
                {
                    Some((text.visual_bounding_rect(), shape.clip_rect))
                }
                _ => None,
            })
        };
        frame(false);
        let start = frame(false);
        assert!(fully_visible(&start, Text::ComponentCloseEditor).is_some());
        assert!(fully_visible(&start, Text::ScenePostVignette).is_none());
        let vignette = component_field::test_field(&ctx, Text::ScenePostVignette).unwrap();
        let mut focused_last = false;
        for _ in 0..48 {
            frame(true);
            frame(false);
            let shapes = frame(false);
            assert!(fully_visible(&shapes, Text::ComponentCloseEditor).is_some());
            if ctx.memory(|memory| memory.focused()) == Some(vignette) {
                focused_last = (0..8).any(|_| {
                    let settled = frame(false);
                    fully_visible(&settled, Text::ScenePostVignette).is_some()
                });
                break;
            }
        }
        assert!(focused_last, "Tab must bring the Vignette field into view");
        assert_eq!(editor.session.revision(), 0);
    }

    #[test]
    fn scene_display_modal_guards_committed_state_and_uses_one_shared_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.sky = Some(Sky {
            zenith: [0.16, 0.24, 0.42],
            ..Sky::daylight()
        });
        scene.fog = Some(Fog {
            color: [0.14, 0.18, 0.24],
            ..Fog::mist()
        });
        scene.save_new(&path).unwrap();
        let authored = std::fs::read(&path).unwrap();
        assert!(
            serde_json::from_slice::<serde_json::Value>(&authored).unwrap()["scene"]
                .get("display")
                .is_none()
        );
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(None);
        let original_draw_rows = editor.preview.as_ref().unwrap().draw_matrices().as_ptr();
        editor.begin_display();
        assert_eq!(
            editor.display_draft.as_ref().unwrap().value.exposure_stops,
            "0"
        );
        let ctx = egui::Context::default();
        let frame = |editor: &mut ComponentWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 680.),
                    )),
                    ..Default::default()
                },
                |ui| editor.show_display_draft(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        // The Enter which opened the modal may still be in the opening frame.
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        assert!(editor.display_draft.is_some());
        assert_eq!(
            editor.session.revision(),
            0,
            "opening must preserve authored colors"
        );
        let mut close = egui::RawInput::default();
        close
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(close, |ui| {
            assert!(editor.defer_display_close(ui.ctx()));
            editor.show_display_draft(ui.ctx());
        });
        assert!(output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::CancelClose)));
        output.textures_delta.clear();
        let backdrop = egui::pos2(5.0, 5.0);
        for pressed in [true, false] {
            frame(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(backdrop),
                    egui::Event::PointerButton {
                        pos: backdrop,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(editor.display_draft.is_some());

        let draft = &mut editor.display_draft.as_mut().unwrap().value;
        draft.profile = DisplayMode::Surface;
        draft.exposure_stops = "8.0000001".to_owned();
        frame(&mut editor, vec![]);
        ctx.memory_mut(|memory| memory.request_focus(exposure_id()));
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        assert_eq!(
            editor.display_draft.as_ref().unwrap().error.as_deref(),
            Some(Text::ComponentDisplayExposureInvalid.plain())
        );

        assert!(!editor.save());
        let mut command = json!({
            "expected_session_token":"scene","expected_revision":"0",
            "display":{"type":"surface_hdr","exposure_stops":1.0},
        });
        let refused = editor.ai_command("scene", "scene_display_set", &command);
        assert_eq!(refused["error"]["code"], "drafts_pending");
        let view = editor.ai_capture_command(
            &crate::bridge::Authority::test_approved(),
            "scene",
            "viewport_inspect",
            &json!({}),
        );
        assert_eq!(view["error"]["code"], "view_busy");
        let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(inspect["result"]["pending_display"], true);
        assert_eq!(inspect["result"]["display"], json!({"type":"legacy_sdr"}));
        frame(&mut editor, vec![key(egui::Key::Escape)]);
        assert!(editor.display_draft.is_none());
        assert_eq!(editor.session.revision(), 0);
        command["display"]["exposure_stops"] = json!(8.0000001);
        assert_eq!(
            editor.ai_command("scene", "scene_display_set", &command)["error"]["code"],
            "invalid_arguments"
        );

        editor.begin_display();
        editor.display_draft.as_mut().unwrap().value.profile = DisplayMode::Surface;
        frame(&mut editor, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(exposure_id())));
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.session.scene().display,
            DisplayProfile::surface_hdr()
        );
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().display,
            DisplayProfile::surface_hdr()
        );
        assert_eq!(
            editor.preview.as_ref().unwrap().draw_matrices().as_ptr(),
            original_draw_rows
        );

        editor.display_draft = None;
        command["expected_revision"] = json!("1");
        command["display"]["exposure_stops"] = json!(1.5);
        let changed = editor.ai_command("scene", "scene_display_set", &command);
        assert_eq!(changed["result"]["display"]["exposure_stops"], 1.5);
        assert_eq!(editor.session.revision(), 2);
        assert_eq!(std::fs::read(&path).unwrap(), authored);
        for revision in ["2", "3"] {
            let undo = editor.ai_command(
                "scene",
                "scene_undo",
                &json!({
                    "expected_session_token":"scene","expected_revision":revision,
                }),
            );
            assert_eq!(undo["ok"], true, "{undo}");
        }
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().display,
            DisplayProfile::LegacySdr
        );
    }

    #[test]
    fn a_missing_sky_panorama_warns_once_until_it_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.sky = Some(Sky::daylight());
        scene.sky_image = Some(SkyImage {
            texture: "lost-panorama".into(),
            rotation_degrees: 0.0,
        });
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let warnings = |editor: &ComponentWorkspace| {
            editor
                .console
                .entries()
                .filter(|entry| entry.text.contains("lost-panorama"))
                .map(|entry| entry.repeats)
                .sum::<u32>()
        };
        // Nothing is said while the project's assets are still loading.
        editor.warn_missing_sky_panorama();
        assert_eq!(warnings(&editor), 0);
        editor.assets = Some(rot_assets::AssetStore::open(directory.path()).unwrap());
        for _ in 0..5 {
            editor.warn_missing_sky_panorama();
        }
        assert_eq!(warnings(&editor), 1);
        let text = &editor.console.entries().last().unwrap().text;
        assert_eq!(
            text,
            "Panorama lost-panorama is not loaded. Using the sky colors."
        );

        let display = |editor: &mut ComponentWorkspace, image: serde_json::Value| {
            let reply = editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({
                    "expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "sky_image":image,
                }),
            );
            assert_eq!(reply["ok"], true, "{reply}");
        };
        display(&mut editor, serde_json::Value::Null);
        editor.warn_missing_sky_panorama();
        assert_eq!(warnings(&editor), 1);
        let revision = editor.session.revision();
        editor.session.undo(revision).unwrap();
        for _ in 0..3 {
            editor.warn_missing_sky_panorama();
        }
        assert_eq!(
            warnings(&editor),
            2,
            "the reference came back, so it is reported again"
        );
    }

    #[test]
    fn hdri_sky_sets_inspects_and_undoes_with_the_sky_in_one_step() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        // A 4 x 2 flat Radiance file and an ordinary PNG.
        let mut hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
        hdr.extend([[128u8, 64, 32, 130]; 8].as_flattened());
        std::fs::write(directory.path().join("sky.hdr"), hdr).unwrap();
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0])
            .unwrap();
        std::fs::write(directory.path().join("red.png"), png).unwrap();
        let mut assets = rot_assets::AssetStore::open(directory.path()).unwrap();
        assets.import("sky-pano", "sky.hdr").unwrap();
        assets.import("red", "red.png").unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(assets);
        assert_eq!(
            editor.panoramas(),
            [("sky-pano".to_owned(), "sky.hdr".to_owned())].into()
        );
        let set = |editor: &mut ComponentWorkspace, patch: serde_json::Value| {
            let mut args = json!({
                "expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
            });
            args.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            editor.ai_command("scene", "scene_display_set", &args)
        };
        for (texture, code) in [
            ("missing", "texture_unavailable"),
            ("red", "texture_unavailable"),
        ] {
            let refused = set(&mut editor, json!({"sky_image":{"texture":texture}}));
            assert_eq!(refused["error"]["code"], code, "{refused}");
        }
        let refused = set(
            &mut editor,
            json!({"sky_image":{"texture":"sky-pano","rotation_degrees":361.0}}),
        );
        assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
        assert_eq!(editor.session.revision(), 0);

        let sky = Sky::daylight();
        let image = SkyImage {
            texture: "sky-pano".into(),
            rotation_degrees: 90.0,
        };
        let changed = set(&mut editor, json!({"sky": sky, "sky_image": image}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(changed["result"]["sky_image"], json!(image));
        assert_eq!(editor.session.revision(), 1, "one edit for sky and image");
        assert_eq!(editor.session.scene().sky_image, Some(image.clone()));
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().sky_image,
            Some(image.clone())
        );
        // Another display edit leaves the image alone, and it survives save.
        let other = set(&mut editor, json!({"background":[0.1, 0.1, 0.1]}));
        assert_eq!(other["result"]["sky_image"], json!(image));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene().sky_image,
            Some(image.clone())
        );
        let cleared = set(&mut editor, json!({"sky_image": null}));
        assert_eq!(cleared["result"]["sky_image"], serde_json::Value::Null);
        assert_eq!(editor.session.scene().sky, Some(sky));
        for _ in 0..3 {
            let revision = editor.session.revision();
            editor.session.undo(revision).unwrap();
        }
        assert_eq!(editor.session.scene().sky_image, None);
        assert_eq!(editor.session.scene().sky, None);
    }

    #[test]
    fn sky_edits_preserve_omitted_fields_and_reset_with_shared_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let scene_display = |editor: &mut ComponentWorkspace,
                             revision,
                             patch: serde_json::Value| {
            let mut args = json!({"expected_session_token":"scene", "expected_revision":revision});
            args.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            editor.ai_command("scene", "scene_display_set", &args)
        };
        let invalid = scene_display(
            &mut editor,
            "0",
            json!({"sky":{"zenith":[0.1,0.2,1.1],"horizon":[0.5,0.6,0.7],"ground":[0.1,0.1,0.1],"intensity":1.0}}),
        );
        assert_eq!(invalid["error"]["code"], "invalid_arguments");

        let sky = Sky {
            intensity: 2.0,
            show_backdrop: false,
            ..Sky::daylight()
        };
        let changed = scene_display(&mut editor, "0", json!({"sky": sky}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(editor.session.scene().sky, Some(sky));
        assert_eq!(editor.preview.as_ref().unwrap().scene().sky, Some(sky));

        let background = [0.2, 0.3, 0.4];
        let bg_only = scene_display(&mut editor, "1", json!({"background": background}));
        assert_eq!(bg_only["ok"], true, "{bg_only}");
        assert_eq!(editor.session.scene().sky, Some(sky));
        assert_eq!(bg_only["result"]["sky"], json!(sky));

        let reset = scene_display(&mut editor, "2", json!({"sky": null}));
        assert_eq!(reset["result"]["sky"], serde_json::Value::Null);
        assert_eq!(editor.session.scene().sky, None);
        assert_eq!(editor.preview.as_ref().unwrap().scene().sky, None);

        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({"expected_session_token":"scene", "expected_revision":"3"}),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene().sky, Some(sky));
        assert_eq!(editor.preview.as_ref().unwrap().scene().sky, Some(sky));
    }

    #[test]
    fn fog_edits_preserve_omitted_fields_and_reset_with_shared_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let scene_display = |editor: &mut ComponentWorkspace,
                             revision,
                             patch: serde_json::Value| {
            let mut args = json!({"expected_session_token":"scene", "expected_revision":revision});
            args.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            editor.ai_command("scene", "scene_display_set", &args)
        };
        let invalid = scene_display(
            &mut editor,
            "0",
            json!({"fog":{"mode":"linear","color":[0.5,0.6,0.7],"start":50.0,"end":40.0}}),
        );
        assert_eq!(invalid["error"]["code"], "invalid_arguments");

        let fog = Fog::ground_haze();
        let changed = scene_display(&mut editor, "0", json!({"fog": fog}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(editor.session.scene().fog, Some(fog));
        assert_eq!(editor.preview.as_ref().unwrap().scene().fog, Some(fog));

        let background = [0.2, 0.3, 0.4];
        let bg_only = scene_display(&mut editor, "1", json!({"background": background}));
        assert_eq!(bg_only["ok"], true, "{bg_only}");
        assert_eq!(editor.session.scene().fog, Some(fog));
        assert_eq!(bg_only["result"]["fog"], json!(fog));

        let reset = scene_display(&mut editor, "2", json!({"fog": null}));
        assert_eq!(reset["result"]["fog"], serde_json::Value::Null);
        assert_eq!(editor.session.scene().fog, None);
        assert_eq!(editor.preview.as_ref().unwrap().scene().fog, None);

        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({"expected_session_token":"scene", "expected_revision":"3"}),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene().fog, Some(fog));
        assert_eq!(editor.preview.as_ref().unwrap().scene().fog, Some(fog));
    }

    #[test]
    fn performance_keeps_the_authored_look_and_pending_draft() {
        let mut custom = PostProcess::cinematic();
        custom.grading.tonemapper = Tonemapper::Reinhard;
        custom.grading.saturation = 0.78;
        custom.grading.tint = -0.24;
        let mut draft = PostProcessDraft::new(Some(custom));
        draft.bloom_intensity = "0.6800".into();
        draft.temperature = "-0.36".into();
        let expected = PostProcess {
            anti_aliasing: AntiAliasing::Fxaa,
            ..draft.value().unwrap().unwrap()
        };
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let frame = |draft: &mut PostProcessDraft, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ui| edit_post_process(ui, draft),
            );
            output.textures_delta.clear();
            output.shapes
        };
        frame(&mut draft, Vec::new());
        let shapes = frame(&mut draft, Vec::new());
        let pos = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.job.text == Text::ScenePostPerformance.plain() =>
                {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Performance action is on screen");
        for pressed in [true, false] {
            frame(
                &mut draft,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let actual = draft.value().unwrap().unwrap();
        assert_eq!(actual.anti_aliasing, AntiAliasing::Fxaa);
        assert_eq!(actual, expected, "Performance changes only anti-aliasing");
        assert_eq!(draft.bloom_intensity, "0.6800");
    }

    #[test]
    fn post_process_edits_preserve_omitted_fields_and_reset_with_shared_undo() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let scene_display = |editor: &mut ComponentWorkspace,
                             revision,
                             patch: serde_json::Value| {
            let mut args = json!({"expected_session_token":"scene", "expected_revision":revision});
            args.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            editor.ai_command("scene", "scene_display_set", &args)
        };
        let invalid = scene_display(
            &mut editor,
            "0",
            json!({"post_process":{"bloom":{"intensity":3.0}}}),
        );
        assert_eq!(invalid["error"]["code"], "invalid_arguments");

        let post = PostProcess::cinematic();
        let changed = scene_display(&mut editor, "0", json!({"post_process": &post}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(editor.session.scene().post_process, Some(post.clone()));
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().post_process,
            Some(post.clone())
        );

        let background = [0.2, 0.3, 0.4];
        let bg_only = scene_display(&mut editor, "1", json!({"background": background}));
        assert_eq!(bg_only["ok"], true, "{bg_only}");
        assert_eq!(editor.session.scene().post_process, Some(post.clone()));
        assert_eq!(bg_only["result"]["post_process"], json!(&post));

        let reset = scene_display(&mut editor, "2", json!({"post_process": null}));
        assert_eq!(reset["result"]["post_process"], serde_json::Value::Null);
        assert_eq!(editor.session.scene().post_process, None);
        assert_eq!(editor.preview.as_ref().unwrap().scene().post_process, None);

        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({"expected_session_token":"scene", "expected_revision":"3"}),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene().post_process, Some(post.clone()));
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().post_process,
            Some(post.clone())
        );

        // An AI client can inspect the entire value and change only the AA mode.
        let inspected = editor.ai_command("scene", "material_inspect", &json!({}));
        let observed = &inspected["result"];
        let mut replacement = observed["post_process"].clone();
        assert_eq!(replacement, json!(&post));
        replacement["anti_aliasing"] = json!(AntiAliasing::Fxaa);
        let request = json!({
            "expected_session_token": observed["session_token"],
            "expected_revision": observed["revision"],
            "post_process": replacement,
        });
        let mut expected = editor.session.scene().clone();
        expected.post_process.as_mut().unwrap().anti_aliasing = AntiAliasing::Fxaa;
        let changed = editor.ai_command("scene", "scene_display_set", &request);
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(editor.session.scene(), &expected);
        let stale = editor.ai_command("scene", "scene_display_set", &request);
        assert_eq!(stale["error"]["code"], "stale_revision");
        assert_eq!(editor.session.scene(), &expected);

        // TAA by its file name, as an AI client sends it.
        let inspected = editor.ai_command("scene", "material_inspect", &json!({}));
        let observed = &inspected["result"];
        let mut replacement = observed["post_process"].clone();
        replacement["anti_aliasing"] = json!("taa");
        let taa = editor.ai_command(
            "scene",
            "scene_display_set",
            &json!({
                "expected_session_token": observed["session_token"],
                "expected_revision": observed["revision"],
                "post_process": replacement,
            }),
        );
        assert_eq!(taa["ok"], true, "{taa}");
        assert_eq!(
            editor
                .session
                .scene()
                .post_process
                .as_ref()
                .unwrap()
                .anti_aliasing,
            AntiAliasing::Taa
        );
        assert_eq!(taa["result"]["post_process"]["anti_aliasing"], "taa");
    }

    #[test]
    fn depth_of_field_and_auto_exposure_set_inspect_and_undo_as_one_step() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let set = |editor: &mut ComponentWorkspace, revision: &str, post| {
            editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({"expected_session_token":"scene", "expected_revision":revision,
                    "post_process":post}),
            )
        };
        let swapped = set(
            &mut editor,
            "0",
            json!({"auto_exposure":{"enabled":true,"min_stops":1.0,"max_stops":-1.0}}),
        );
        assert_eq!(swapped["error"]["code"], "invalid_arguments", "{swapped}");

        let lens = json!({
            "depth_of_field":{"enabled":true,"focus_distance":3.0,"focus_range":1.5,"blur":0.75},
            "auto_exposure":{"enabled":true,"min_stops":-3.0,"max_stops":1.0,"speed":4.0}
        });
        let changed = set(&mut editor, "0", lens.clone());
        assert_eq!(changed["ok"], true, "{changed}");
        let post = editor.session.scene().post_process.clone().unwrap();
        assert_eq!(
            post.depth_of_field,
            DepthOfFieldSettings {
                enabled: true,
                focus_distance: 3.0,
                focus_range: 1.5,
                blur: 0.75,
            }
        );
        assert_eq!(
            post.auto_exposure,
            AutoExposureSettings {
                enabled: true,
                min_stops: -3.0,
                max_stops: 1.0,
                speed: 4.0,
            }
        );
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().post_process,
            Some(post)
        );
        let inspected = editor.ai_command("scene", "material_inspect", &json!({}));
        assert_eq!(
            inspected["result"]["post_process"]["depth_of_field"],
            lens["depth_of_field"]
        );
        assert_eq!(
            inspected["result"]["post_process"]["auto_exposure"],
            lens["auto_exposure"]
        );

        let undo = editor.ai_command(
            "scene",
            "scene_undo",
            &json!({"expected_session_token":"scene", "expected_revision":"1"}),
        );
        assert_eq!(undo["ok"], true, "{undo}");
        assert_eq!(editor.session.scene().post_process, None);
    }

    #[test]
    fn lens_rows_appear_when_their_effect_is_switched_on() {
        let mut draft = PostProcessDraft::new(Some(PostProcess::default()));
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let frame = |draft: &mut PostProcessDraft, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 1200.0),
                    )),
                    ..Default::default()
                },
                |ui| edit_post_process(ui, draft),
            );
            output.textures_delta.clear();
            output.shapes
        };
        let find = |shapes: &[egui::epaint::ClippedShape], text: Text| {
            shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text == text.plain() => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        frame(&mut draft, Vec::new());
        let shapes = frame(&mut draft, Vec::new());
        assert!(find(&shapes, Text::ScenePostFocusDistance).is_none());
        assert!(find(&shapes, Text::ScenePostMinStops).is_none());
        for (toggle, row) in [
            (Text::ScenePostDepthOfField, Text::ScenePostFocusDistance),
            (Text::ScenePostAutoExposure, Text::ScenePostAdaptSpeed),
        ] {
            let shapes = frame(&mut draft, Vec::new());
            let pos = find(&shapes, toggle).expect("toggle is on screen");
            for pressed in [true, false] {
                frame(
                    &mut draft,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            let shapes = frame(&mut draft, Vec::new());
            assert!(
                find(&shapes, row).is_some(),
                "{row:?} shows once switched on"
            );
        }
        let value = draft.value().unwrap().unwrap();
        assert!(value.depth_of_field.enabled && value.auto_exposure.enabled);
        assert_eq!(
            value.depth_of_field,
            DepthOfFieldSettings {
                enabled: true,
                ..Default::default()
            }
        );
        draft.min_stops = "3".into();
        assert_eq!(draft.value(), Err(Text::ScenePostInvalid));
    }

    /// P5B-129: depth of field and auto exposure set in the editor survive
    /// Save, and the reopened scene's Scene Display rows show them.
    #[test]
    fn depth_of_field_and_auto_exposure_survive_save_and_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let changed = editor.ai_command(
            "scene",
            "scene_display_set",
            &json!({"expected_session_token":"scene", "expected_revision":"0",
                "post_process":{
                    "depth_of_field":{"enabled":true,"focus_distance":3.0,"focus_range":1.5,"blur":0.75},
                    "auto_exposure":{"enabled":true,"min_stops":-3.0,"max_stops":1.0,"speed":4.0}
                }}),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let set = editor.session.scene().post_process.clone().unwrap();
        assert!(editor.save());
        assert!(!editor.session.is_dirty());

        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let post = reopened.session.scene().post_process.clone().unwrap();
        assert_eq!(post, set);
        assert_eq!(
            post.depth_of_field,
            DepthOfFieldSettings {
                enabled: true,
                focus_distance: 3.0,
                focus_range: 1.5,
                blur: 0.75,
            }
        );
        assert_eq!(
            post.auto_exposure,
            AutoExposureSettings {
                enabled: true,
                min_stops: -3.0,
                max_stops: 1.0,
                speed: 4.0,
            }
        );
        let draft = PostProcessDraft::new(reopened.session.scene().post_process.clone());
        assert!(draft.dof_enabled && draft.exposure_enabled);
        assert_eq!(draft.value(), Ok(Some(set)));
    }

    fn strip(role: rot_assets::TextureRole, width: u32, height: u32) -> Arc<rot_assets::Texture> {
        let format = match role {
            rot_assets::TextureRole::Data => rot_assets::TextureFormat::Rgba8Unorm,
            _ => rot_assets::TextureFormat::Rgba8Srgb,
        };
        Arc::new(rot_assets::Texture {
            sampling: Default::default(),
            role,
            format,
            width,
            height,
            mips: vec![rot_assets::TextureMip {
                width,
                height,
                bytes: vec![128; (width * height * 4) as usize],
            }],
        })
    }

    fn graded_workspace() -> (tempfile::TempDir, ComponentWorkspace) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        ComponentScene::from_legacy(&legacy)
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.textures.insert(
            "grade-lut".into(),
            strip(rot_assets::TextureRole::Data, 256, 16),
        );
        editor.textures.insert(
            "photo".into(),
            strip(rot_assets::TextureRole::BaseColor, 256, 16),
        );
        editor.textures.insert(
            "square".into(),
            strip(rot_assets::TextureRole::Data, 16, 16),
        );
        (directory, editor)
    }

    #[test]
    fn mcp_sets_the_lookup_table_grain_and_aberration_and_refuses_unusable_tables() {
        let (_directory, mut editor) = graded_workspace();
        let set = |editor: &mut ComponentWorkspace, post: serde_json::Value| {
            editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({
                    "expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "post_process":post,
                }),
            )
        };
        let reply = set(
            &mut editor,
            json!({
                "color_lookup":{"texture":"grade-lut","strength":0.75},
                "film_grain":{"strength":0.3,"size":2},
                "chromatic_aberration":{"strength":0.4},
            }),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        let post = editor.session.scene().post_process.clone().unwrap();
        assert_eq!(post.color_lookup.texture.as_deref(), Some("grade-lut"));
        assert_eq!(post.color_lookup.strength, 0.75);
        assert_eq!(post.film_grain.strength, 0.3);
        assert_eq!(post.film_grain.size, 2.0);
        assert_eq!(post.chromatic_aberration.strength, 0.4);
        assert_eq!(
            reply["result"]["post_process"]["color_lookup"]["texture"],
            "grade-lut"
        );
        let revision = editor.session.revision();
        for (texture, message) in [
            (
                "photo",
                "Lookup table photo must be imported as Linear data.",
            ),
            (
                "square",
                "Lookup table square is 16x16; use a strip of 256x16, 1024x32 or 4096x64.",
            ),
            ("absent", "Lookup table absent is not imported."),
        ] {
            let reply = set(&mut editor, json!({"color_lookup":{"texture":texture}}));
            assert_eq!(reply["ok"], false, "{reply}");
            assert_eq!(reply["error"]["code"], "texture_unavailable", "{reply}");
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .unwrap()
                    .starts_with(message),
                "{reply}"
            );
            assert_eq!(editor.session.revision(), revision);
        }
        // The dialog lists only usable tables and keeps the new values.
        assert_eq!(
            editor.lookup_tables().keys().collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "no asset store: nothing to list"
        );
        let draft = PostProcessDraft::new(Some(post.clone()));
        assert_eq!(draft.lookup_texture.as_deref(), Some("grade-lut"));
        assert_eq!(draft.value(), Ok(Some(post)));
        let mut draft = draft;
        draft.grain_size = "9".into();
        assert_eq!(draft.value(), Err(Text::ScenePostInvalid));
    }

    #[test]
    fn mcp_and_the_dialog_set_motion_blur_and_refuse_out_of_range_values() {
        let (_directory, mut editor) = graded_workspace();
        let set = |editor: &mut ComponentWorkspace, post: serde_json::Value| {
            editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({
                    "expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "post_process":post,
                }),
            )
        };
        let reply = set(
            &mut editor,
            json!({"motion_blur":{"strength":0.5,"quality":"high"}}),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        let post = editor.session.scene().post_process.clone().unwrap();
        assert_eq!(
            post.motion_blur,
            MotionBlurSettings {
                strength: 0.5,
                quality: MotionBlurQuality::High
            }
        );
        assert_eq!(
            reply["result"]["post_process"]["motion_blur"],
            json!({"strength":0.5,"quality":"high"})
        );
        let revision = editor.session.revision();
        for bad in [
            json!({"motion_blur":{"strength":1.5}}),
            json!({"motion_blur":{"quality":"ultra"}}),
        ] {
            let reply = set(&mut editor, bad.clone());
            assert_eq!(reply["ok"], false, "{bad}: {reply}");
            assert_eq!(editor.session.revision(), revision);
        }
        // The dialog shows the values and gives them back unchanged.
        let draft = PostProcessDraft::new(Some(post.clone()));
        assert_eq!(draft.motion_strength, "0.5");
        assert_eq!(draft.motion_quality, MotionBlurQuality::High);
        assert_eq!(draft.value(), Ok(Some(post)));
        let mut draft = draft;
        draft.motion_strength = "2".into();
        assert_eq!(draft.value(), Err(Text::ScenePostInvalid));
    }

    #[test]
    fn an_unusable_lookup_table_warns_once_by_name() {
        let (directory, mut editor) = graded_workspace();
        let warnings = |editor: &ComponentWorkspace| {
            editor
                .console
                .entries()
                .filter(|entry| entry.text.starts_with("Lookup Table"))
                .map(|entry| entry.repeats)
                .sum::<u32>()
        };
        let mut post = PostProcess::default();
        post.color_lookup.texture = Some("square".into());
        editor
            .commit_display(
                editor.session.revision(),
                editor.session.scene().display,
                None,
                None,
                None,
                Some(post),
                None,
                None,
            )
            .unwrap();
        editor.warn_unusable_lookup_table();
        assert_eq!(warnings(&editor), 0, "nothing while assets load");
        editor.assets = Some(rot_assets::AssetStore::open(directory.path()).unwrap());
        for _ in 0..4 {
            editor.warn_unusable_lookup_table();
        }
        assert_eq!(warnings(&editor), 1);
        assert_eq!(
            editor.console.entries().last().unwrap().text,
            "Lookup Table square is 16x16; use a strip of 256x16, 1024x32 or 4096x64. \
             The image is not graded."
        );
        editor.textures.remove("square");
        editor.warn_unusable_lookup_table();
        assert_eq!(
            editor.console.entries().last().unwrap().text,
            "Lookup Table square is not imported. The image is not graded."
        );
        assert_eq!(warnings(&editor), 2);
    }

    /// P5B-149: MCP alone turns one object's shadow off, keeps it through a
    /// replace that omits it, and sets the Shadow Distance; each is one
    /// Undo step.
    #[test]
    fn mcp_turns_one_shadow_off_and_sets_the_shadow_distance() {
        use rot_scene::component_scene::{Component, ComponentInstance, Geometry, ObjectNode};
        use rot_scene::CastShadows;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::authored_empty("shadows")).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        for id in ["crate-a", "crate-b"] {
            scene.objects.push(ObjectNode {
                id: id.into(),
                name: id.into(),
                enabled: true,
                parent: None,
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                transform: Default::default(),
                components: vec![ComponentInstance {
                    id: format!("{id}-mesh"),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: CastShadows::On,
                        is_static: false,
                    },
                }],
            });
        }
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mode = |editor: &ComponentWorkspace, index: usize| {
            let id = ["crate-a", "crate-b"][index];
            let object = editor.session.scene().objects.iter().find(|o| o.id == id);
            match &object.unwrap().components[0].kind {
                Component::MeshRenderer { cast_shadows, .. } => *cast_shadows,
                _ => unreachable!(),
            }
        };
        let replace = |editor: &mut ComponentWorkspace, extra: serde_json::Value| {
            let mut component = json!({"id":"crate-a-mesh", "enabled":true, "type":"mesh_renderer",
                "geometry":{"type":"cube"}, "tint":[1.0, 0.5, 0.5, 1.0]});
            component
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            editor.ai_command(
                "scene",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":"replace", "object_id":"crate-a", "component":component}],
                }),
            )
        };
        let off = replace(&mut editor, json!({"cast_shadows":"off"}));
        assert_eq!(off["ok"], true, "{off}");
        assert_eq!(
            (mode(&editor, 0), mode(&editor, 1)),
            (CastShadows::Off, CastShadows::On)
        );
        // A replace that omits it keeps the setting, as it keeps LODs.
        let tint = replace(&mut editor, json!({"tint":[0.5, 0.5, 1.0, 1.0]}));
        assert_eq!(tint["ok"], true, "{tint}");
        assert_eq!(mode(&editor, 0), CastShadows::Off);
        let bad = replace(&mut editor, json!({"cast_shadows":"sometimes"}));
        assert!(bad["error"].is_object(), "{bad}");
        let inspected = editor.ai_command(
            "scene",
            "scene_components_inspect",
            &json!({"object_id":"crate-a", "component_id":"crate-a-mesh"}),
        );
        assert_eq!(
            inspected["result"]["component"]["cast_shadows"], "off",
            "{inspected}"
        );
        editor.command(Action::Undo);
        assert_eq!(mode(&editor, 0), CastShadows::Off);
        editor.command(Action::Undo);
        assert_eq!(
            mode(&editor, 0),
            CastShadows::On,
            "each edit is one Undo step"
        );
        editor.command(Action::Redo);
        editor.command(Action::Redo);

        let display = |editor: &mut ComponentWorkspace, value: serde_json::Value| {
            editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({"expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "shadow_distance":value}),
            )
        };
        for bad in [json!(0.5), json!(2000), json!("far")] {
            let refused = display(&mut editor, bad);
            assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
        }
        let set = display(&mut editor, json!(10.0));
        assert_eq!(set["ok"], true, "{set}");
        assert_eq!(set["result"]["shadow_distance"], json!(10.0));
        assert_eq!(editor.session.scene().shadow_distance, Some(10.0));
        assert_eq!(
            editor.preview.as_ref().unwrap().scene().shadow_distance,
            Some(10.0)
        );
        let cleared = display(&mut editor, serde_json::Value::Null);
        assert_eq!(
            cleared["result"]["shadow_distance"],
            serde_json::Value::Null
        );
        assert_eq!(editor.session.scene().shadow_distance, None);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().shadow_distance, Some(10.0));
    }
}
