//! Process-level VM tuning for runtime qualification builds.

use std::env;
use std::fmt::Display;

use mlua::state::{GcIncParams, GcMode};
use mlua::Lua;
use serde::Serialize;

use crate::{Diagnostic, DiagnosticCode, Phase};

const GC_VARIABLE: &str = "ROT_QUALIFICATION_GC";

/// Settings selected at VM construction, before Rot loads authored chunks.
#[derive(Debug, Serialize)]
pub struct QualificationTuning {
    gc: Collector,
    #[cfg(feature = "luau-experiment")]
    compiler_optimization_level: u8,
    #[cfg(feature = "luau-native-experiment")]
    native_inliner_enabled: bool,
    #[cfg(feature = "luau-native-experiment")]
    native_platform_supported: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "preset", rename_all = "snake_case")]
enum Collector {
    #[cfg(not(feature = "luau-experiment"))]
    Default,
    #[cfg(not(feature = "luau-experiment"))]
    Incremental,
    #[cfg(not(feature = "luau-experiment"))]
    Generational,
    #[cfg(feature = "luau-experiment")]
    Luau {
        name: &'static str,
        goal_percent: i32,
        step_multiplier_percent: i32,
        step_size_kib: i32,
    },
}

impl QualificationTuning {
    pub(super) fn apply(lua: &Lua) -> Result<Self, Diagnostic> {
        let gc = Collector::select(&setting(GC_VARIABLE, "default")?)?;

        #[cfg(feature = "luau-experiment")]
        let compiler_optimization_level = {
            const VARIABLE: &str = "ROT_QUALIFICATION_LUAU_OPT_LEVEL";
            match setting(VARIABLE, "1")?.as_str() {
                "1" => 1,
                "2" => 2,
                value => return Err(invalid_choice(VARIABLE, value, "1 or 2")),
            }
        };
        #[cfg(feature = "luau-native-experiment")]
        let native_inliner_enabled = {
            const VARIABLE: &str = "ROT_QUALIFICATION_LUAU_INLINER";
            match setting(VARIABLE, "off")?.as_str() {
                "on" => true,
                "off" => false,
                value => return Err(invalid_choice(VARIABLE, value, "on or off")),
            }
        };

        #[cfg(feature = "luau-native-experiment")]
        let native_platform_supported = Lua::jit_supported();
        #[cfg(feature = "luau-native-experiment")]
        if !native_platform_supported {
            return Err(Diagnostic::plain(
                DiagnosticCode::UnsupportedBackend,
                Phase::Setup,
                "Luau native code generation is unavailable on this platform",
            ));
        }

        gc.apply(lua)?;
        #[cfg(feature = "luau-experiment")]
        if compiler_optimization_level != 1 {
            lua.set_compiler(
                mlua::chunk::Compiler::new().set_optimization_level(compiler_optimization_level),
            );
        }
        #[cfg(feature = "luau-native-experiment")]
        if native_inliner_enabled {
            lua.set_jit_options(mlua::state::JitOptions::new().inliner(true));
        }

        Ok(Self {
            gc,
            #[cfg(feature = "luau-experiment")]
            compiler_optimization_level,
            #[cfg(feature = "luau-native-experiment")]
            native_inliner_enabled,
            #[cfg(feature = "luau-native-experiment")]
            native_platform_supported,
        })
    }
}

impl Collector {
    #[cfg(not(feature = "luau-experiment"))]
    fn select(preset: &str) -> Result<Self, Diagnostic> {
        match preset {
            "default" => Ok(Self::Default),
            "incremental" => Ok(Self::Incremental),
            "generational" => Ok(Self::Generational),
            value => Err(invalid_choice(
                GC_VARIABLE,
                value,
                "default, incremental, or generational",
            )),
        }
    }

    #[cfg(feature = "luau-experiment")]
    fn select(preset: &str) -> Result<Self, Diagnostic> {
        let (name, goal_percent, step_multiplier_percent, step_size_kib) = match preset {
            "default" => ("default", 200, 200, 1),
            "tight" => ("tight", 150, 250, 1),
            "relaxed" => ("relaxed", 250, 150, 2),
            value => {
                return Err(invalid_choice(
                    GC_VARIABLE,
                    value,
                    "default, tight, or relaxed",
                ))
            }
        };
        Ok(Self::Luau {
            name,
            goal_percent,
            step_multiplier_percent,
            step_size_kib,
        })
    }

    fn apply(self, lua: &Lua) -> Result<(), Diagnostic> {
        if !lua.gc_is_running() {
            return Err(Diagnostic::plain(
                DiagnosticCode::Runtime,
                Phase::Setup,
                "qualification expects a running script garbage collector",
            ));
        }

        #[cfg(not(feature = "luau-experiment"))]
        {
            let (mode, generational) = match self {
                Self::Default => return Ok(()),
                Self::Incremental => (GcMode::Incremental(GcIncParams::default()), false),
                Self::Generational => (
                    GcMode::Generational(mlua::state::GcGenParams::default()),
                    true,
                ),
            };
            lua.gc_set_mode(mode.clone());
            // mlua reports the previous mode. Reapplying the same mode checks the
            // result without loading a script or exposing collectgarbage to authors.
            if matches!(lua.gc_set_mode(mode), GcMode::Generational(_)) != generational {
                return Err(Diagnostic::plain(
                    DiagnosticCode::Runtime,
                    Phase::Setup,
                    "script garbage collector did not enter the qualification mode",
                ));
            }
        }

        #[cfg(feature = "luau-experiment")]
        {
            let Self::Luau {
                name,
                goal_percent,
                step_multiplier_percent,
                step_size_kib,
            } = self;
            if name != "default" {
                lua.gc_set_mode(GcMode::Incremental(
                    GcIncParams::default()
                        .goal(goal_percent)
                        .step_multiplier(step_multiplier_percent)
                        .step_size(step_size_kib),
                ));
            }
        }
        Ok(())
    }
}

fn setting(variable: &str, default: &str) -> Result<String, Diagnostic> {
    match env::var(variable) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.into()),
        Err(env::VarError::NotUnicode(_)) => Err(Diagnostic::plain(
            DiagnosticCode::InvalidLimits,
            Phase::Setup,
            &format!("{variable} must contain UTF-8"),
        )),
    }
}

fn invalid_choice(variable: &str, value: impl Display, choices: &str) -> Diagnostic {
    Diagnostic::plain(
        DiagnosticCode::InvalidLimits,
        Phase::Setup,
        &format!("{variable}={value} must be {choices}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "luau-experiment"))]
    #[test]
    fn collector_presets_switch_lua_modes() {
        let lua = Lua::new();
        Collector::select("generational")
            .unwrap()
            .apply(&lua)
            .unwrap();
        assert!(matches!(
            lua.gc_set_mode(GcMode::Generational(mlua::state::GcGenParams::default())),
            GcMode::Generational(_)
        ));
        Collector::select("incremental")
            .unwrap()
            .apply(&lua)
            .unwrap();
        assert!(matches!(
            lua.gc_set_mode(GcMode::Incremental(GcIncParams::default())),
            GcMode::Incremental(_)
        ));
    }

    #[cfg(feature = "luau-experiment")]
    #[test]
    fn collector_presets_preserve_running_luau_gc() {
        let lua = Lua::new();
        for preset in ["default", "tight", "relaxed"] {
            Collector::select(preset).unwrap().apply(&lua).unwrap();
            assert!(lua.gc_is_running());
        }
    }

    #[cfg(feature = "luau-native-experiment")]
    #[test]
    fn luau_probe_distinguishes_native_and_interpreted_callers() {
        assert!(Lua::jit_supported());
        let lua = Lua::new();
        assert_eq!(lua.custom_execution(0), None);
        let probe = lua
            .create_function(|lua, ()| {
                assert_eq!(lua.custom_execution(usize::MAX), None);
                Ok(lua.custom_execution(1).expect("script caller"))
            })
            .unwrap();
        let source = r#"--!native
            return function(probe)
                local installed, running = probe()
                return installed, running
            end
        "#;
        lua.enable_jit(false);
        let interpreted = lua.load(source).eval::<mlua::Function>().unwrap();
        assert_eq!(
            interpreted.call::<(bool, bool)>(probe.clone()).unwrap(),
            (false, false)
        );
        lua.enable_jit(true);
        let native = lua.load(source).eval::<mlua::Function>().unwrap();
        assert_eq!(native.call::<(bool, bool)>(probe).unwrap(), (true, true));
    }
}

/// Observed frames at real host calls during a separate verification run.
#[cfg(feature = "luau-experiment")]
#[derive(Clone, Copy, Default, Serialize)]
pub struct NativeExecutionCounts {
    pub interpreted: u64,
    pub native_code_inactive: u64,
    pub native_active: u64,
    pub missing_frame: u64,
}

#[cfg(feature = "luau-experiment")]
#[derive(Clone, Default)]
pub struct NativeExecutionProbe(std::rc::Rc<std::cell::Cell<[NativeExecutionCounts; 3]>>);

#[cfg(feature = "luau-experiment")]
const PROBED_HOST_CALLS: [&str; 3] = ["frame", "dt", "time_scale"];

#[cfg(feature = "luau-experiment")]
impl NativeExecutionProbe {
    pub fn counts(&self) -> std::collections::BTreeMap<&'static str, NativeExecutionCounts> {
        PROBED_HOST_CALLS.into_iter().zip(self.0.get()).collect()
    }

    fn observe(&self, index: usize, lua: &Lua) {
        let mut counts = self.0.get();
        let entry = &mut counts[index];
        match lua.custom_execution(1) {
            Some((_, true)) => entry.native_active += 1,
            Some((true, false)) => entry.native_code_inactive += 1,
            Some((false, false)) => entry.interpreted += 1,
            None => entry.missing_frame += 1,
        }
        self.0.set(counts);
    }
}

#[cfg(feature = "luau-experiment")]
impl crate::Engine {
    /// Installs wrappers on a disposable Engine before resetting the scene.
    /// Timed engines use the original host functions without a probe branch.
    #[doc(hidden)]
    pub fn install_native_execution_probe(&mut self) -> mlua::Result<NativeExecutionProbe> {
        let probe = NativeExecutionProbe::default();
        let lua = &self.lua;
        for (index, name) in PROBED_HOST_CALLS.into_iter().enumerate() {
            // These three host functions are shared in behavior across all host
            // table variants. Reuse one original function per name.
            let original = self
                .lua_host_table(false, false)
                .get::<mlua::Function>(name)?;
            let observer = probe.clone();
            let wrapped = lua.create_function(move |lua, ()| {
                observer.observe(index, lua);
                original.call::<mlua::Value>(())
            })?;
            for (kinematic, has_sound) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                self.lua_host_table(kinematic, has_sound)
                    .raw_set(name, &wrapped)?;
            }
        }
        Ok(probe)
    }
}

#[cfg(feature = "trusted-no-interrupt-experiment")]
impl crate::Engine {
    /// For the fixed, trusted qualification example only. This disables
    /// interruption inside authored code and must never be used on a project.
    #[doc(hidden)]
    pub fn omit_interrupt_for_trusted_qualification(&mut self) {
        self.lua.remove_interrupt();
        #[cfg(feature = "luau-default-deadline-experiment")]
        self.qualification_timeout.omit_automatic();
    }
}
