//! Named build configurations: Scenes in Build, format, Development Build and
//! an output folder under a name. The project's own settings are the one
//! called Default and stay in the fields they always had; this holds the
//! others, the choice, and Default's output folder. A project that uses none
//! of it keeps its file bytes.
use super::{
    checked_scenes, output_folder, validate_filename, BuildFormat, BuildPreferences, Observation,
    ProjectDirectory, Startup, CHANGED, MAX_BUILD_SCENES,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(crate) const DEFAULT_CONFIGURATION: &str = "Default";
/// Counts Default.
pub(crate) const MAX_CONFIGURATIONS: usize = 16;
pub(crate) const MAX_CONFIGURATION_NAME: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Configurations {
    /// The one Build and Play use. Absent for Default.
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen: Option<String>,
    /// Default's output folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    list: Vec<Configuration>,
}

/// One named configuration. The first scene starts the game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Configuration {
    name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scenes: Vec<Startup>,
    #[serde(default, skip_serializing_if = "BuildFormat::is_folder")]
    format: BuildFormat,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    development: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

impl<'de> Deserialize<'de> for Configurations {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Saved {
            chosen: Option<String>,
            output: Option<String>,
            #[serde(default)]
            list: Vec<Configuration>,
        }
        let Saved {
            chosen,
            output,
            list,
        } = Saved::deserialize(deserializer)?;
        let saved = Self {
            chosen: chosen.filter(|name| !same_name(name, DEFAULT_CONFIGURATION)),
            output,
            list,
        };
        saved.check().map_err(serde::de::Error::custom)?;
        Ok(saved)
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Configuration {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn preferences(&self) -> BuildPreferences {
        BuildPreferences {
            format: self.format,
            development: self.development,
        }
    }

    pub(super) fn scenes(&self) -> Result<Vec<Startup>, String> {
        checked_scenes(self.scenes.clone())
            .map_err(|reason| format!("Configuration {}: {reason}", self.name))
    }
}

impl Configurations {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Bounds and names. Scenes and folders are checked where they are used,
    /// so a file from another system still opens.
    fn check(&self) -> Result<(), String> {
        if self.list.len() >= MAX_CONFIGURATIONS {
            return Err(format!(
                "A project has at most {MAX_CONFIGURATIONS} build configurations."
            ));
        }
        for (index, one) in self.list.iter().enumerate() {
            check_name(&one.name)?;
            if self.list[..index]
                .iter()
                .any(|other| same_name(&other.name, &one.name))
            {
                return Err(format!("There is already a configuration {}.", one.name));
            }
            if one.scenes.len() > MAX_BUILD_SCENES {
                return Err("Scenes in Build can contain at most 4096 scenes.".into());
            }
        }
        Ok(())
    }

    /// Every name, Default first.
    pub(crate) fn names(&self) -> Vec<&str> {
        std::iter::once(DEFAULT_CONFIGURATION)
            .chain(self.list.iter().map(Configuration::name))
            .collect()
    }

    /// The chosen configuration, or `None` for Default. A choice that is no
    /// longer in the list, as after a merge, is Default.
    pub(crate) fn chosen(&self) -> Option<&Configuration> {
        self.get(self.chosen.as_deref()?)
    }

    /// A choice the list does not have.
    pub(crate) fn missing_choice(&self) -> Option<&str> {
        self.chosen
            .as_deref()
            .filter(|name| self.get(name).is_none())
    }

    fn get(&self, name: &str) -> Option<&Configuration> {
        self.list.iter().find(|one| same_name(&one.name, name))
    }

    fn get_mut(&mut self, name: &str) -> Result<&mut Configuration, String> {
        self.list
            .iter_mut()
            .find(|one| same_name(&one.name, name))
            .ok_or_else(|| format!("There is no configuration {name}."))
    }

    /// The configuration a person named, or `None` for Default. An unknown
    /// name's error lists the ones there are.
    pub(crate) fn find(&self, name: &str) -> Result<Option<&Configuration>, String> {
        if same_name(name, DEFAULT_CONFIGURATION) {
            return Ok(None);
        }
        self.get(name).map(Some).ok_or_else(|| {
            format!(
                "There is no configuration {name}. The project has: {}.",
                self.names().join(", ")
            )
        })
    }

    pub(crate) fn output(&self, name: Option<&str>) -> Option<&str> {
        match name {
            Some(name) => self.get(name)?.output.as_deref(),
            None => self.output.as_deref(),
        }
    }

    /// Another configuration that builds to the same folder as `name`.
    pub(crate) fn shares_output(&self, name: Option<&str>) -> Option<&str> {
        let output = self.output(name)?;
        let same = |other: Option<&str>| {
            self.output(other)
                .is_some_and(|other| same_name(other, output))
        };
        if name.is_some() && same(None) {
            return Some(DEFAULT_CONFIGURATION);
        }
        self.list
            .iter()
            .map(Configuration::name)
            .find(|other| name.is_none_or(|name| !same_name(name, other)) && same(Some(other)))
    }

    pub(super) fn scene_files(&self) -> impl Iterator<Item = &str> {
        self.list
            .iter()
            .flat_map(|one| one.scenes.iter().map(|scene| scene.file.as_str()))
    }

    // Each edit returns the whole new value, which is published as one step.

    pub(crate) fn choose(&self, name: Option<&str>) -> Result<Self, String> {
        let mut next = self.clone();
        next.chosen = match name {
            Some(name) => Some(next.get_mut(name)?.name.clone()),
            None => None,
        };
        Ok(next)
    }

    fn with_new(&self, one: Configuration) -> Result<Self, String> {
        let mut next = self.clone();
        next.chosen = Some(one.name.clone());
        next.list.push(one);
        next.check()?;
        Ok(next)
    }

    /// Add one with the given scenes and choose it.
    pub(crate) fn add(&self, scenes: Vec<(String, String)>) -> Result<Self, String> {
        let name = (self.list.len() + 2..)
            .map(|number| format!("Configuration {number}"))
            .find(|name| self.get(name).is_none())
            .expect("a free number");
        self.with_new(Configuration {
            name,
            scenes: entries(scenes),
            format: BuildFormat::Folder,
            development: false,
            output: None,
        })
    }

    /// Copy one, and choose the copy. The output folder is not copied: two
    /// configurations that build to one folder get in each other's way.
    pub(crate) fn duplicate(
        &self,
        name: Option<&str>,
        scenes: Vec<(String, String)>,
        options: BuildPreferences,
    ) -> Result<Self, String> {
        let base = name.unwrap_or(DEFAULT_CONFIGURATION);
        let copy = (1..)
            .map(|number| {
                let suffix = if number == 1 {
                    " Copy".to_owned()
                } else {
                    format!(" Copy {number}")
                };
                let kept: String = base
                    .chars()
                    .take(MAX_CONFIGURATION_NAME - suffix.chars().count())
                    .collect();
                format!("{}{suffix}", kept.trim_end())
            })
            .find(|name| self.get(name).is_none())
            .expect("a free name");
        self.with_new(Configuration {
            name: copy,
            scenes: entries(scenes),
            format: options.format,
            development: options.development,
            output: None,
        })
    }

    pub(crate) fn rename(&self, name: &str, to: &str) -> Result<Self, String> {
        let mut next = self.clone();
        let to = to.trim();
        let chosen = next
            .chosen
            .as_deref()
            .is_some_and(|chosen| same_name(chosen, name));
        next.get_mut(name)?.name = to.to_owned();
        if chosen {
            next.chosen = Some(to.to_owned());
        }
        next.check()?;
        Ok(next)
    }

    /// Remove one. Deleting the chosen one chooses Default.
    pub(crate) fn delete(&self, name: &str) -> Result<Self, String> {
        let mut next = self.clone();
        next.get_mut(name)?;
        next.list.retain(|one| !same_name(&one.name, name));
        if next.missing_choice().is_some() {
            next.chosen = None;
        }
        Ok(next)
    }

    pub(crate) fn with_output(
        &self,
        name: Option<&str>,
        output: Option<String>,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        match name {
            Some(name) => next.get_mut(name)?.output = output,
            None => next.output = output,
        }
        Ok(next)
    }

    pub(crate) fn with_options(
        &self,
        name: &str,
        options: BuildPreferences,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        let one = next.get_mut(name)?;
        one.format = options.format;
        one.development = options.development;
        Ok(next)
    }

    pub(crate) fn with_scenes(
        &self,
        name: &str,
        scenes: Vec<(String, String)>,
    ) -> Result<Self, String> {
        let scenes = checked_scenes(entries(scenes))?;
        let mut next = self.clone();
        next.get_mut(name)?.scenes = scenes;
        Ok(next)
    }
}

fn entries(scenes: Vec<(String, String)>) -> Vec<Startup> {
    scenes
        .into_iter()
        .map(|(file, scene_id)| Startup { file, scene_id })
        .collect()
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim() != name {
        return Err("Enter a configuration name without spaces around it.".into());
    }
    if name.chars().count() > MAX_CONFIGURATION_NAME || name.chars().any(char::is_control) {
        return Err(format!(
            "A configuration name has at most {MAX_CONFIGURATION_NAME} characters on one line."
        ));
    }
    if name.starts_with('-') {
        return Err("A configuration name can't start with a dash.".into());
    }
    if same_name(name, DEFAULT_CONFIGURATION) {
        return Err("Default is the project's own configuration. Use another name.".into());
    }
    Ok(())
}

impl ProjectDirectory {
    /// The project as Build and Play see it: through its chosen configuration.
    pub(crate) fn observe_chosen(&self) -> Result<Observation, String> {
        let observed = self.observe()?;
        // Unreadable settings carry their own error in the observation.
        let chosen = observed
            .configurations()
            .ok()
            .and_then(|all| all.chosen().cloned());
        Ok(observed.with_configuration(chosen))
    }
}

impl Observation {
    /// Scenes in Build of the project's own settings.
    pub(crate) fn default_scenes(&self) -> Result<Vec<(String, String)>, String> {
        let scenes = self.settings_value()?.into_play_scenes()?;
        Ok(scenes.into_iter().map(|s| (s.file, s.scene_id)).collect())
    }

    pub(crate) fn configurations(&self) -> Result<Configurations, String> {
        Ok(self.settings_value()?.configurations)
    }

    /// The configuration this observation looks through; `None` is Default.
    pub(crate) fn configuration(&self) -> Option<&Configuration> {
        self.configuration.as_ref()
    }

    /// Look at the project through a named configuration: its scenes replace
    /// Scenes in Build and the Startup Scene. The Start Transition stays when
    /// the configuration starts at the same scene and has the destination.
    pub(crate) fn with_configuration(mut self, one: Option<Configuration>) -> Self {
        let Some(one) = one else { return self };
        let first = one.scenes().and_then(|scenes| {
            scenes.first().cloned().ok_or_else(|| {
                format!(
                    "Configuration {} has no scenes. Add one in Project Settings.",
                    one.name
                )
            })
        });
        let same_start = first
            .as_ref()
            .is_ok_and(|first| self.startup_locator.as_ref() == Some(first));
        self.transition = self
            .transition
            .take()
            .filter(|(route, _)| same_start && one.scenes[1..].contains(&route.target_scene));
        self.startup_locator = first.as_ref().ok().cloned();
        self.target = first.and_then(|startup| {
            let stamp = self
                .child_stamp(&startup.file)
                .map_err(|reason| missing_scene(&one, &startup.file, &reason))?;
            Ok(Some((startup, stamp)))
        });
        self.configuration = Some(one);
        self
    }

    pub(super) fn scene_error(&self, file: &str, reason: String) -> String {
        match &self.configuration {
            Some(one) => missing_scene(one, file, &reason),
            None => reason,
        }
    }

    /// Whether a listed scene's file is there, for the page's mark.
    pub(crate) fn has_scene_file(&self, file: &str) -> bool {
        validate_filename(file).is_ok() && self.child_stamp(file).is_ok()
    }

    /// The output folder of the configuration looked through, if it has one.
    pub(crate) fn output_folder(&self) -> Result<Option<PathBuf>, String> {
        self.configurations()?
            .output(self.configuration().map(Configuration::name))
            .map(|stored| output_folder::resolve(&self.root, stored))
            .transpose()
    }

    /// Text a person typed, as the project file keeps it.
    pub(crate) fn stored_output(&self, typed: &str) -> Result<Option<String>, String> {
        output_folder::store(&self.root, typed)
    }

    pub(crate) fn replace_configurations(
        &self,
        expected: &Configurations,
        after: &Configurations,
    ) -> Result<(), String> {
        after.check()?;
        self.with_lock(|| {
            self.verify_settings()?;
            let mut settings = self.settings_value()?;
            if settings.configurations != *expected {
                return Err(CHANGED.into());
            }
            if expected == after {
                return Ok(());
            }
            settings.configurations = after.clone();
            self.publish_settings(&settings)
        })
    }
}

fn missing_scene(one: &Configuration, file: &str, reason: &str) -> String {
    format!(
        "Configuration {}: scene {file} can't be read. {reason}",
        one.name
    )
}

#[cfg(test)]
mod tests;
