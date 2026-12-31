//! Simulate on GPU: which Particle System settings it takes, which it leaves
//! out, and what the Inspector, the Console and a build say about those.
use super::ParticleSystem;
use crate::component_scene::{Component, ComponentScene};

/// What Simulate on GPU does with one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnGpu {
    /// As on the CPU. Random values come from the same ranges, but each
    /// particle's own values differ from the CPU's.
    Same,
    /// It has an effect, but this differs.
    Differs(&'static str),
    /// It has no effect. The text is the name the Inspector gives it.
    LeftOut(&'static str),
}

/// Every setting a Particle System saves, and what the GPU does with it.
pub const GPU_SETTINGS: [(&str, OnGpu); 33] = [
    ("duration", OnGpu::Same),
    ("looping", OnGpu::Same),
    ("play_on_start", OnGpu::Same),
    (
        "max_particles",
        OnGpu::Differs(
            "A particle counts until the longest Start Lifetime has passed since its birth, \
             even when its own lifetime was shorter.",
        ),
    ),
    ("start_lifetime", OnGpu::Same),
    ("start_speed", OnGpu::Same),
    ("start_size", OnGpu::Same),
    ("start_color", OnGpu::Same),
    ("gravity_modifier", OnGpu::Same),
    ("drag", OnGpu::Same),
    ("force", OnGpu::Same),
    ("wind", OnGpu::Same),
    ("simulation_space", OnGpu::Same),
    ("emission_rate", OnGpu::Same),
    ("bursts", OnGpu::Same),
    ("shape", OnGpu::Same),
    ("color_over_lifetime", OnGpu::Same),
    ("size_over_lifetime", OnGpu::Same),
    ("size_curve", OnGpu::Same),
    ("texture", OnGpu::Same),
    ("blend", OnGpu::Same),
    ("collision", OnGpu::LeftOut("Collision")),
    ("sheet_columns", OnGpu::Same),
    ("sheet_rows", OnGpu::Same),
    ("sheet_mode", OnGpu::Same),
    ("sheet_frame_rate", OnGpu::Same),
    ("start_rotation", OnGpu::Same),
    ("spin", OnGpu::Same),
    ("random_spin_direction", OnGpu::Same),
    ("trail", OnGpu::LeftOut("Trails")),
    ("noise", OnGpu::Same),
    ("sub_emitters", OnGpu::LeftOut("Sub Emitters")),
    ("mesh", OnGpu::LeftOut("Render As Mesh")),
];

impl ParticleSystem {
    /// The settings in use that Simulate on GPU leaves out, by the names the
    /// Inspector gives them. Empty while the switch is off.
    pub fn left_out_on_gpu(&self) -> Vec<&'static str> {
        if !self.simulate_on_gpu {
            return Vec::new();
        }
        let used = |setting: &str| match setting {
            "collision" => self.collision.is_some(),
            "trail" => self.trail.is_some(),
            "sub_emitters" => !self.sub_emitters.is_empty(),
            "mesh" => self.mesh.is_some(),
            _ => false,
        };
        GPU_SETTINGS
            .iter()
            .filter_map(|(setting, on_gpu)| match on_gpu {
                OnGpu::LeftOut(name) if used(setting) => Some(*name),
                _ => None,
            })
            .collect()
    }
}

/// What Simulate on GPU leaves out of a scene, one line for each Particle
/// System: settings of its own, and sub emitters elsewhere that aim at it.
/// Each line comes with the ID of the component it is about.
pub fn gpu_warnings(scene: &ComponentScene) -> Vec<(&str, String)> {
    let systems = || {
        scene.objects.iter().flat_map(|object| {
            object.components.iter().filter_map(move |component| {
                match (&component.kind, component.enabled) {
                    (Component::ParticleSystem(system), true) => Some((object, component, system)),
                    _ => None,
                }
            })
        })
    };
    let mut warnings = Vec::new();
    for (object, component, system) in systems() {
        let left_out = system.left_out_on_gpu();
        if !left_out.is_empty() {
            warnings.push((
                component.id.as_str(),
                format!(
                    "{}: Simulate on GPU leaves out {}.",
                    object.name,
                    left_out.join(", ")
                ),
            ));
        }
        if system.simulate_on_gpu {
            // Its own sub emitters are in the line above.
            continue;
        }
        for sub in &system.sub_emitters {
            // A sub emitter fires its target object's first enabled system.
            let target = systems().find(|(object, ..)| object.id == sub.target);
            let Some((target, _, _)) = target.filter(|(.., target)| target.simulate_on_gpu) else {
                continue;
            };
            let line = format!(
                "{}: Sub Emitters cannot fire {}, which simulates on the GPU.",
                object.name, target.name
            );
            if !warnings.iter().any(|(_, known)| *known == line) {
                warnings.push((component.id.as_str(), line));
            }
        }
    }
    warnings
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
