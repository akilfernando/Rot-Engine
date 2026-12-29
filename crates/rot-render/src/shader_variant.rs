//! What one material compiles from its authored source: the project's
//! Shader Values the source reads as `shared.name`, and the switches it
//! declares as `override name: bool = true;`.
//!
//! [`resolve_surface_shader`] turns an authored source into a self-contained
//! one: the same text, with one closing comment that says which uniform row
//! each `shared` name reads and which switches this material changed. The
//! pipeline and shader caches are keyed by that text, so materials with the
//! same source and switch values share their pipelines, and a source with
//! neither is its own key, unchanged.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use rot_scene::shader_values::{is_shader_name, ShaderValueKind, ShaderValues};
use wgpu::naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, Module, Override,
    Statement, UnaryOperator,
};

use crate::screen_color::skip_trivia;
use crate::surface_layers::SurfaceLayers;

pub use rot_scene::MAX_SHADER_SWITCHES;
/// What begins the closing comment. Authored text holds no such comment.
const MARK: &str = "\n//\u{1}rot";
/// The uniform a material that reads a Shader Value declares.
pub(crate) const UNIFORM: &str = "rot_shared";
const SWITCH_FORM: &str = "a switch is written override name: bool = true;";

/// One switch a source declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderSwitch {
    pub name: String,
    pub default: bool,
}

struct Declared {
    switch: ShaderSwitch,
    range: Range<usize>,
}

/// What a source names, found from its words alone.
#[derive(Default)]
struct Scan {
    /// Each `shared.name`, by the name and its place.
    shared: Vec<(String, Range<usize>)>,
    switches: Vec<Declared>,
    /// Other words that would hide a Shader Value's stand-in.
    words: HashSet<String>,
    problem: Option<(Range<usize>, String)>,
}

/// The words, numbers and marks of a WGSL text, without its comments.
struct Tokens<'a> {
    source: &'a str,
    at: usize,
}

impl Iterator for Tokens<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        let rest = skip_trivia(&self.source[self.at..]);
        let first = rest.chars().next()?;
        let start = self.source.len() - rest.len();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let length = if first.is_ascii_digit() {
            rest.find(|c| !word(c) && c != '.').unwrap_or(rest.len())
        } else if word(first) {
            rest.find(|c| !word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        self.at = start + length;
        Some(start..self.at)
    }
}

fn scan(source: &str) -> Scan {
    let mut scan = Scan::default();
    let mut tokens = Tokens { source, at: 0 };
    let mut problem = |range: Range<usize>, error: String| {
        scan.problem.get_or_insert((range, error));
    };
    while let Some(range) = tokens.next() {
        match &source[range.clone()] {
            "shared" => {
                let (dot, name) = (tokens.next(), tokens.next());
                let named = dot.zip(name).filter(|(dot, name)| {
                    &source[dot.clone()] == "."
                        && dot.start == range.end
                        && name.start == dot.end
                        && is_word(&source[name.clone()])
                });
                match named {
                    Some((_, name)) => scan
                        .shared
                        .push((source[name.clone()].to_owned(), range.start..name.end)),
                    None => problem(
                        range,
                        "a Shader Value is read as shared.name, such as shared.wetness".into(),
                    ),
                }
            }
            "override" => {
                let parts: Vec<_> = tokens.by_ref().take(6).collect();
                let texts: Vec<_> = parts.iter().map(|part| &source[part.clone()]).collect();
                match texts[..] {
                    [name, ":", "bool", "=", value @ ("true" | "false"), ";"] => {
                        scan.switches.push(Declared {
                            switch: ShaderSwitch {
                                name: name.to_owned(),
                                default: value == "true",
                            },
                            range: range.start..parts[5].end,
                        });
                    }
                    _ => problem(range, SWITCH_FORM.into()),
                }
            }
            word => {
                if word.starts_with("shared_") {
                    scan.words.insert(word.to_owned());
                }
            }
        }
    }
    scan
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || c == '_')
}

/// Whether a source may read a Shader Value or declare a switch.
fn may_vary(source: &str) -> bool {
    source.contains("shared") || source.contains("override")
}

struct Known {
    scan: Scan,
    /// Resolved texts by their closing comment.
    texts: Vec<(String, Arc<str>)>,
}

/// Resolved sources, so a frame scans and copies each once.
static KNOWN: Mutex<BTreeMap<Arc<str>, Known>> = Mutex::new(BTreeMap::new());
const MAX_KNOWN: usize = 64;

/// The source a material compiles: its authored text with the uniform row
/// of each Shader Value it reads and the switches it changed. Names the
/// project or the source does not have are left out, so the check names a
/// missing Shader Value and a stored switch the source lost does nothing.
/// A source with neither comes back as it is.
pub fn resolve_surface_shader(
    source: &Arc<str>,
    switches: &BTreeMap<String, bool>,
    shared: Option<&ShaderValues>,
) -> Arc<str> {
    resolve(source, switches, shared, SurfaceLayers::default())
}

fn resolve(
    source: &Arc<str>,
    switches: &BTreeMap<String, bool>,
    shared: Option<&ShaderValues>,
    layers: SurfaceLayers,
) -> Arc<str> {
    let plain = layers == SurfaceLayers::default();
    if plain && !may_vary(source) {
        return Arc::clone(source);
    }
    let mut known = KNOWN.lock().unwrap_or_else(|poison| poison.into_inner());
    if !known.contains_key(source) {
        if known.len() >= MAX_KNOWN {
            known.clear();
        }
        let entry = Known {
            scan: scan(source),
            texts: Vec::new(),
        };
        known.insert(Arc::clone(source), entry);
    }
    let known = known.get_mut(source).expect("just inserted");
    let mut comment = String::new();
    for (index, value) in shared
        .map_or(&[][..], ShaderValues::declared)
        .iter()
        .enumerate()
    {
        if known
            .scan
            .shared
            .iter()
            .any(|(name, _)| *name == value.name)
        {
            comment.push_str(&format!(" {}={}@{index}", value.name, value.kind.name()));
        }
    }
    for Declared { switch, .. } in &known.scan.switches {
        if switches
            .get(&switch.name)
            .is_some_and(|value| *value != switch.default)
        {
            comment.push_str(&format!(" !{}", switch.name));
        }
    }
    comment.push_str(&layers.comment());
    if comment.is_empty() {
        return Arc::clone(source);
    }
    if let Some((_, text)) = known.texts.iter().find(|(known, _)| *known == comment) {
        return Arc::clone(text);
    }
    if known.texts.len() >= MAX_KNOWN {
        known.texts.clear();
    }
    let text: Arc<str> = format!("{source}{MARK}{comment}").into();
    known.texts.push((comment, Arc::clone(&text)));
    text
}

/// The source a scene material compiles in a project with these values. A
/// height map or a coat is named in the closing comment, so a material with
/// one and no shader of its own compiles that comment alone.
pub fn resolve_material_shader(
    material: &rot_scene::OpaqueMaterial,
    shared: Option<&ShaderValues>,
) -> Option<Arc<str>> {
    let layers = SurfaceLayers::of(material);
    let none: Arc<str>;
    let source = match &material.surface_shader {
        Some(source) => source,
        None if layers == SurfaceLayers::default() => return None,
        None => {
            none = Arc::default();
            &none
        }
    };
    Some(resolve(source, &material.shader_switches, shared, layers))
}

/// What each material that may vary last drew with, by ID, and what it drew
/// with before that.
static DRAWN: Mutex<BTreeMap<String, [Arc<str>; 2]>> = Mutex::new(BTreeMap::new());
const MAX_DRAWN: usize = 256;

/// Note that material `id` now draws with `source`.
fn drew(id: &str, source: &Arc<str>) {
    if !may_vary(source) && split(source).1.is_empty() {
        return;
    }
    let mut drawn = DRAWN.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some([now, before]) = drawn.get_mut(id) {
        if now != source {
            *before = std::mem::replace(now, Arc::clone(source));
        }
        return;
    }
    if drawn.len() >= MAX_DRAWN {
        drawn.clear();
    }
    drawn.insert(id.to_owned(), [Arc::clone(source), Arc::clone(source)]);
}

/// Copies of the materials whose shader reads a Shader Value, whose
/// switches differ from its defaults or which have a height map or a coat,
/// each with the source it compiles, by
/// material ID. Empty for a scene without either.
pub(crate) fn resolved_materials<'a>(
    materials: &'a BTreeMap<String, rot_scene::OpaqueMaterial>,
    shared: Option<&ShaderValues>,
) -> BTreeMap<&'a str, rot_scene::OpaqueMaterial> {
    materials
        .iter()
        .filter_map(|(id, material)| {
            let resolved = resolve_material_shader(material, shared)?;
            drew(id, &resolved);
            if material
                .surface_shader
                .as_ref()
                .is_some_and(|source| Arc::ptr_eq(source, &resolved))
            {
                return None;
            }
            let mut copy = material.clone();
            // A graph's defaults are found by its own source; keep them.
            if let Some(graph) = &material.material_graph {
                for (name, parameter) in graph.parameters() {
                    copy.shader_parameters
                        .entry(name.to_owned())
                        .or_insert(parameter.default);
                }
            }
            copy.surface_shader = Some(resolved);
            Some((id.as_str(), copy))
        })
        .collect()
}

/// The authored text of a resolved source.
pub fn authored_surface_shader(source: &str) -> &str {
    split(source).0
}

/// The height map and coat a resolved source draws with.
pub(crate) fn surface_layers(source: &str) -> SurfaceLayers {
    SurfaceLayers::read(split(source).1)
}

fn split(source: &str) -> (&str, &str) {
    match source.rfind(MARK) {
        Some(at) => (&source[..at], &source[at + MARK.len()..]),
        None => (source, ""),
    }
}

/// The switches, height maps and coats that differ between two resolved
/// forms of one source, or `None` when they are not forms of one source.
fn distance(a: &str, b: &str) -> Option<usize> {
    let ((a, a_comment), (b, b_comment)) = (split(a), split(b));
    (a == b).then(|| {
        let flipped = |comment: &str| -> HashSet<String> {
            comment
                .split_ascii_whitespace()
                .filter(|part| part.starts_with(['!', '+']))
                .map(str::to_owned)
                .collect()
        };
        flipped(a_comment)
            .symmetric_difference(&flipped(b_comment))
            .count()
    })
}

/// What a material shows while its own form of `source` compiles, among the
/// `known` forms of the same shader: the one it drew with before, so a
/// changed switch keeps the old look, or else the one with the fewest
/// switches set another way.
pub(crate) fn nearest<'a, T>(source: &str, known: impl Iterator<Item = (&'a str, T)>) -> Option<T> {
    let drawn = DRAWN.lock().unwrap_or_else(|poison| poison.into_inner());
    let before: Vec<&str> = drawn
        .values()
        .filter(|[now, _]| **now == *source)
        .map(|[_, before]| &**before)
        .collect();
    known
        .filter_map(|(other, value)| Some((distance(source, other)?, other, value)))
        .min_by_key(|(distance, other, _)| (!before.contains(other), *distance))
        .map(|(_, _, value)| value)
}

/// Whether a resolved source reads a Shader Value.
pub(crate) fn reads_shared(source: &str) -> bool {
    split(source).1.contains('=')
}

/// A Shader Value as a checked source reads it.
pub(crate) struct SharedName {
    pub(crate) name: String,
    /// Its stand-in while the source is checked, and once emitted.
    pub(crate) stand_in: String,
    pub(crate) emitted: String,
    kind: ShaderValueKind,
    row: usize,
}

/// A source ready to parse.
pub(crate) struct Variant {
    /// The authored text with `shared_name` for `shared.name`, so every
    /// place keeps its line and column.
    pub(crate) text: String,
    /// Declarations the parser needs after the text.
    pub(crate) stand_ins: String,
    pub(crate) shared: Vec<SharedName>,
    /// Each switch, in source order, and what this material sets it to.
    pub(crate) switches: Vec<(ShaderSwitch, bool)>,
    /// Where the switches are declared in the text.
    pub(crate) declarations: Vec<Range<usize>>,
}

/// A place in the authored text and what is wrong there.
pub(crate) type Refusal = (Range<usize>, String);

impl Variant {
    /// `None` for a source that names neither a Shader Value nor a switch.
    pub(crate) fn read(source: &str, reserved: &[&str]) -> Result<Option<Self>, Refusal> {
        let (authored, comment) = split(source);
        if !may_vary(authored) {
            return Ok(None);
        }
        let scan = scan(authored);
        if let Some(problem) = scan.problem {
            return Err(problem);
        }
        if scan.shared.is_empty() && scan.switches.is_empty() {
            return Ok(None);
        }
        let mut shared: Vec<SharedName> = Vec::new();
        for (name, range) in &scan.shared {
            if shared.iter().any(|known| known.name == *name) {
                continue;
            }
            let row = comment.split_ascii_whitespace().find_map(|part| {
                let (known, place) = part.split_once('=')?;
                let (kind, row) = place.split_once('@')?;
                (known == name).then_some(())?;
                Some((
                    ShaderValueKind::from_name(kind)?,
                    row.parse::<usize>().ok()?,
                ))
            });
            let Some((kind, row)) = row.filter(|_| is_shader_name(name)) else {
                return Err((
                    range.clone(),
                    format!(
                        "shared.{name} is not a Shader Value of this project; add it in Project Settings › Shader Values or correct the name"
                    ),
                ));
            };
            let stand_in = format!("shared_{name}");
            if scan.words.contains(&stand_in) {
                return Err((
                    range.clone(),
                    format!("{stand_in} cannot be a name beside shared.{name}; rename it"),
                ));
            }
            shared.push(SharedName {
                name: name.clone(),
                stand_in,
                emitted: format!("{UNIFORM}_{}", (b'a' + row as u8) as char),
                kind,
                row,
            });
        }
        if scan.switches.len() > MAX_SHADER_SWITCHES {
            return Err((
                scan.switches[MAX_SHADER_SWITCHES].range.clone(),
                format!("surface shader may declare at most {MAX_SHADER_SWITCHES} switches"),
            ));
        }
        for (index, Declared { switch, range }) in scan.switches.iter().enumerate() {
            let name = switch.name.as_str();
            if !is_shader_name(name) || reserved.contains(&name) {
                return Err((
                    range.clone(),
                    format!("{name} cannot name a switch: it is a shader word or an engine name; choose another"),
                ));
            }
            if scan.switches[..index]
                .iter()
                .any(|known| known.switch.name == name)
            {
                return Err((range.clone(), format!("switch {name} is declared twice")));
            }
        }
        let mut text = authored.to_owned();
        for (_, range) in &scan.shared {
            let dot = range.start + "shared".len();
            text.replace_range(dot..dot + 1, "_");
        }
        let stand_ins = shared
            .iter()
            .map(|value| format!("\nvar<private> {}: {};", value.stand_in, value.kind.wgsl()))
            .collect();
        let flipped: Vec<_> = comment
            .split_ascii_whitespace()
            .filter_map(|part| part.strip_prefix('!'))
            .collect();
        Ok(Some(Self {
            text,
            stand_ins,
            shared,
            declarations: scan
                .switches
                .iter()
                .map(|declared| declared.range.clone())
                .collect(),
            switches: scan
                .switches
                .into_iter()
                .map(|Declared { switch, .. }| {
                    let value = switch.default != flipped.contains(&switch.name.as_str());
                    (switch, value)
                })
                .collect(),
        }))
    }

    /// Messages name a Shader Value as its author wrote it.
    pub(crate) fn as_written(&self, error: String) -> String {
        self.shared.iter().fold(error, |error, value| {
            error.replace(&value.stand_in, &format!("shared.{}", value.name))
        })
    }

    /// The text without its declarations, for the check that nothing else
    /// stands between the functions.
    pub(crate) fn without_declarations(&self, source: &str) -> String {
        let mut text = source.to_owned();
        let blank = |text: &mut String, range: Range<usize>| {
            let spaces = " ".repeat(range.len());
            text.replace_range(range, &spaces);
        };
        for range in &self.declarations {
            blank(&mut text, range.clone());
        }
        if let Some(start) = (!self.stand_ins.is_empty())
            .then(|| source.rfind(&self.stand_ins))
            .flatten()
        {
            blank(&mut text, start..start + self.stand_ins.len());
        }
        text
    }

    /// Emitted functions that read each Shader Value from its uniform row.
    pub(crate) fn reading_the_uniform(&self, mut text: String) -> String {
        for value in &self.shared {
            let declaration = format!("var<private> {}: {};\n", value.emitted, value.kind.wgsl());
            text = text.replacen(&declaration, "", 1);
            let lanes = &"xyzw"[..value.kind.lanes()];
            text = replace_word(
                &text,
                &value.emitted,
                &format!("{UNIFORM}[{}].{lanes}", value.row),
            );
        }
        text
    }
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for range in (Tokens {
        source: text,
        at: 0,
    }) {
        if &text[range.clone()] == word {
            out.push_str(&text[copied..range.start]);
            out.push_str(with);
            copied = range.end;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Write the switches into a checked module as constants, then take out
/// the branches they turn off and everything only those branches used: the
/// result holds no trace of them. Functions that nothing calls any longer
/// are left for the caller to drop.
pub(crate) fn fold(module: &mut Module, values: &HashMap<Handle<Override>, bool>) {
    let results: HashMap<_, _> = module
        .functions
        .iter()
        .filter_map(|(handle, function)| Some((handle, function.result.as_ref()?.ty)))
        .collect();
    let functions: Vec<_> = module.functions.iter().map(|(handle, _)| handle).collect();
    for handle in functions {
        let function = &mut module.functions[handle];
        fold_function(function, values);
        // The result of a call that is gone may not stay behind.
        let mut kept = HashSet::new();
        each_statement(&function.body, &mut |statement| {
            if let Statement::Call { result, .. } = statement {
                kept.extend(*result);
            }
        });
        let gone: Vec<_> = function
            .expressions
            .iter()
            .filter_map(|(at, expression)| match expression {
                Expression::CallResult(callee) if !kept.contains(&at) => Some((at, *callee)),
                _ => None,
            })
            .collect();
        for (at, callee) in gone {
            function.expressions[at] = Expression::ZeroValue(results[&callee]);
        }
    }
    module.overrides = Default::default();
    module.global_expressions = Default::default();
}

fn fold_function(function: &mut Function, values: &HashMap<Handle<Override>, bool>) {
    let handles: Vec<_> = function
        .expressions
        .iter()
        .map(|(handle, _)| handle)
        .collect();
    for &handle in &handles {
        if let Expression::Override(switch) = function.expressions[handle] {
            function.expressions[handle] = Expression::Literal(Literal::Bool(values[&switch]));
        }
    }
    // Each round may settle another condition: `a && b` is a variable
    // written in two branches, and a helper's argument may go unused.
    loop {
        let known = known_bools(function, &handles);
        let mut changed = alias_selects(function, &handles, &known);
        let mut body = std::mem::take(&mut function.body);
        changed |= settle_branches(&mut body, &known);
        function.body = body;
        changed |= drop_unused(function);
        if !changed {
            return;
        }
    }
}

/// The Boolean expressions whose value is fixed.
fn known_bools(
    function: &Function,
    handles: &[Handle<Expression>],
) -> HashMap<Handle<Expression>, bool> {
    let mut known: HashMap<Handle<Expression>, bool> = HashMap::new();
    // Variables that only ever hold one value: every store and the first
    // value agree. A variable Naga made for `&&` or `||` has no first
    // value but is always stored before it is read.
    let mut stores: Vec<(Handle<Expression>, Handle<Expression>)> = Vec::new();
    each_statement(&function.body, &mut |statement| {
        if let Statement::Store { pointer, value } = statement {
            stores.push((*pointer, *value));
        }
    });
    let fixed_local = |local: Handle<LocalVariable>, known: &HashMap<_, bool>| -> Option<bool> {
        let variable = &function.local_variables[local];
        let mut held = match (variable.init, &variable.name) {
            (Some(init), _) => Some(*known.get(&init)?),
            (None, Some(_)) => Some(false),
            (None, None) => None,
        };
        for (pointer, value) in &stores {
            match function.expressions[*pointer] {
                Expression::LocalVariable(stored) if stored == local => {}
                _ => continue,
            }
            let value = *known.get(value)?;
            if held.is_some_and(|held| held != value) {
                return None;
            }
            held = Some(value);
        }
        held
    };
    // Twice, so a loop's later store can settle an earlier read.
    for _ in 0..2 {
        for &handle in handles {
            let value = match function.expressions[handle] {
                Expression::Literal(Literal::Bool(value)) => Some(value),
                Expression::Unary {
                    op: UnaryOperator::LogicalNot,
                    expr,
                } => known.get(&expr).map(|value| !value),
                Expression::Binary { op, left, right } => {
                    match (op, known.get(&left), known.get(&right)) {
                        (BinaryOperator::Equal, Some(a), Some(b)) => Some(a == b),
                        (
                            BinaryOperator::NotEqual | BinaryOperator::ExclusiveOr,
                            Some(a),
                            Some(b),
                        ) => Some(a != b),
                        (BinaryOperator::LogicalAnd | BinaryOperator::And, Some(false), _)
                        | (BinaryOperator::LogicalAnd | BinaryOperator::And, _, Some(false)) => {
                            Some(false)
                        }
                        (
                            BinaryOperator::LogicalAnd | BinaryOperator::And,
                            Some(true),
                            Some(true),
                        ) => Some(true),
                        (
                            BinaryOperator::LogicalOr | BinaryOperator::InclusiveOr,
                            Some(true),
                            _,
                        )
                        | (
                            BinaryOperator::LogicalOr | BinaryOperator::InclusiveOr,
                            _,
                            Some(true),
                        ) => Some(true),
                        (
                            BinaryOperator::LogicalOr | BinaryOperator::InclusiveOr,
                            Some(false),
                            Some(false),
                        ) => Some(false),
                        _ => None,
                    }
                }
                Expression::Load { pointer } => match function.expressions[pointer] {
                    Expression::LocalVariable(local) => fixed_local(local, &known),
                    _ => None,
                },
                _ => None,
            };
            if let Some(value) = value {
                known.insert(handle, value);
            }
        }
    }
    known
}

/// Point every use of a `select` with a fixed condition at the value it
/// picks.
fn alias_selects(
    function: &mut Function,
    handles: &[Handle<Expression>],
    known: &HashMap<Handle<Expression>, bool>,
) -> bool {
    let mut picked: HashMap<Handle<Expression>, Handle<Expression>> = HashMap::new();
    for &handle in handles {
        if let Expression::Select {
            condition,
            accept,
            reject,
        } = function.expressions[handle]
        {
            if let Some(value) = known.get(&condition) {
                let pick = if *value { accept } else { reject };
                picked.insert(handle, picked.get(&pick).copied().unwrap_or(pick));
            }
        }
    }
    let mut changed = false;
    let mut redirect = |operand: &mut Handle<Expression>| {
        if let Some(&pick) = picked.get(operand) {
            *operand = pick;
            changed = true;
        }
    };
    for &handle in handles {
        operands(&mut function.expressions[handle], &mut redirect);
    }
    let mut body = std::mem::take(&mut function.body);
    statement_operands(&mut body, &mut redirect);
    function.body = body;
    changed
}

/// Put the taken side of each branch with a fixed condition in its place.
fn settle_branches(block: &mut Block, known: &HashMap<Handle<Expression>, bool>) -> bool {
    let mut changed = false;
    let mut settled = Block::with_capacity(block.len());
    for (statement, span) in std::mem::take(block).span_into_iter() {
        match statement {
            Statement::If {
                condition,
                mut accept,
                mut reject,
            } => {
                changed |= settle_branches(&mut accept, known);
                changed |= settle_branches(&mut reject, known);
                match known.get(&condition) {
                    Some(value) => {
                        changed = true;
                        let taken = if *value { accept } else { reject };
                        // Nothing may follow a block that always leaves.
                        let leaves = leaves(&taken);
                        if !taken.is_empty() {
                            settled.push(Statement::Block(taken), span);
                        }
                        if leaves {
                            break;
                        }
                    }
                    None => settled.push(
                        Statement::If {
                            condition,
                            accept,
                            reject,
                        },
                        span,
                    ),
                }
            }
            Statement::Block(mut inner) => {
                changed |= settle_branches(&mut inner, known);
                settled.push(Statement::Block(inner), span);
            }
            Statement::Loop {
                mut body,
                mut continuing,
                break_if,
            } => {
                changed |= settle_branches(&mut body, known);
                changed |= settle_branches(&mut continuing, known);
                settled.push(
                    Statement::Loop {
                        body,
                        continuing,
                        break_if,
                    },
                    span,
                );
            }
            other => settled.push(other, span),
        }
    }
    *block = settled;
    changed
}

/// Whether a block always returns or leaves its loop.
fn leaves(block: &Block) -> bool {
    match block.last() {
        Some(Statement::Return { .. } | Statement::Break | Statement::Continue) => true,
        Some(Statement::Block(inner)) => leaves(inner),
        Some(Statement::If { accept, reject, .. }) => leaves(accept) && leaves(reject),
        _ => false,
    }
}

/// Drop calls and stores whose result nothing reads, and the names of
/// values nothing reads. Every function a checked source may call only
/// computes its result, so a call without a reader does nothing.
fn drop_unused(function: &mut Function) -> bool {
    let mut live: HashSet<Handle<Expression>> = HashSet::new();
    let mut read: HashSet<Handle<LocalVariable>> = HashSet::new();
    let mut calls: HashMap<Handle<Expression>, Vec<Handle<Expression>>> = HashMap::new();
    let mut stores: Vec<(Handle<Expression>, Handle<Expression>)> = Vec::new();
    let mut waiting: Vec<Handle<Expression>> = Vec::new();
    each_statement(&function.body, &mut |statement| match statement {
        Statement::If { condition, .. } => waiting.push(*condition),
        Statement::Return { value } => waiting.extend(value),
        Statement::Loop { break_if, .. } => waiting.extend(break_if),
        Statement::Store { pointer, value } => stores.push((*pointer, *value)),
        Statement::Call {
            arguments,
            result: Some(result),
            ..
        } => {
            calls.insert(*result, arguments.clone());
        }
        _ => {}
    });
    waiting.extend(
        function
            .local_variables
            .iter()
            .filter_map(|(_, local)| local.init),
    );
    loop {
        while let Some(handle) = waiting.pop() {
            if !live.insert(handle) {
                continue;
            }
            if let Some(arguments) = calls.get(&handle) {
                waiting.extend(arguments);
            }
            if let Expression::Load { pointer } = function.expressions[handle] {
                read.extend(root(function, pointer));
            }
            let mut expression = function.expressions[handle].clone();
            operands(&mut expression, &mut |operand| waiting.push(*operand));
        }
        // A store to a variable something reads makes its value live.
        stores.retain(|&(pointer, value)| {
            let wanted = root(function, pointer).is_none_or(|local| read.contains(&local));
            if wanted {
                waiting.extend([pointer, value]);
            }
            !wanted
        });
        if waiting.is_empty() {
            break;
        }
    }
    let unread: HashSet<_> = stores.into_iter().collect();
    let mut changed = false;
    let mut body = std::mem::take(&mut function.body);
    retain(&mut body, &mut |statement| {
        let keep = match statement {
            Statement::Call {
                result: Some(result),
                ..
            } => live.contains(result),
            Statement::Store { pointer, value } => !unread.contains(&(*pointer, *value)),
            Statement::If { accept, reject, .. } => !(accept.is_empty() && reject.is_empty()),
            Statement::Block(inner) => !inner.is_empty(),
            _ => true,
        };
        changed |= !keep;
        keep
    });
    function.body = body;
    function
        .named_expressions
        .retain(|handle, _| live.contains(handle));
    changed
}

/// The variable a pointer reaches: itself or one of its components.
fn root(function: &Function, pointer: Handle<Expression>) -> Option<Handle<LocalVariable>> {
    match function.expressions[pointer] {
        Expression::LocalVariable(local) => Some(local),
        Expression::AccessIndex { base, .. } => root(function, base),
        _ => None,
    }
}

/// Each function a function calls.
pub(crate) fn each_call(function: &Function, visit: &mut impl FnMut(Handle<Function>)) {
    each_statement(&function.body, &mut |statement| {
        if let Statement::Call { function, .. } = statement {
            visit(*function);
        }
    });
}

fn each_statement(block: &Block, visit: &mut impl FnMut(&Statement)) {
    for statement in block {
        visit(statement);
        match statement {
            Statement::Block(inner) => each_statement(inner, visit),
            Statement::If { accept, reject, .. } => {
                each_statement(accept, visit);
                each_statement(reject, visit);
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                each_statement(body, visit);
                each_statement(continuing, visit);
            }
            _ => {}
        }
    }
}

/// Keep the statements `keep` accepts, inner blocks first.
fn retain(block: &mut Block, keep: &mut impl FnMut(&Statement) -> bool) {
    let mut kept = Block::with_capacity(block.len());
    for (mut statement, span) in std::mem::take(block).span_into_iter() {
        match &mut statement {
            Statement::Block(inner) => retain(inner, keep),
            Statement::If { accept, reject, .. } => {
                retain(accept, keep);
                retain(reject, keep);
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                retain(body, keep);
                retain(continuing, keep);
            }
            _ => {}
        }
        if keep(&statement) {
            kept.push(statement, span);
        }
    }
    *block = kept;
}

fn statement_operands(block: &mut Block, visit: &mut impl FnMut(&mut Handle<Expression>)) {
    for statement in block.iter_mut() {
        match statement {
            Statement::Block(inner) => statement_operands(inner, visit),
            Statement::If {
                condition,
                accept,
                reject,
            } => {
                visit(condition);
                statement_operands(accept, visit);
                statement_operands(reject, visit);
            }
            Statement::Loop {
                body,
                continuing,
                break_if,
            } => {
                statement_operands(body, visit);
                statement_operands(continuing, visit);
                if let Some(condition) = break_if {
                    visit(condition);
                }
            }
            Statement::Return { value: Some(value) } => visit(value),
            Statement::Store { pointer, value } => {
                visit(pointer);
                visit(value);
            }
            Statement::Call { arguments, .. } => arguments.iter_mut().for_each(&mut *visit),
            _ => {}
        }
    }
}

/// The expressions one of the kinds a checked source may hold is made of.
fn operands(expression: &mut Expression, visit: &mut impl FnMut(&mut Handle<Expression>)) {
    match expression {
        Expression::Compose { components, .. } => components.iter_mut().for_each(visit),
        Expression::AccessIndex { base, .. } => visit(base),
        Expression::Splat { value, .. } => visit(value),
        Expression::Swizzle { vector, .. } => visit(vector),
        Expression::Load { pointer } => visit(pointer),
        Expression::Unary { expr, .. } | Expression::As { expr, .. } => visit(expr),
        Expression::Binary { left, right, .. } => {
            visit(left);
            visit(right);
        }
        Expression::Select {
            condition,
            accept,
            reject,
        } => {
            visit(condition);
            visit(accept);
            visit(reject);
        }
        Expression::Relational { argument, .. } => visit(argument),
        Expression::Math {
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => {
            visit(arg);
            for argument in [arg1, arg2, arg3].into_iter().flatten() {
                visit(argument);
            }
        }
        _ => {}
    }
}
