//! Bounded, caller-owned display shaders for the Vulkan composite.
use std::{sync::Arc, thread};

use eframe::egui;

use wgpu::naga::{
    self, BinaryOperator, Expression, Literal, MathFunction, Scalar, ScalarKind, Span, Statement,
    TypeInner, UnaryOperator, VectorSize,
};

use crate::{
    camera_presentation::composite_pipeline, shader_check, shader_variant, Resources, ShadingMode,
    COLOR,
};

use rot_scene::validate_screen_color_size;

#[cfg(test)]
use crate::MAX_SCREEN_COLOR_BYTES;
const MAX_EXPRESSIONS: usize = 1024;
// Naga recursively lowers left-associative chains. Make room for the largest
// chain that can fit in the source bound, including in debug builds.
const COMPILER_STACK_BYTES: usize = 64 * 1024 * 1024;
const HOOK: &str = "// Screen color effect";

/// An immutable effect for the renderer that prepared it. Clone to share across views.
#[derive(Clone, Debug)]
pub struct PreparedScreenColor(Arc<Pipelines>);

/// The host and region pipelines of one composite module.
type Variant = (wgpu::RenderPipeline, wgpu::RenderPipeline);

#[derive(Debug)]
struct Pipelines {
    /// The effect's composite; at one sample when it reads depth.
    plain: Variant,
    /// An effect that reads depth, for a view drawn with MSAA.
    multisampled: Option<Variant>,
    /// The validated function, for the post effects variant.
    function: String,
    /// Whether the function takes `time` as its third argument.
    timed: bool,
    /// Whether it calls `scene_depth` or `scene_position`, so it binds the
    /// view's depth after the composite's bind groups.
    depth: bool,
    format: wgpu::TextureFormat,
    /// The same effect in the post effects composite, at one sample and
    /// under MSAA, made the first time a view with an effect on draws it;
    /// `None` if that failed.
    extras: [std::sync::OnceLock<Option<Variant>>; 2],
}

/// The layouts an effect's pipelines are made with.
#[derive(Clone)]
pub(super) struct Layouts {
    pub(super) composite: wgpu::BindGroupLayout,
    pub(super) depth: crate::screen_depth::Layouts,
}

/// The composite source with the screen colour function in its hook. A
/// function that takes `time` reads the seconds from the display uniform,
/// and one that calls `scene_color` gets the engine's tap.
#[cfg(test)]
fn compose(composite: &str, function: &str, timed: bool) -> String {
    compose_with(composite, function, timed, None)
}

/// [`compose`], with the depth functions when `depth` names whether the
/// view's depth is multisampled and the bind group it sits in.
fn compose_with(
    composite: &str,
    function: &str,
    timed: bool,
    depth: Option<(bool, u32)>,
) -> String {
    let (before, after) = composite
        .split_once(HOOK)
        .expect("composite has a screen color hook");
    let call = if timed {
        "screen_color(rgb, uv, display.effect.x)"
    } else {
        "screen_color(rgb, uv)"
    };
    let mut composed =
        format!("{before}rgb = clamp({call}, vec3<f32>(0.0), vec3<f32>(1.0));{after}\n{function}");
    if function.contains(SCENE_COLOR_EMITTED) {
        // The post effects variant looks up its colour table before the
        // effect, so each tap does too.
        let lookup = composite.contains("fn rot_post_lookup(");
        composed.push_str(&format!(
            "
// The tone-mapped scene colour at `uv`, held to the image's edge texels.
fn {SCENE_COLOR_EMITTED}(uv: vec2<f32>) -> vec3<f32> {{
    let half_texel = display.grading_b.yz * 0.5;
    let at = clamp(uv, half_texel, vec2<f32>(1.0) - half_texel);
    let rgb = clamp(grade_and_tonemap(at), vec3<f32>(0.0), vec3<f32>(1.0));
    return {};
}}
",
            if lookup {
                "rot_post_lookup(rgb)"
            } else {
                "rgb"
            }
        ));
    }
    if let Some((multisampled, group)) = depth {
        composed.push_str(&crate::screen_depth::wgsl(multisampled, group));
    }
    composed
}

/// What `scene_color` is called in the engine module.
const SCENE_COLOR_EMITTED: &str = "rot_scene_color";

/// Calls of `scene_color` one screen colour shader may make.
pub const MAX_SCENE_COLOR_CALLS: usize = 16;

const SCENE_COLOR: Builtin = Builtin {
    name: "scene_color",
    emitted: SCENE_COLOR_EMITTED,
    stub: "fn scene_color(uv: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(uv, 0.0);
}",
    pure: false,
};

/// The distance from the camera, in metres, of what is drawn at a point.
const SCENE_DEPTH: Builtin = Builtin {
    name: "scene_depth",
    emitted: "rot_scene_depth",
    stub: "fn scene_depth(uv: vec2<f32>) -> f32 {
    return uv.x;
}",
    pure: false,
};

/// The world position of what is drawn at a point.
const SCENE_POSITION: Builtin = Builtin {
    name: "scene_position",
    emitted: "rot_scene_position",
    stub: "fn scene_position(uv: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(uv, 0.0);
}",
    pure: false,
};

/// The engine functions a screen colour shader may call, in the order
/// their stubs follow the source.
const SCREEN_BUILTINS: [Builtin; 3] = [SCENE_COLOR, SCENE_DEPTH, SCENE_POSITION];

/// Compile a candidate without changing any active view. Can run on a worker:
/// the renderer is locked only long enough to clone its composite layouts.
pub fn prepare_screen_color(
    render: &eframe::egui_wgpu::RenderState,
    source: &str,
) -> Result<PreparedScreenColor, String> {
    let layouts = {
        let renderer = render.renderer.read();
        let shared = &renderer
            .callback_resources
            .get::<Resources>()
            .ok_or("scene renderer is not installed")?
            .shared;
        Layouts {
            composite: shared.composite_layout.clone(),
            depth: shared.screen_depth.clone(),
        }
    };
    PreparedScreenColor::with_layouts(&render.device, &layouts, render.target_format, source)
}

impl PreparedScreenColor {
    /// An effect that does not read depth, made with the composite layout
    /// alone.
    #[cfg(test)]
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Result<Self, String> {
        with_shader_stack(source, || {
            Self::compile(device, layout, None, format, source)
        })
    }

    pub(super) fn with_layouts(
        device: &wgpu::Device,
        layouts: &Layouts,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Result<Self, String> {
        with_shader_stack(source, || {
            Self::compile(
                device,
                &layouts.composite,
                Some(&layouts.depth),
                format,
                source,
            )
        })
    }

    /// Whether the effect reads the seconds of game time, so the frames
    /// that draw it must follow the clock.
    pub fn uses_time(&self) -> bool {
        self.0.timed
    }

    /// Whether the effect reads the view's depth, so the view keeps its
    /// depth for the composite and binds it.
    pub fn uses_depth(&self) -> bool {
        self.0.depth
    }

    fn compile(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        depth_layouts: Option<&crate::screen_depth::Layouts>,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Result<Self, String> {
        let checked = checked_function(source)?;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let variant = |multisampled: bool| -> Result<Variant, String> {
            let depth = if checked.depth {
                let layouts = depth_layouts.ok_or("the renderer offers no scene depth")?;
                Some(layouts.get(multisampled))
            } else {
                None
            };
            let composite = compose_with(
                include_str!("composite.wgsl"),
                &checked.function,
                checked.timed,
                depth.map(|_| (multisampled, 1)),
            );
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("screen color composite"),
                source: wgpu::ShaderSource::Wgsl(composite.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("screen color composite layout"),
                bind_group_layouts: &[Some(layout), depth],
                immediate_size: 0,
            });
            let entry = if format.is_srgb() {
                "fs_display"
            } else {
                "fs_display_gamma"
            };
            let host = composite_pipeline(device, &shader, entry, format, Some(&layout));
            let region = if format == COLOR {
                host.clone()
            } else {
                composite_pipeline(device, &shader, "fs_display", COLOR, Some(&layout))
            };
            Ok((host, region))
        };
        let plain = variant(false);
        let multisampled = checked.depth.then(|| variant(true));
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(format!("screen color shader rejected: {error}"));
        }
        Ok(Self(Arc::new(Pipelines {
            plain: plain?,
            multisampled: multisampled.transpose()?,
            function: checked.function,
            timed: checked.timed,
            depth: checked.depth,
            format,
            extras: Default::default(),
        })))
    }

    /// Make this effect's post effects pipelines once, before a view with
    /// an effect on draws it.
    pub(super) fn ensure_extras(
        &self,
        device: &wgpu::Device,
        shared: &crate::post_extras::Shared,
        composite_layout: &wgpu::BindGroupLayout,
        depth_layouts: &crate::screen_depth::Layouts,
        multisampled: bool,
    ) {
        let multisampled = multisampled && self.0.depth;
        self.0.extras[usize::from(multisampled)].get_or_init(|| {
            let composite = compose_with(
                &crate::post_extras::source(include_str!("composite.wgsl")),
                &self.0.function,
                self.0.timed,
                self.0.depth.then_some((multisampled, 2)),
            );
            on_compiler_stack(|| {
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("screen color post effects composite"),
                    source: wgpu::ShaderSource::Wgsl(composite.into()),
                });
                let with_depth;
                let layout = if self.0.depth {
                    with_depth = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("screen color post effects depth layout"),
                        bind_group_layouts: &[
                            Some(composite_layout),
                            Some(&shared.layout),
                            Some(depth_layouts.get(multisampled)),
                        ],
                        immediate_size: 0,
                    });
                    &with_depth
                } else {
                    &shared.pipeline_layout
                };
                let pipelines =
                    crate::post_extras::pipelines(device, &shader, layout, self.0.format);
                match pollster::block_on(scope.pop()) {
                    Some(error) => Err(error.to_string()),
                    None => Ok(pipelines),
                }
            })
            .ok()
        });
    }

    /// The post effects host and region pipelines, once made.
    pub(super) fn extras(&self, multisampled: bool) -> Option<&Variant> {
        self.0.extras[usize::from(multisampled && self.0.depth)]
            .get()
            .and_then(Option::as_ref)
    }

    fn variant(&self, multisampled: bool) -> &Variant {
        match &self.0.multisampled {
            Some(variant) if multisampled => variant,
            _ => &self.0.plain,
        }
    }

    pub(super) fn host(&self, multisampled: bool) -> &wgpu::RenderPipeline {
        &self.variant(multisampled).0
    }

    pub(super) fn region(&self, multisampled: bool) -> &wgpu::RenderPipeline {
        &self.variant(multisampled).1
    }
}

pub(super) fn for_lit(
    mode: ShadingMode,
    effect: Option<&PreparedScreenColor>,
) -> Option<&PreparedScreenColor> {
    if mode == ShadingMode::Lit {
        effect
    } else {
        None
    }
}

pub(super) fn same(a: Option<&PreparedScreenColor>, b: Option<&PreparedScreenColor>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0),
        (None, None) => true,
        _ => false,
    }
}

pub(super) fn located(label: &str, source: &str, span: Span, error: &str) -> String {
    let location = span.location(source);
    format!(
        "{label} at {}:{}: {error}",
        location.line_number, location.line_position
    )
}

/// A parse error that names a function calling itself, directly or
/// through others, as a located refusal.
fn recursion(label: &str, source: &str, error: &naga::front::wgsl::ParseError) -> Option<String> {
    let message = error.message();
    let cyclic = message.ends_with("is cyclic");
    if !(cyclic || message.ends_with("is recursive")) {
        return None;
    }
    let name = message.split('`').nth(1)?;
    let location = error.location(source)?;
    let through = if cyclic {
        " through another helper"
    } else {
        ""
    };
    Some(format!(
        "{label} at {}:{}: recursion is not allowed: {name} calls itself{through}",
        location.line_number, location.line_position
    ))
}

/// The one function a creator may write for a hook.
pub(super) struct Contract {
    /// The function's name in authored source.
    pub name: &'static str,
    /// Its name in the engine module, when different.
    pub emitted: &'static str,
    /// How messages refer to the source.
    pub label: &'static str,
    pub signature: &'static str,
    /// Each accepted list of argument types.
    pub arguments: &'static [&'static [Argument]],
    pub result: Argument,
    /// Whether the function may call the engine's functions. One that runs
    /// on vertices may not: they read textures and the fragment's place.
    pub engine_calls: bool,
}

/// The type of one argument a contract accepts.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Argument {
    /// An f32.
    Scalar,
    /// A vector of f32.
    Vector(VectorSize),
}

impl Argument {
    /// How WGSL spells the type.
    pub(super) fn wgsl(self) -> &'static str {
        match self {
            Self::Scalar => "f32",
            Self::Vector(VectorSize::Bi) => "vec2<f32>",
            Self::Vector(VectorSize::Tri) => "vec3<f32>",
            Self::Vector(VectorSize::Quad) => "vec4<f32>",
        }
    }
}

const SCREEN_COLOR: Contract = Contract {
    name: "screen_color",
    emitted: "screen_color",
    label: "screen color shader",
    signature: "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>[, time: f32]) -> vec3<f32>",
    arguments: &[
        &[
            Argument::Vector(VectorSize::Tri),
            Argument::Vector(VectorSize::Bi),
        ],
        &[
            Argument::Vector(VectorSize::Tri),
            Argument::Vector(VectorSize::Bi),
            Argument::Scalar,
        ],
    ],
    result: Argument::Vector(VectorSize::Tri),
    engine_calls: true,
};

// Naga's IR omits directives such as enable and declarations such as
// const_assert after evaluating them. Require only WGSL trivia around the
// one parsed function span so even such declarations are rejected.
pub(super) fn skip_trivia(mut source: &str) -> &str {
    loop {
        source = source.trim_start();
        if let Some(comment) = source.strip_prefix("//") {
            source = comment
                .find(['\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}'])
                .map_or("", |end| &comment[end..]);
        } else if let Some(comment) = source.strip_prefix("/*") {
            let mut depth = 1;
            source = comment;
            while let Some(index) = source.find(['/', '*']) {
                source = &source[index..];
                if let Some(rest) = source.strip_prefix("/*") {
                    depth += 1;
                    source = rest;
                } else if let Some(rest) = source.strip_prefix("*/") {
                    depth -= 1;
                    source = rest;
                    if depth == 0 {
                        break;
                    }
                } else {
                    source = &source[1..];
                }
            }
            if depth != 0 {
                return source;
            }
        } else {
            return source;
        }
    }
}

fn only_let_and_return(mut source: &str) -> bool {
    while let Some(index) = source.find(['{', '}', ';', '/']) {
        source = &source[index..];
        if source.starts_with("//") || source.starts_with("/*") {
            source = skip_trivia(source);
            continue;
        }
        let boundary = source.as_bytes()[0];
        source = &source[1..];
        if boundary == b'{' || boundary == b';' {
            source = skip_trivia(source);
            let keyword = source
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next();
            if !matches!(keyword, Some("let" | "return")) && !source.starts_with('}') {
                return false;
            }
        }
    }
    true
}

fn with_shader_stack<T: Send>(
    source: &str,
    compile: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    validate_screen_color_size(source).map_err(|error| error.to_string())?;
    on_compiler_stack(compile)
}

/// Run a compile on a thread with room for Naga's recursion.
pub(super) fn on_compiler_stack<T: Send>(
    compile: impl FnOnce() -> Result<T, String> + Send,
) -> Result<T, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .stack_size(COMPILER_STACK_BYTES)
            .spawn_scoped(scope, compile)
            .map_err(|error| format!("could not start screen color compiler: {error}"))?
            .join()
            .map_err(|_| "screen color compiler stopped unexpectedly".to_string())?
    })
}

/// Validate source without a renderer, including the compiler stack guard.
pub fn validate_screen_color(source: &str) -> Result<(), String> {
    with_shader_stack(source, || checked_function(source).map(drop))
}

/// The function a screen colour source re-emits, for tests that pin it.
#[cfg(test)]
pub(crate) fn emitted_screen_color(source: &str) -> Result<String, String> {
    with_shader_stack(source, || checked_function(source)).map(|checked| checked.function)
}

/// A checked screen colour source.
struct Validated {
    function: String,
    /// Whether it takes `time`.
    timed: bool,
    /// Whether it calls `scene_depth` or `scene_position`.
    depth: bool,
}

/// The checked function and whether it takes `time`.
#[cfg(test)]
fn validated_function(source: &str) -> Result<(String, bool), String> {
    checked_function(source).map(|checked| (checked.function, checked.timed))
}

/// The checked function, whether it takes `time` and whether it reads
/// depth. An engine function is offered only to a source that names it, so
/// one that names none checks and emits as it did before they existed.
fn checked_function(source: &str) -> Result<Validated, String> {
    let builtins: Vec<Builtin> = SCREEN_BUILTINS
        .into_iter()
        .filter(|builtin| source.contains(builtin.name))
        .collect();
    let extras = Extras {
        builtins: &builtins,
        max_parameters: 0,
        structured: false,
        variant: None,
    };
    let checked = validated_set_with(
        source,
        SCREEN_COLOR.label,
        std::slice::from_ref(&SCREEN_COLOR),
        &extras,
    )?;
    let depth = checked
        .called
        .iter()
        .any(|&name| name == SCENE_DEPTH.name || name == SCENE_POSITION.name);
    if checked.calls > MAX_SCENE_COLOR_CALLS {
        if !depth {
            return Err(format!(
                "{} calls scene_color {} times; at most {MAX_SCENE_COLOR_CALLS}",
                SCREEN_COLOR.label, checked.calls
            ));
        }
        // With the depth functions the refusal names the first call over.
        return Err(located(
            SCREEN_COLOR.label,
            source,
            checked.call_spans[MAX_SCENE_COLOR_CALLS],
            &format!(
                "call {} of scene_color, scene_depth and scene_position; at most {MAX_SCENE_COLOR_CALLS} in all",
                MAX_SCENE_COLOR_CALLS + 1
            ),
        ));
    }
    let form = checked.forms[0].expect("the only contract matched");
    Ok(Validated {
        function: checked.functions,
        timed: form == 1,
        depth,
    })
}

/// A function the engine supplies that authored functions may call. Its
/// stub stands in while the source is checked; the emitted text calls
/// `emitted`, which the engine module defines.
#[derive(Clone, Copy)]
pub(super) struct Builtin {
    pub(super) name: &'static str,
    pub(super) emitted: &'static str,
    /// A whole WGSL function named `name` with the real signature.
    pub(super) stub: &'static str,
    /// Arithmetic on its arguments alone, with no view, texture or other
    /// state, so a contract without engine calls may still call it.
    pub(super) pure: bool,
}

/// What a source may use beyond its contracts' own arguments.
pub(super) struct Extras<'a> {
    /// Engine functions the source may call.
    pub(super) builtins: &'a [Builtin],
    /// How many distinct named parameters may follow a contract's own
    /// arguments; 0 allows none, so a function must match a form exactly.
    pub(super) max_parameters: usize,
    /// Whether functions may hold mutable locals, branches and counted
    /// loops, and the source helper functions of its own
    /// ([`crate::shader_check`]); otherwise only straight-line lets and one
    /// return.
    pub(super) structured: bool,
    /// The Shader Values and switches a source names; its text is the one
    /// to check in place of the source.
    pub(super) variant: Option<&'a shader_variant::Variant>,
}

/// A checked source.
pub(super) struct Checked {
    /// The functions re-emitted from Naga IR under their engine names.
    pub(super) functions: String,
    /// For each contract, the index of the argument list its function
    /// matched, or `None` if the source does not declare it.
    pub(super) forms: Vec<Option<usize>>,
    /// For each contract, the parameter index of each trailing argument.
    pub(super) slots: Vec<Vec<usize>>,
    /// The named parameters, in the order they are first declared.
    pub(super) parameters: Vec<(String, Argument)>,
    /// The engine functions the source calls, by authored name, each once,
    /// in the order of `Extras::builtins`.
    pub(super) called: Vec<&'static str>,
    /// How many engine function calls the source makes in all.
    pub(super) calls: usize,
    /// Where each engine function call is, in source order.
    pub(super) call_spans: Vec<Span>,
    /// For a structured source, the operations it costs a pixel, as
    /// [`crate::shader_check`] counts them; 0 otherwise.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) cost: u64,
    /// The engine functions the source calls with every switch either way;
    /// `called` holds only what is left with this material's switches.
    pub(super) named: Vec<&'static str>,
}

impl Checked {
    /// A source that declares none of `contracts` functions.
    pub(super) fn nothing(contracts: usize) -> Self {
        Self {
            functions: String::new(),
            forms: vec![None; contracts],
            slots: vec![Vec::new(); contracts],
            parameters: Vec::new(),
            called: Vec::new(),
            calls: 0,
            call_spans: Vec::new(),
            cost: 0,
            named: Vec::new(),
        }
    }
}

/// The name a contract's optional seconds-of-Play argument must have when
/// parameters may follow it.
const TIME: &str = "time";

/// [`validated_set`], with engine functions the source may call and named
/// parameters after each contract's own arguments.
pub(super) fn validated_set_with(
    source: &str,
    label: &str,
    contracts: &[Contract],
    extras: &Extras,
) -> Result<Checked, String> {
    let diagnostic = |source: &str, span: Span, error: &str| located(label, source, span, error);
    // The stubs follow the authored text, so authored positions are unchanged.
    let with_stubs;
    let authored = extras.variant.map_or(source, |variant| &variant.text);
    let source = if extras.builtins.is_empty() {
        authored
    } else {
        with_stubs = extras
            .builtins
            .iter()
            .fold(authored.to_owned(), |text, builtin| {
                format!("{text}\n{}", builtin.stub)
            })
            + extras.variant.map_or("", |variant| &variant.stand_ins);
        with_stubs.as_str()
    };
    let mut module = naga::front::wgsl::parse_str(source).map_err(|error| {
        if extras.structured {
            if let Some(refused) = recursion(label, source, &error) {
                return refused;
            }
        }
        error.emit_to_string(source)
    })?;
    let builtin_handles: Vec<_> = extras
        .builtins
        .iter()
        .filter_map(|builtin| {
            module
                .functions
                .iter()
                .find(|(_, function)| function.name.as_deref() == Some(builtin.name))
                .map(|(handle, _)| (handle, builtin))
        })
        .collect();
    let is_builtin = |handle: naga::Handle<naga::Function>| {
        builtin_handles
            .iter()
            .any(|&(supplied, _)| supplied == handle)
    };
    let is_pure = |handle: naga::Handle<naga::Function>| {
        builtin_handles
            .iter()
            .any(|&(supplied, builtin)| supplied == handle && builtin.pure)
    };
    let supplied = builtin_handles.len();
    let (switches, shared) = extras.variant.map_or((0, 0), |variant| {
        (variant.switches.len(), variant.shared.len())
    });
    // With helpers, each extra function is counted where it is declared.
    if module.functions.len() <= supplied
        || (!extras.structured && module.functions.len() > contracts.len() + supplied)
        || !module.entry_points.is_empty()
        || !module.constants.is_empty()
        || module.overrides.len() != switches
        || module.global_variables.len() != shared
        || module.global_expressions.len() != switches
        || !module.diagnostic_filters.is_empty()
    {
        let names: Vec<_> = contracts.iter().map(|contract| contract.name).collect();
        return Err(format!(
            "{label} must declare only the {} function{}",
            names.join(", "),
            if names.len() > 1 { "s" } else { "" }
        ));
    }
    // Only WGSL trivia may sit before, between and after the functions.
    let mut spans: Vec<_> = module
        .functions
        .iter()
        .map(|(handle, _)| module.functions.get_span(handle))
        .collect();
    spans.sort_by_key(|span| span.to_range().map_or(0, |range| range.start));
    let without_declarations = extras
        .variant
        .map(|variant| variant.without_declarations(source));
    let between = without_declarations.as_deref().unwrap_or(source);
    let mut cursor = 0;
    for span in &spans {
        let range = span.to_range().expect("WGSL function has a source span");
        if !skip_trivia(&between[cursor..range.start]).is_empty()
            || !skip_trivia(&source[range.clone()]).starts_with("fn")
        {
            return Err(diagnostic(
                source,
                *span,
                "expected a plain function with no other declarations or directives",
            ));
        }
        cursor = range.end;
    }
    if !skip_trivia(&between[cursor..]).is_empty() {
        return Err(diagnostic(
            source,
            *spans.last().expect("at least one function"),
            "expected a plain function with no other declarations or directives",
        ));
    }
    let is_vector = |ty: naga::Handle<naga::Type>, size| {
        module.types[ty].inner
            == TypeInner::Vector {
                size,
                scalar: Scalar::F32,
            }
    };
    let is_argument = |ty: naga::Handle<naga::Type>, wanted: Argument| match wanted {
        Argument::Scalar => module.types[ty].inner == TypeInner::Scalar(Scalar::F32),
        Argument::Vector(size) => is_vector(ty, size),
    };
    let parameter_type = |ty: naga::Handle<naga::Type>| {
        [
            Argument::Scalar,
            Argument::Vector(VectorSize::Bi),
            Argument::Vector(VectorSize::Tri),
            Argument::Vector(VectorSize::Quad),
        ]
        .into_iter()
        .find(|&kind| is_argument(ty, kind))
    };
    // Authored functions in source order, so parameters are numbered in the
    // order a reader sees them.
    let mut authored: Vec<_> = module
        .functions
        .iter()
        .map(|(handle, _)| handle)
        .filter(|&handle| !is_builtin(handle))
        .collect();
    authored.sort_by_key(|&handle| {
        module
            .functions
            .get_span(handle)
            .to_range()
            .map_or(0, |range| range.start)
    });
    let mut forms = vec![None; contracts.len()];
    let mut slots = vec![Vec::new(); contracts.len()];
    let mut parameters: Vec<(String, Argument)> = Vec::new();
    let mut matched = Vec::new();
    let mut called = Vec::new();
    let mut call_spans = Vec::new();
    let mut helpers = Vec::new();
    let signatures = || {
        contracts
            .iter()
            .map(|contract| contract.signature)
            .collect::<Vec<_>>()
            .join(" or ")
    };
    for &handle in &authored {
        let function = &module.functions[handle];
        let span = module.functions.get_span(handle);
        let Some(index) = contracts
            .iter()
            .position(|contract| function.name.as_deref() == Some(contract.name))
        else {
            // Any other name is a helper, where the source may have them.
            let helper = |ty: naga::Handle<naga::Type>| allowed_type(&module.types[ty].inner);
            if extras.structured
                && function
                    .arguments
                    .iter()
                    .all(|argument| argument.binding.is_none() && helper(argument.ty))
                && function
                    .result
                    .as_ref()
                    .is_some_and(|result| result.binding.is_none() && helper(result.ty))
            {
                if helpers.len() == shader_check::MAX_HELPERS {
                    return Err(diagnostic(
                        source,
                        span,
                        &format!(
                            "{label} may declare at most {} helper functions",
                            shader_check::MAX_HELPERS
                        ),
                    ));
                }
                if function.expressions.len() > MAX_EXPRESSIONS {
                    return Err(diagnostic(
                        source,
                        span,
                        &format!(
                            "{} exceeds 1,024 expressions",
                            function.name.as_deref().unwrap_or_default()
                        ),
                    ));
                }
                helpers.push(handle);
                continue;
            }
            let helper = if extras.structured {
                " or a helper that takes and returns f32, bool or their vectors"
            } else {
                ""
            };
            return Err(diagnostic(
                source,
                span,
                &format!("expected {}{helper}", signatures()),
            ));
        };
        let contract = &contracts[index];
        let named = |at: usize| {
            function
                .arguments
                .get(at)
                .and_then(|argument| argument.name.as_deref())
        };
        let shortest = contract.arguments.iter().map(|form| form.len()).min();
        let form = contract.arguments.iter().position(|accepted| {
            let own = accepted.len();
            let exact = function.arguments.len() == own;
            // With parameters, an optional trailing argument is told from a
            // parameter by its name.
            let with_parameters = extras.max_parameters > 0
                && function.arguments.len() >= own
                && (Some(own) == shortest || named(own - 1) == Some(TIME))
                && named(own) != Some(TIME);
            (exact && extras.max_parameters == 0 || with_parameters)
                && function
                    .arguments
                    .iter()
                    .zip(*accepted)
                    .all(|(argument, &wanted)| {
                        argument.binding.is_none() && is_argument(argument.ty, wanted)
                    })
        });
        if form.is_none()
            || !function.result.as_ref().is_some_and(|result| {
                result.binding.is_none() && is_argument(result.ty, contract.result)
            })
        {
            return Err(diagnostic(
                source,
                span,
                &format!("expected {}", contract.signature),
            ));
        }
        let own = form.map_or(0, |form| contract.arguments[form].len());
        for argument in &function.arguments[own..] {
            let name = argument.name.as_deref().unwrap_or_default();
            if extras.variant.is_some_and(|variant| {
                variant
                    .switches
                    .iter()
                    .any(|(switch, _)| switch.name == name)
            }) {
                return Err(diagnostic(
                    source,
                    span,
                    &format!("{name} is both a parameter and a switch; rename one"),
                ));
            }
            if name == TIME
                || extras
                    .builtins
                    .iter()
                    .any(|builtin| builtin.name == name || builtin.emitted == name)
            {
                return Err(diagnostic(
                    source,
                    span,
                    &format!("{name} is reserved and cannot name a parameter"),
                ));
            }
            let Some(kind) = parameter_type(argument.ty).filter(|_| argument.binding.is_none())
            else {
                return Err(diagnostic(
                    source,
                    span,
                    &format!("parameter {name} must be f32, vec2<f32>, vec3<f32> or vec4<f32>"),
                ));
            };
            let slot = match parameters.iter().position(|(known, _)| known == name) {
                Some(slot) if parameters[slot].1 == kind => slot,
                Some(slot) => {
                    return Err(diagnostic(
                        source,
                        span,
                        &format!(
                            "parameter {name} is {} here and {} in an earlier function",
                            kind.wgsl(),
                            parameters[slot].1.wgsl()
                        ),
                    ))
                }
                None if parameters.len() < extras.max_parameters => {
                    parameters.push((name.to_owned(), kind));
                    parameters.len() - 1
                }
                None => {
                    return Err(diagnostic(
                        source,
                        span,
                        &format!(
                            "{label} may declare at most {} parameters",
                            extras.max_parameters
                        ),
                    ))
                }
            };
            slots[index].push(slot);
        }
        if extras.structured {
            // Its statements are checked below, with the helpers'.
            if function.expressions.len() > MAX_EXPRESSIONS {
                return Err(diagnostic(
                    source,
                    span,
                    &format!("{} exceeds 1,024 expressions", contract.name),
                ));
            }
            forms[index] = form;
            matched.push((handle, index));
            continue;
        }
        if !function.local_variables.is_empty() {
            return Err(diagnostic(
                source,
                span,
                "local variables must be immutable lets",
            ));
        }
        if function.expressions.len() > MAX_EXPRESSIONS {
            return Err(diagnostic(
                source,
                span,
                &format!("{} exceeds 1,024 expressions", contract.name),
            ));
        }
        let mut has_return = false;
        for (statement, span) in function.body.span_iter() {
            match statement {
                Statement::Emit(_) if !has_return => {}
                // Calls are recorded per function: one that may not call
                // the engine is refused at the call, by both names, unless
                // the call is pure arithmetic.
                Statement::Call {
                    function: called_function,
                    ..
                } if !contract.engine_calls
                    && is_builtin(*called_function)
                    && !is_pure(*called_function) =>
                {
                    let name = builtin_handles
                        .iter()
                        .find(|&&(handle, _)| handle == *called_function)
                        .map_or("an engine function", |(_, builtin)| builtin.name);
                    return Err(diagnostic(
                        source,
                        *span,
                        &format!(
                            "{} cannot call {name}: it runs on vertices, where engine functions are not available",
                            contract.name
                        ),
                    ));
                }
                // The engine's own function, and only that, may be called.
                Statement::Call {
                    function,
                    result: Some(_),
                    ..
                } if !has_return && is_builtin(*function) => {
                    called.push(*function);
                    call_spans.push(*span);
                }
                Statement::Return { value: Some(_) } if !has_return => has_return = true,
                _ => {
                    return Err(diagnostic(
                        source,
                        *span,
                        "expected straight-line lets and one value return",
                    ))
                }
            }
        }
        if !has_return {
            return Err(diagnostic(
                source,
                span,
                &format!("{} must return a value", contract.name),
            ));
        }
        // Local const and const_assert declarations are folded away by Naga.
        // Check statement starts in the parsed span to cover those and phony assignments.
        let range = span.to_range().expect("WGSL function has a source span");
        if !only_let_and_return(skip_trivia(&source[range])) {
            return Err(diagnostic(
                source,
                span,
                "expected only let and return statements",
            ));
        }
        forms[index] = form;
        matched.push((handle, index));
    }
    let mut cost = 0;
    if extras.structured {
        if matched.is_empty() {
            // Helpers alone draw nothing.
            return Err(diagnostic(
                source,
                module.functions.get_span(authored[0]),
                &format!("expected {}", signatures()),
            ));
        }
        let refused = |(span, error): shader_check::Refusal| diagnostic(source, span, &error);
        let mut walked = Vec::with_capacity(authored.len());
        for &handle in &authored {
            let function = &module.functions[handle];
            let span = module.functions.get_span(handle);
            let name = function.name.as_deref().unwrap_or_default();
            // Statements Naga folds away or lowers like a for loop are
            // refused by their first word.
            let range = span.to_range().expect("WGSL function has a source span");
            if let Some((at, error)) = shader_check::refused_statement(&source[range.clone()]) {
                let at = Span::new(
                    (range.start + at.start) as u32,
                    (range.start + at.end) as u32,
                );
                return Err(diagnostic(source, at, error));
            }
            walked.push(shader_check::Authored {
                name,
                span,
                engine_calls: matched
                    .iter()
                    .find(|&&(hook, _)| hook == handle)
                    .map(|&(_, index)| contracts[index].engine_calls),
                walked: shader_check::walk(&module, function, span, name).map_err(refused)?,
            });
        }
        let callee = |handle| match authored.iter().position(|&known| known == handle) {
            Some(index) if helpers.contains(&handle) => shader_check::Callee::Helper(index),
            Some(_) => shader_check::Callee::Hook,
            None => {
                let builtin = builtin_handles
                    .iter()
                    .find(|&&(supplied, _)| supplied == handle)
                    .map(|&(_, builtin)| builtin);
                shader_check::Callee::Builtin {
                    pure: builtin.is_some_and(|builtin| builtin.pure),
                    name: builtin.map_or("an engine function", |builtin| builtin.name),
                }
            }
        };
        cost = shader_check::check_calls(label, &walked, callee).map_err(refused)?;
        for call in walked
            .iter()
            .flat_map(|function| &function.walked.calls)
            .filter(|call| is_builtin(call.function))
        {
            called.push(call.function);
            call_spans.push(call.span);
        }
    }
    let validate = |module: &naga::Module| {
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(module)
        .map_err(|error| error.emit_to_string(source))
    };
    let mut info = validate(&module)?;
    for (ty, value) in module.types.iter() {
        // Integers count loops; `shader_check` holds them to that.
        let counter = extras.structured
            && matches!(value.inner, TypeInner::Scalar(Scalar::I32 | Scalar::U32));
        if value.name.is_some() || !(allowed_type(&value.inner) || counter) {
            return Err(diagnostic(
                source,
                module.types.get_span(ty),
                "expected f32 or bool scalar or vector",
            ));
        }
    }
    for handle in matched
        .iter()
        .map(|&(handle, _)| handle)
        .chain(helpers.iter().copied())
    {
        let function = &module.functions[handle];
        let function_info = &info[handle];
        for (expression_handle, expression) in function.expressions.iter() {
            if extras.structured {
                shader_check::allowed_expression(
                    expression,
                    function_info[expression_handle]
                        .ty
                        .inner_with(&module.types),
                    &module,
                    |function| is_builtin(function) || helpers.contains(&function),
                )
                .map_err(|error| {
                    diagnostic(
                        source,
                        function.expressions.get_span(expression_handle),
                        error,
                    )
                })?;
                continue;
            }
            let supplied_call = matches!(
                expression,
                Expression::CallResult(function) if is_builtin(*function)
            );
            if !(supplied_call || allowed_expression(expression))
                || !allowed_type(
                    function_info[expression_handle]
                        .ty
                        .inner_with(&module.types),
                )
            {
                return Err(diagnostic(
                    source,
                    function.expressions.get_span(expression_handle),
                    "expected a pure floating-point scalar or vector expression",
                ));
            }
        }
    }

    let names = |called: &[naga::Handle<naga::Function>]| -> Vec<&'static str> {
        extras
            .builtins
            .iter()
            .filter(|builtin| {
                builtin_handles.iter().any(|&(handle, supplied)| {
                    std::ptr::eq(supplied, *builtin) && called.contains(&handle)
                })
            })
            .map(|builtin| builtin.name)
            .collect()
    };
    let named = names(&called);
    let mut dropped = Vec::new();
    if let Some(variant) = extras.variant {
        for (_, global) in module.global_variables.iter_mut() {
            let shared = variant
                .shared
                .iter()
                .find(|shared| global.name.as_deref() == Some(&shared.stand_in));
            global.name = shared.map(|shared| shared.emitted.clone());
        }
        if !variant.switches.is_empty() {
            let values = module
                .overrides
                .iter()
                .map(|(handle, switch)| {
                    let set = variant
                        .switches
                        .iter()
                        .find(|(known, _)| switch.name.as_deref() == Some(&known.name));
                    (handle, set.is_some_and(|(_, value)| *value))
                })
                .collect();
            shader_variant::fold(&mut module, &values);
            info = validate(&module)?;
            // What a hook still reaches: the rest is not emitted.
            let mut reached: Vec<_> = matched.iter().map(|&(handle, _)| handle).collect();
            let mut next = 0;
            while let Some(&handle) = reached.get(next) {
                shader_variant::each_call(&module.functions[handle], &mut |callee| {
                    if !reached.contains(&callee) {
                        reached.push(callee);
                    }
                });
                next += 1;
            }
            called.retain(|handle| reached.contains(handle));
            helpers.retain(|&handle| {
                let kept = reached.contains(&handle);
                if !kept {
                    dropped.push(handle);
                }
                kept
            });
        }
    }

    // Re-emit the checked IR so authored text never enters the engine module.
    for (handle, index) in matched {
        let contract = &contracts[index];
        if contract.emitted != contract.name {
            module.functions[handle].name = Some(contract.emitted.into());
        }
    }
    for &(handle, builtin) in &builtin_handles {
        module.functions[handle].name = Some(builtin.emitted.into());
    }
    // Helpers take a prefix no engine function uses.
    for &handle in helpers.iter().chain(&dropped) {
        let function = &mut module.functions[handle];
        function.name = Some(format!(
            "rot_helper_{}",
            function.name.as_deref().unwrap_or_default()
        ));
    }
    let functions =
        naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
            .map_err(|error| format!("could not emit {label}: {error}"))?;
    let functions = builtin_handles
        .iter()
        .fold(functions, |text, (_, builtin)| {
            without_definition(text, builtin.emitted)
        });
    let functions = dropped.iter().fold(functions, |text, &handle| {
        let name = module.functions[handle].name.as_deref();
        without_definition(text, name.expect("a helper is named above"))
    });
    let functions = match extras.variant {
        Some(variant) => variant.reading_the_uniform(functions),
        None => functions,
    };
    let calls = called.len();
    call_spans.sort_by_key(|span| span.to_range().map_or(0, |range| range.start));
    let called = names(&called);
    Ok(Checked {
        functions,
        forms,
        slots,
        parameters,
        called,
        calls,
        call_spans,
        cost,
        named,
    })
}

/// Emitted WGSL without the function `name`: the engine module defines it.
fn without_definition(mut text: String, name: &str) -> String {
    let start = text
        .find(&format!("fn {name}("))
        .expect("the supplied function is emitted");
    let body = text[start..]
        .find("\n}")
        .expect("an emitted function ends on its own line");
    text.replace_range(start..start + body + 2, "");
    text
}

pub(super) fn allowed_type(ty: &TypeInner) -> bool {
    matches!(
        ty,
        TypeInner::Scalar(Scalar::F32 | Scalar::BOOL)
            | TypeInner::Vector {
                scalar: Scalar::F32 | Scalar::BOOL,
                ..
            }
    )
}

pub(super) fn allowed_expression(expression: &Expression) -> bool {
    use BinaryOperator as B;
    use MathFunction as M;
    matches!(
        expression,
        Expression::Literal(Literal::F32(_) | Literal::Bool(_))
            | Expression::ZeroValue(_)
            | Expression::Compose { .. }
            | Expression::AccessIndex { .. }
            | Expression::Splat { .. }
            | Expression::Swizzle { .. }
            | Expression::FunctionArgument(_)
            | Expression::Unary {
                op: UnaryOperator::Negate | UnaryOperator::LogicalNot,
                ..
            }
            | Expression::Binary {
                op: B::Add
                    | B::Subtract
                    | B::Multiply
                    | B::Divide
                    | B::Modulo
                    | B::Equal
                    | B::NotEqual
                    | B::Less
                    | B::LessEqual
                    | B::Greater
                    | B::GreaterEqual
                    | B::LogicalAnd
                    | B::LogicalOr,
                ..
            }
            | Expression::Select { .. }
            | Expression::Relational { .. }
            | Expression::As {
                kind: ScalarKind::Float,
                convert: Some(4),
                ..
            }
            | Expression::Math {
                fun: M::Abs
                    | M::Min
                    | M::Max
                    | M::Clamp
                    | M::Saturate
                    | M::Cos
                    | M::Cosh
                    | M::Sin
                    | M::Sinh
                    | M::Tan
                    | M::Tanh
                    | M::Acos
                    | M::Asin
                    | M::Atan
                    | M::Atan2
                    | M::Asinh
                    | M::Acosh
                    | M::Atanh
                    | M::Radians
                    | M::Degrees
                    | M::Ceil
                    | M::Floor
                    | M::Round
                    | M::Fract
                    | M::Trunc
                    | M::Exp
                    | M::Exp2
                    | M::Log
                    | M::Log2
                    | M::Pow
                    | M::Dot
                    | M::Cross
                    | M::Distance
                    | M::Length
                    | M::Normalize
                    | M::FaceForward
                    | M::Reflect
                    | M::Refract
                    | M::Sign
                    | M::Fma
                    | M::Mix
                    | M::Step
                    | M::SmoothStep
                    | M::Sqrt
                    | M::InverseSqrt,
                ..
            }
    )
}

/// The prepared Screen Color Shaders of a frame's cameras and Post Process
/// Volumes, by source. Cheap to clone: one per frame is shared by its views.
#[derive(Clone, Debug, Default)]
pub struct ScreenColorSet(Option<Arc<[NamedScreenColor]>>);

/// A source and the shader prepared from it.
type NamedScreenColor = (Arc<str>, PreparedScreenColor);

impl ScreenColorSet {
    pub(crate) fn new(ready: Vec<(Arc<str>, PreparedScreenColor)>) -> Self {
        Self((!ready.is_empty()).then(|| ready.into()))
    }

    /// The effect prepared from `source`, if it is ready.
    pub fn get(&self, source: &Arc<str>) -> Option<&PreparedScreenColor> {
        self.0.as_deref()?.iter().find_map(|(known, effect)| {
            (Arc::ptr_eq(known, source) || known == source).then_some(effect)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// Every Screen Color Shader a frame's cameras and Post Process Volumes
/// name, each once.
pub fn frame_screen_colors(frame: &rot_scene::SceneDrawFrame) -> Vec<Arc<str>> {
    frame.hierarchy().map_or_else(Vec::new, |hierarchy| {
        named_screen_colors(hierarchy.camera_looks(), hierarchy.post_volumes())
    })
}

/// The shaders these cameras and volumes name, each once.
pub(crate) fn named_screen_colors(
    cameras: &[rot_scene::camera_post::CameraLook],
    volumes: &[rot_scene::post_volume::VolumeFrame],
) -> Vec<Arc<str>> {
    let cameras = cameras.iter().filter_map(|look| match &look.post {
        rot_scene::camera_post::CameraPostProcessing::Own(own) => own.screen_color(),
        _ => None,
    });
    let volumes = volumes
        .iter()
        .filter_map(|frame| frame.volume.overrides.screen_color());
    let mut sources: Vec<Arc<str>> = Vec::new();
    for source in cameras.chain(volumes) {
        if !sources.iter().any(|known| known == source) {
            sources.push(source.clone());
        }
    }
    sources
}

/// Small per-host cache. A request selects a handle for the exact source and
/// installed renderer, and starts at most one compiler job at a time.
#[derive(Default)]
pub struct ScreenColorCache {
    workers: crate::GpuWorkers,
    render: Option<eframe::egui_wgpu::RenderState>,
    pending: Option<PendingScreenColor>,
    ready: std::collections::VecDeque<CachedScreenColor>,
}

type ScreenColorResult = Result<PreparedScreenColor, String>;

struct PendingScreenColor {
    source: Arc<str>,
    result: std::sync::mpsc::Receiver<ScreenColorResult>,
    retired: bool,
}

struct CachedScreenColor {
    source: Arc<str>,
    result: ScreenColorResult,
    reported: bool,
}

impl ScreenColorCache {
    /// Let old documents finish compiling without making a scene switch wait.
    pub fn with_workers(workers: crate::GpuWorkers) -> Self {
        Self {
            workers,
            ..Self::default()
        }
    }

    pub fn for_view(
        &mut self,
        render: Option<&eframe::egui_wgpu::RenderState>,
        ctx: &egui::Context,
        source: Option<&Arc<str>>,
        report: impl FnOnce(String),
    ) -> Option<PreparedScreenColor> {
        let entry = self.prepare(render?, ctx, source?)?;
        match &entry.result {
            Ok(effect) => Some(effect.clone()),
            Err(error) => {
                if !std::mem::replace(&mut entry.reported, true) {
                    report(error.clone());
                }
                None
            }
        }
    }

    /// The ready effects of these sources, the shaders of a frame's cameras
    /// and volumes ([`frame_screen_colors`]), starting the compile of one
    /// that is not; each error is reported once.
    pub fn for_sources(
        &mut self,
        render: Option<&eframe::egui_wgpu::RenderState>,
        ctx: &egui::Context,
        sources: Vec<Arc<str>>,
        mut report: impl FnMut(String),
    ) -> ScreenColorSet {
        let Some(render) = render.filter(|_| !sources.is_empty()) else {
            return ScreenColorSet::default();
        };
        let ready: Vec<_> = sources
            .into_iter()
            .filter_map(|source| {
                let effect = self.for_view(Some(render), ctx, Some(&source), &mut report)?;
                Some((source, effect))
            })
            .collect();
        ScreenColorSet::new(ready)
    }

    /// None means the requested source is still being prepared.
    pub fn request(
        &mut self,
        render: &eframe::egui_wgpu::RenderState,
        ctx: &egui::Context,
        source: &Arc<str>,
    ) -> Option<ScreenColorResult> {
        self.prepare(render, ctx, source)
            .map(|entry| entry.result.clone())
    }

    fn remember(&mut self, source: Arc<str>, result: ScreenColorResult) {
        self.ready.push_front(CachedScreenColor {
            source,
            result,
            reported: false,
        });
        // The scene's shader and those of its cameras and volumes.
        self.ready.truncate(16);
    }

    fn prepare(
        &mut self,
        render: &eframe::egui_wgpu::RenderState,
        ctx: &egui::Context,
        source: &Arc<str>,
    ) -> Option<&mut CachedScreenColor> {
        if !self.render.as_ref().is_some_and(|previous| {
            Arc::ptr_eq(&previous.renderer, &render.renderer)
                && previous.device == render.device
                && previous.target_format == render.target_format
        }) {
            self.render = Some(render.clone());
            if let Some(pending) = &mut self.pending {
                pending.retired = true;
            }
            self.ready.clear();
        }
        if let Some(pending) = &self.pending {
            let result = match pending.result.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("screen color compiler stopped unexpectedly".into()))
                }
            };
            if let Some(result) = result {
                let pending = self.pending.take().expect("pending shader compile");
                if !pending.retired {
                    self.remember(pending.source, result);
                }
            }
        }
        if let Some(index) = self
            .ready
            .iter()
            .position(|entry| Arc::ptr_eq(&entry.source, source) || entry.source == *source)
        {
            let entry = self.ready.remove(index).expect("cache entry exists");
            self.ready.push_front(entry);
            return self.ready.front_mut();
        }
        if let Err(error) = validate_screen_color_size(source) {
            self.remember(source.clone(), Err(error.to_string()));
            return self.ready.front_mut();
        }
        if self.pending.is_none() {
            let repaint = ctx.clone();
            let compiler = render.clone();
            let work = source.clone();
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            match thread::Builder::new()
                .name("rot-screen-color".into())
                .spawn(move || {
                    let _ = send.send(prepare_screen_color(&compiler, &work));
                    repaint.request_repaint();
                }) {
                Ok(worker) => {
                    self.workers.track(worker);
                    self.pending = Some(PendingScreenColor {
                        source: source.clone(),
                        result: receive,
                        retired: false,
                    });
                    // A held clock waited for it, so it is ready now.
                    if rot_scene::presentation_clock::is_held() {
                        return self.prepare(render, ctx, source);
                    }
                }
                Err(error) => {
                    self.remember(
                        source.clone(),
                        Err(format!("could not start screen color compiler: {error}")),
                    );
                    return self.ready.front_mut();
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(source: &str) -> Result<String, String> {
        with_shader_stack(source, || validated_function(source)).map(|(function, _)| function)
    }

    fn timed(source: &str) -> bool {
        with_shader_stack(source, || validated_function(source))
            .unwrap()
            .1
    }

    const SAMPLE: &str = include_str!("../../../examples/content/screen-color.wgsl");
    const SIGNATURE: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32>";

    #[test]
    fn screen_color_accepts_sample_and_reemits_one_function() {
        for source in [
            SAMPLE.to_string(),
            format!("/* outer /* nested */ end */\n{SIGNATURE} {{ return rgb; }}\n// trailing"),
            format!("{SIGNATURE} {{ let lane = rgb[1]; return vec3(lane, uv.x, rgb.b); }}"),
        ] {
            let emitted = validate(&source).unwrap();
            assert!(emitted.starts_with("fn screen_color("), "{emitted}");
            assert!(!emitted.contains("outer"));
        }
    }

    #[test]
    fn screen_color_rejects_out_of_contract_source() {
        for (source, expected) in [
            ("fn screen_color(".into(), "error"),
            (
                "fn screen_color(rgb: vec2<f32>, uv: vec2<f32>) -> vec2<f32> { return rgb; }"
                    .into(),
                "expected fn screen_color",
            ),
            (format!("fn other() {{}}\n{SAMPLE}"), "only"),
            (
                format!("alias Color = vec3<f32>;\n{SAMPLE}"),
                "declarations",
            ),
            (format!("const_assert true;\n{SAMPLE}"), "declarations"),
            (format!("enable f16;\n{SAMPLE}"), "directives"),
            (
                format!("@group(0) @binding(0) var image: texture_2d<f32>;\n{SAMPLE}"),
                "only",
            ),
            (
                // Only a material's functions are given a texture to read.
                format!("{SIGNATURE} {{ return base_texture(rgb.xy).rgb; }}"),
                "base_texture",
            ),
            (
                format!("{SIGNATURE} {{ loop {{ break; }} return rgb; }}"),
                "straight-line",
            ),
            (
                format!("{SIGNATURE} {{ var color = rgb; color = rgb.bgr; return color; }}"),
                "immutable",
            ),
            (
                format!("{SIGNATURE} {{ const a = 0.0; return vec3(a); }}"),
                "let and return",
            ),
            (
                format!("{SIGNATURE} {{ _ = rgb; return rgb; }}"),
                "let and return",
            ),
            (
                format!("{SIGNATURE} {{ return vec3(dpdx(rgb.x)); }}"),
                "floating-point",
            ),
            (
                format!("{SIGNATURE} {{ return vec3(rgb[u32(uv.x)]); }}"),
                "floating-point",
            ),
            (
                format!("{SAMPLE}//{}", " ".repeat(MAX_SCREEN_COLOR_BYTES)),
                "8 KiB",
            ),
        ] {
            let error = validate(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }

        // A sequence of runtime operations cannot disappear through WGSL constant folding.
        let source = format!(
            "{SIGNATURE} {{ let a = rgb.x{}; return vec3(a); }}",
            " + uv.x".repeat(700)
        );
        assert!(source.len() < MAX_SCREEN_COLOR_BYTES);
        let error = validate(&source).unwrap_err();
        assert!(error.contains("1,024 expressions"), "{error}");
    }

    #[test]
    fn screen_color_refuses_every_material_map_and_any_parameter() {
        for map in [
            "base_texture",
            "roughness_texture",
            "metallic_texture",
            "normal_texture",
            "emissive_texture",
            "occlusion_texture",
            "texture_a",
            "texture_b",
            "rot_roughness_texture",
            "rot_normal_texture",
            "rot_texture_a",
        ] {
            let source = format!("{SIGNATURE} {{ return {map}(uv).rgb; }}");
            let error = validate(&source).expect_err(&source);
            assert!(error.contains(map), "{map}: {error}");
        }
        // After rgb and uv, only one f32: the seconds of game time.
        for trailing in [
            "stripe: vec3<f32>",
            "glow: vec4<f32>",
            "time: f32, speed: f32",
            "time: vec2<f32>",
        ] {
            let source = format!(
                "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>, {trailing}) -> vec3<f32> {{ return rgb; }}"
            );
            let error = validate(&source).expect_err(&source);
            assert!(
                error.contains(
                    "expected fn screen_color(rgb: vec3<f32>, uv: vec2<f32>[, time: f32])"
                ),
                "{trailing}: {error}"
            );
        }
    }

    #[test]
    fn screen_color_outline_sample_takes_time_and_four_taps() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/screen-color/outline.scene.json")
            .canonicalize()
            .unwrap();
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let source = file["scene"]["screen_color"].as_str().unwrap();
        assert!(timed(source));
        let emitted = validate(source).unwrap();
        assert_eq!(emitted.matches("rot_scene_color(").count(), 4, "{emitted}");
    }

    const TIMED: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>, time: f32) -> vec3<f32>";

    /// `count` calls of `scene_color` averaged.
    fn taps(count: usize) -> String {
        let lets: String = (0..count)
            .map(|tap| {
                format!(
                    "    let t{tap} = scene_color(uv + vec2<f32>({}.0 * 0.001, 0.0));\n",
                    tap
                )
            })
            .collect();
        let sum = (0..count)
            .map(|tap| format!("t{tap}"))
            .collect::<Vec<_>>()
            .join(" + ");
        format!("{SIGNATURE} {{\n{lets}    return ({sum}) / {count}.0;\n}}")
    }

    #[test]
    fn screen_color_takes_time_and_up_to_sixteen_scene_color_calls() {
        // Two arguments compose as before; three read the display clock.
        assert!(!timed(SAMPLE));
        assert!(timed(&format!(
            "{TIMED} {{ return rgb * (0.5 + 0.5 * sin(time)); }}"
        )));
        let plain = compose(
            include_str!("composite.wgsl"),
            &validate(SAMPLE).unwrap(),
            false,
        );
        assert!(plain.contains("rgb = clamp(screen_color(rgb, uv), "));
        assert!(!plain.contains(SCENE_COLOR_EMITTED));
        let clock = compose(include_str!("composite.wgsl"), "", true);
        assert!(clock.contains("screen_color(rgb, uv, display.effect.x)"));

        // scene_color reads the composite at another point.
        let sixteen = taps(MAX_SCENE_COLOR_CALLS);
        let emitted = validate(&sixteen).unwrap();
        assert_eq!(emitted.matches("rot_scene_color(").count(), 16, "{emitted}");
        assert!(
            !emitted.contains("fn rot_scene_color"),
            "the stub is dropped"
        );
        let error = validate(&taps(17)).unwrap_err();
        assert_eq!(
            error,
            "screen color shader calls scene_color 17 times; at most 16"
        );
        for (wrong, expected) in [
            ("scene_color(uv, 1.0)", "scene_color"),
            ("scene_color(rgb)", "scene_color"),
        ] {
            let source = format!("{SIGNATURE} {{ return {wrong}; }}");
            let error = validate(&source).expect_err(&source);
            assert!(error.contains(expected), "{wrong}: {error}");
        }

        // The composed modules are valid WGSL, with and without the post
        // effects, and clamp each tap to the image's edge texels.
        for (composite, function, timed) in [
            (
                include_str!("composite.wgsl").to_owned(),
                emitted.clone(),
                false,
            ),
            (
                crate::post_extras::source(include_str!("composite.wgsl")),
                validate(&format!(
                    "{TIMED} {{ return scene_color(uv + vec2<f32>(sin(time) * 0.01, 0.0)); }}"
                ))
                .unwrap(),
                true,
            ),
        ] {
            let module = compose(&composite, &function, timed);
            assert!(module.contains("fn rot_scene_color(uv: vec2<f32>)"));
            assert!(module.contains("clamp(uv, half_texel, vec2<f32>(1.0) - half_texel)"));
            let parsed = naga::front::wgsl::parse_str(&module)
                .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&module)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&parsed)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&module)));
        }
    }
}

#[cfg(test)]
mod gpu_probe {
    use super::*;
    use crate::{
        allocate_viewport, particle_probe::Harness, render_viewport_draw_frame, FrameReceipt,
        NavigationOptions, ViewKey,
    };
    use eframe::egui;
    use rot_scene::{
        component_scene::ComponentScene, BackgroundColor, ComponentDrawPlan, Scene, Session,
    };
    use std::collections::BTreeMap;

    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn screen_color_gpu_probe() {
        let harness = Harness::new([256, 96], 1);
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("screen-color")).unwrap())
                .unwrap();
        scene.background = Some(BackgroundColor::new([0.16; 3]).unwrap());
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();

        let render_at = |effect: Option<PreparedScreenColor>,
                         frame: &rot_scene::SceneDrawFrame,
                         time: Option<f32>| {
            let mut receipts = [FrameReceipt::default(), FrameReceipt::default()];
            let pixels = harness.composite(true, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    for (index, (view_key, screen_color)) in
                        [(ViewKey::Scene, effect.clone()), (ViewKey::Game, None)]
                            .into_iter()
                            .enumerate()
                    {
                        let mut navigation = NavigationOptions {
                            view_key,
                            screen_color,
                            show_controls: false,
                            shader_time: time,
                            ..Default::default()
                        };
                        let bounds = egui::Rect::from_min_size(
                            egui::pos2((index * 128) as f32, 0.),
                            egui::vec2(128., 96.),
                        );
                        let mut view =
                            ui.new_child(egui::UiBuilder::new().id_salt(index).max_rect(bounds));
                        view.set_clip_rect(bounds);
                        let surface =
                            allocate_viewport(&mut view, frame.scene(), &[], &mut navigation);
                        receipts[index] = render_viewport_draw_frame(
                            &mut view,
                            frame,
                            &[],
                            &BTreeMap::new(),
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        )
                        .receipt;
                    }
                });
            });
            assert!(receipts.iter().all(FrameReceipt::is_fresh_painted));
            pixels
        };
        let render = |effect: Option<PreparedScreenColor>| render_at(effect, &frame, None);
        let mut current = None;
        let baseline = render(None);
        let pixel = |image: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i: usize = (y * 256 + x) * 4;
            image[i..i + 4].try_into().unwrap()
        };
        let load = |current: &mut Option<PreparedScreenColor>, source| {
            *current = Some(prepare_screen_color(&harness.render, source)?);
            Ok::<_, String>(())
        };
        load(
            &mut current,
            "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
                return vec3(select(-1.0, 2.0, uv.x >= 0.5),
                    select(0.0, 1.0, uv.y < 0.5), rgb.b * 0.5);
            }",
        )
        .unwrap();
        let affected = render(current.clone());
        for (x, y, red, green) in [(32, 24, 0, 255), (96, 72, 255, 0)] {
            let original = pixel(&baseline, x, y);
            let actual = pixel(&affected, x, y);
            assert_ne!(actual, original);
            assert_eq!([actual[0], actual[1], actual[3]], [red, green, 255]);
            assert!(
                actual[2].abs_diff(80) <= 2,
                "effect receives linear RGB: {actual:?}"
            );
        }
        for (baseline, affected) in baseline
            .as_chunks::<1024>()
            .0
            .iter()
            .zip(affected.as_chunks::<1024>().0)
        {
            assert_eq!(
                &baseline[512..],
                &affected[512..],
                "the second view stays on identity"
            );
        }
        let previous = current.clone();
        assert!(load(&mut current, "fn broken(").is_err());
        assert!(same(previous.as_ref(), current.as_ref()));
        assert_eq!(render(current), affected);

        // A 3 by 3 blur of scene_color taps 0.03 of the view apart: beside
        // a cube's edge it mixes the two sides, and on flat background it
        // changes nothing.
        let mut legacy = Scene::empty("screen-color-blur");
        let mut cube = rot_scene::Object::cube("box", None);
        cube.color = [1.0; 4];
        legacy.objects.push(cube);
        let mut boxed = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        boxed.background = Some(BackgroundColor::new([0.16; 3]).unwrap());
        let boxed = ComponentDrawPlan::build_initial_frame(&boxed, 1, &Default::default()).unwrap();
        let plain = render_at(None, &boxed, None);
        let blur = prepare_screen_color(&harness.render, BLUR).unwrap();
        let blurred = render_at(Some(blur), &boxed, None);
        let luma = |image: &[u8], x: usize, y: usize| {
            let [r, g, b, _] = pixel(image, x, y);
            i32::from(r) + i32::from(g) + i32::from(b)
        };
        let row = 48;
        let edge = (8..120)
            .find(|&x| (luma(&plain, x, row) - luma(&plain, x + 1, row)).abs() > 60)
            .expect("the cube has an edge across the middle row of the Scene view");
        let changed = (luma(&blurred, edge, row) - luma(&plain, edge, row)).abs()
            + (luma(&blurred, edge + 1, row) - luma(&plain, edge + 1, row)).abs();
        assert!(
            changed > 30,
            "the blur mixes the edge at x {edge}: {changed}"
        );
        // A corner of background whose neighbourhood is flat.
        let flat = (2..8)
            .flat_map(|y| (2..10).map(move |x| (x, y)))
            .all(|(x, y)| pixel(&plain, x, y) == pixel(&plain, 4, 4));
        assert!(flat, "the corner is plain background");
        let [r, g, b, a] = pixel(&blurred, 4, 4);
        let [pr, pg, pb, pa] = pixel(&plain, 4, 4);
        assert!(
            [
                r.abs_diff(pr),
                g.abs_diff(pg),
                b.abs_diff(pb),
                a.abs_diff(pa)
            ]
            .iter()
            .all(|&difference| difference <= 1),
            "a flat area keeps its colour: {:?} {:?}",
            [r, g, b, a],
            [pr, pg, pb, pa]
        );

        // time is the view's game clock.
        let clock = prepare_screen_color(
            &harness.render,
            "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>, time: f32) -> vec3<f32> {
                return vec3(fract(time), rgb.g, rgb.b);
            }",
        )
        .unwrap();
        assert!(clock.uses_time());
        let early = render_at(Some(clock.clone()), &boxed, Some(0.25));
        let late = render_at(Some(clock), &boxed, Some(0.75));
        let (early, late) = (pixel(&early, 4, 4), pixel(&late, 4, 4));
        assert!(
            late[0] > early[0].saturating_add(40),
            "a later time draws more red: {early:?} then {late:?}"
        );
        eprintln!(
            "GPU probe: blur moved the edge at x {edge} by {changed}; time 0.25 s red {}, 0.75 s red {}",
            early[0], late[0]
        );
    }

    /// Nine taps of the scene colour in a 3 by 3 square, 0.03 of the view
    /// apart, averaged.
    const BLUR: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let d = 0.03;
    let a = scene_color(uv + vec2(-d, -d)) + scene_color(uv + vec2(0.0, -d)) + scene_color(uv + vec2(d, -d));
    let b = scene_color(uv + vec2(-d, 0.0)) + scene_color(uv) + scene_color(uv + vec2(d, 0.0));
    let c = scene_color(uv + vec2(-d, d)) + scene_color(uv + vec2(0.0, d)) + scene_color(uv + vec2(d, d));
    return (a + b + c) / 9.0;
}";
}

#[cfg(test)]
mod depth_tests {
    use super::*;

    const SIGNATURE: &str = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32>";

    fn checked(source: &str) -> Result<Validated, String> {
        with_shader_stack(source, || checked_function(source))
    }

    #[test]
    fn screen_depth_and_position_are_engine_calls_that_bind_depth() {
        let source = format!(
            "{SIGNATURE} {{\n    let d = scene_depth(uv);\n    let p = scene_position(uv);\n    return mix(rgb, fract(p), clamp(d / 50.0, 0.0, 1.0));\n}}"
        );
        let both = checked(&source).unwrap();
        assert!(both.depth);
        assert!(both.function.contains("rot_scene_depth("));
        assert!(both.function.contains("rot_scene_position("));
        assert!(
            !both.function.contains("fn rot_scene_depth"),
            "stubs dropped"
        );
        for (source, depth) in [
            (format!("{SIGNATURE} {{ return scene_color(uv); }}"), false),
            (format!("{SIGNATURE} {{ return rgb; }}"), false),
            (
                format!("{SIGNATURE} {{ return rgb * scene_depth(uv); }}"),
                true,
            ),
            (
                format!("{SIGNATURE} {{ return scene_position(uv); }}"),
                true,
            ),
        ] {
            assert_eq!(checked(&source).unwrap().depth, depth, "{source}");
        }
        for (wrong, expected) in [
            ("vec3<f32>(scene_depth(rgb))", "scene_depth"),
            ("scene_position(uv).xy", "invalid"),
            ("vec3<f32>(scene_depth(uv, 1.0))", "scene_depth"),
        ] {
            let source = format!("{SIGNATURE} {{ return {wrong}; }}");
            let error = checked(&source).err().unwrap_or_else(|| panic!("{source}"));
            assert!(error.contains(expected), "{wrong}: {error}");
        }
    }

    #[test]
    fn a_seventeenth_engine_call_is_refused_where_it_is() {
        // Eight colour taps and eight depth reads, then one more.
        let lets: String = (0..16)
            .map(|tap| {
                let call = if tap % 2 == 0 {
                    "scene_color"
                } else {
                    "vec3<f32>(scene_depth"
                };
                let close = if tap % 2 == 0 { "" } else { ")" };
                format!("    let t{tap} = {call}(uv + vec2<f32>({tap}.0 * 0.001, 0.0)){close};\n")
            })
            .collect();
        let sum = (0..16).map(|tap| format!("t{tap}")).collect::<Vec<_>>();
        let sixteen = format!(
            "{SIGNATURE} {{\n{lets}    return ({}) / 16.0;\n}}",
            sum.join(" + ")
        );
        assert!(checked(&sixteen).unwrap().depth);
        let seventeen = format!(
            "{SIGNATURE} {{\n{lets}    let extra = scene_position(uv);\n    return ({} + extra) / 17.0;\n}}",
            sum.join(" + ")
        );
        let error = checked(&seventeen).err().unwrap();
        assert!(
            error.starts_with("screen color shader at 18:"),
            "the seventeenth call is on line 18: {error}"
        );
        assert!(
            error.ends_with(
                "call 17 of scene_color, scene_depth and scene_position; at most 16 in all"
            ),
            "{error}"
        );
    }

    #[test]
    fn the_depth_sample_scene_and_its_second_camera_read_depth() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/screen-color/depth.scene.json");
        let scene = rot_scene::component_scene::ComponentScene::open(&path).unwrap();
        let fog = scene.screen_color.as_deref().unwrap();
        assert!(checked(fog).unwrap().depth);
        let frame =
            rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default())
                .unwrap();
        let own = frame_screen_colors(&frame);
        assert_eq!(own.len(), 1, "the outline camera's own shader");
        let outline = checked(&own[0]).unwrap();
        assert!(outline.depth);
        assert_eq!(outline.function.matches("rot_scene_depth(").count(), 5);
        assert_eq!(outline.function.matches("rot_scene_position(").count(), 1);
    }

    #[test]
    fn composed_depth_modules_are_valid_wgsl_with_and_without_post_effects() {
        let function = checked(&format!(
            "{SIGNATURE} {{ return scene_color(uv) * scene_depth(uv) + scene_position(uv); }}"
        ))
        .unwrap()
        .function;
        for (composite, group) in [
            (include_str!("composite.wgsl").to_owned(), 1),
            (
                crate::post_extras::source(include_str!("composite.wgsl")),
                2,
            ),
        ] {
            for multisampled in [false, true] {
                let module =
                    compose_with(&composite, &function, false, Some((multisampled, group)));
                assert!(module.contains(&format!(
                    "@group({group}) @binding(0) var rot_depth_texture"
                )));
                assert_eq!(
                    module.contains("texture_depth_multisampled_2d"),
                    multisampled
                );
                let parsed = naga::front::wgsl::parse_str(&module)
                    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&module)));
                naga::valid::Validator::new(
                    naga::valid::ValidationFlags::all(),
                    naga::valid::Capabilities::empty(),
                )
                .validate(&parsed)
                .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&module)));
            }
        }
        // A function that reads no depth composes exactly as before.
        let plain = checked(&format!("{SIGNATURE} {{ return scene_color(uv); }}"))
            .unwrap()
            .function;
        assert_eq!(
            compose_with(include_str!("composite.wgsl"), &plain, false, None),
            compose(include_str!("composite.wgsl"), &plain, false)
        );
        assert!(!compose(include_str!("composite.wgsl"), &plain, false).contains("rot_depth"));
    }
}
