//! The rules a material shader's functions follow beyond straight-line
//! code: mutable locals, branches, counted loops and helper functions.
//! Each form is accepted by an explicit rule on Naga's IR; anything else
//! is refused. A loop's turns are proved from constants, recursion is
//! refused on the call graph and one cost budget covers the whole source,
//! so a shader cannot hang the GPU or the compiler.
use wgpu::naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, Module, Scalar,
    ScalarKind, Span, Statement, TypeInner, UnaryOperator,
};

/// Functions of its own a source may declare beside the hooks.
pub(super) const MAX_HELPERS: usize = 8;
/// The most turns one loop may run.
pub(super) const MAX_TURNS: i64 = 64;
/// How deep loops may nest in one function.
const MAX_LOOP_DEPTH: usize = 2;
/// How deep blocks may nest in one function; keeps the walk's recursion
/// short on any thread.
const MAX_BLOCK_DEPTH: usize = 16;
/// The most work a whole source may do for one pixel: each expression
/// evaluated, times the turns of the loops around it, across calls.
///
/// Measured with `material_cost_probe.rs` on 2026-12-16: a floor filling a
/// 1920x1080 view on Intel Iris Xe (RPL-P, Mesa), debug build, load
/// average 6 to 13. The Scene pass took 0.98 ms without a shader and 3.0,
/// 12.4, 46.5 and 187 ms at costs 1,546, 6,175, 24,691 and 98,755 (the
/// last three with this limit lifted for the run): about 1.9 ms per 1,000.
/// At 4,096 a material covering the whole view costs about 7.6 ms there,
/// under half a 60 Hz frame. Straight-line sources within 8 KiB and 1,024
/// expressions a function stay within it in practice.
pub(super) const MAX_COST: u64 = 4_096;

/// Where a source breaks a rule, and the message.
pub(super) type Refusal = (Span, String);

const STATEMENTS: &str =
    "expected let, var, assignment, if, for, break, continue, return or a call";
const LOOP_SHAPE: &str = "expected for (var i = A; i < B; i += C) with constant A, B and C";
const READ_ONLY: &str =
    "a Shader Value cannot be written in a shader; a script sets it with host.shader.set";
const INTEGERS: &str = "integers may only count a for loop; use f32(i) in arithmetic";

/// A call one function makes.
pub(super) struct Call {
    pub(super) function: Handle<Function>,
    pub(super) span: Span,
    /// How many times it runs for one call of the caller: the product of
    /// the turns of the loops around it.
    pub(super) times: u64,
}

/// What the walk of one function found.
#[derive(Default)]
pub(super) struct Walked {
    pub(super) calls: Vec<Call>,
    /// Expressions it evaluates, each times the turns of the loops around
    /// it, without what its calls cost.
    pub(super) own_cost: u64,
    /// The counters of its for loops.
    pub(super) counters: Vec<Handle<LocalVariable>>,
}

/// Check one function's statements and find its calls, counters and cost.
pub(super) fn walk(
    module: &Module,
    function: &Function,
    function_span: Span,
    name: &str,
) -> Result<Walked, Refusal> {
    let mut walker = Walker {
        module,
        function,
        function_span,
        name,
        walked: Walked::default(),
    };
    walker.block(&function.body, 1, 0, 0)?;
    for (handle, local) in function.local_variables.iter() {
        let span = function.local_variables.get_span(handle);
        match &module.types[local.ty].inner {
            ty if super::screen_color::allowed_type(ty) => {}
            ty if integer(ty).is_some() => {
                if !walker.walked.counters.contains(&handle) {
                    return Err((span, INTEGERS.into()));
                }
            }
            _ => {
                return Err((
                    span,
                    "a var must be f32 or bool, or a vector of them".into(),
                ))
            }
        }
    }
    Ok(walker.walked)
}

struct Walker<'a> {
    module: &'a Module,
    function: &'a Function,
    function_span: Span,
    name: &'a str,
    walked: Walked,
}

/// What a counted loop's analysis found.
struct Counted {
    counter: Handle<LocalVariable>,
    turns: i64,
}

impl Walker<'_> {
    fn add(&mut self, times: u64, cost: u64) {
        self.walked.own_cost = self
            .walked
            .own_cost
            .saturating_add(times.saturating_mul(cost));
    }

    /// `times` is how often the block runs per call; `loops` how many loops
    /// hold it.
    fn block(
        &mut self,
        block: &Block,
        times: u64,
        loops: usize,
        depth: usize,
    ) -> Result<(), Refusal> {
        if depth > MAX_BLOCK_DEPTH {
            return Err((
                self.function_span,
                format!("blocks may nest at most {MAX_BLOCK_DEPTH} deep"),
            ));
        }
        let statements: Vec<_> = block.span_iter().collect();
        for (index, &(statement, &span)) in statements.iter().enumerate() {
            match statement {
                Statement::Emit(range) => self.add(times, range.clone().count() as u64),
                Statement::Block(inner) => self.block(inner, times, loops, depth + 1)?,
                Statement::If { accept, reject, .. } => {
                    self.add(times, 1);
                    self.block(accept, times, loops, depth + 1)?;
                    self.block(reject, times, loops, depth + 1)?;
                }
                Statement::Loop {
                    body,
                    continuing,
                    break_if,
                } => {
                    if loops >= MAX_LOOP_DEPTH {
                        return Err((
                            span,
                            format!("loops may nest at most {MAX_LOOP_DEPTH} deep"),
                        ));
                    }
                    let counted =
                        self.counted(&statements[..index], span, body, continuing, *break_if)?;
                    self.walked.counters.push(counted.counter);
                    let inner = times.saturating_mul(counted.turns as u64);
                    self.block(body, inner, loops + 1, depth + 1)?;
                    // The step: its expressions and its store.
                    for step in continuing.iter() {
                        match step {
                            Statement::Emit(range) => self.add(inner, range.clone().count() as u64),
                            _ => self.add(inner, 1),
                        }
                    }
                }
                Statement::Break | Statement::Continue | Statement::Return { value: Some(_) } => {}
                // Naga ends a path that has no return with an empty one.
                Statement::Return { value: None } => {
                    return Err((
                        self.function_span,
                        format!("{} must return a value on every path", self.name),
                    ))
                }
                Statement::Store { pointer, .. } => {
                    let Some(local) = self.local(*pointer) else {
                        return Err((
                            span,
                            if self.reads_shared(*pointer) {
                                READ_ONLY.into()
                            } else {
                                STATEMENTS.into()
                            },
                        ));
                    };
                    if self.walked.counters.contains(&local) {
                        return Err((
                            span,
                            format!(
                                "the loop counter {} may change only in its for statement's step",
                                self.local_name(local)
                            ),
                        ));
                    }
                    self.add(times, 1);
                }
                Statement::Call {
                    function,
                    result: Some(_),
                    ..
                } => self.walked.calls.push(Call {
                    function: *function,
                    span,
                    times,
                }),
                Statement::Call { result: None, .. } => {
                    return Err((span, "a call's value must be used".into()))
                }
                _ => return Err((span, STATEMENTS.into())),
            }
        }
        Ok(())
    }

    /// The var a pointer reaches: itself or one of its components.
    fn local(&self, pointer: Handle<Expression>) -> Option<Handle<LocalVariable>> {
        match self.function.expressions[pointer] {
            Expression::LocalVariable(local) => Some(local),
            Expression::AccessIndex { base, .. } => match self.function.expressions[base] {
                Expression::LocalVariable(local) => Some(local),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether a pointer reaches a Shader Value: the only global variables
    /// a checked source has are their stand-ins.
    fn reads_shared(&self, pointer: Handle<Expression>) -> bool {
        match self.function.expressions[pointer] {
            Expression::GlobalVariable(_) => true,
            Expression::AccessIndex { base, .. } => self.reads_shared(base),
            _ => false,
        }
    }

    fn local_name(&self, local: Handle<LocalVariable>) -> &str {
        self.function.local_variables[local]
            .name
            .as_deref()
            .unwrap_or("i")
    }

    /// The var an expression reads whole.
    fn loads(&self, expression: Handle<Expression>) -> Option<Handle<LocalVariable>> {
        match self.function.expressions[expression] {
            Expression::Load { pointer } => match self.function.expressions[pointer] {
                Expression::LocalVariable(local) => Some(local),
                _ => None,
            },
            _ => None,
        }
    }

    /// An integer constant's value.
    fn constant(&self, expression: Handle<Expression>) -> Option<i64> {
        match self.function.expressions[expression] {
            Expression::Literal(Literal::I32(value)) => Some(value.into()),
            Expression::Literal(Literal::U32(value)) => Some(value.into()),
            Expression::ZeroValue(ty) => integer(&self.module.types[ty].inner).map(|_| 0),
            _ => None,
        }
    }

    /// Prove a loop is a counted `for` and find its turns. Naga lowers
    /// `for (init; test; step) { body }` to `init` before a `loop` whose
    /// body is `if test {} else { break; }` then `{ body }`, with `step` in
    /// its continuing block. `while` and `loop` are refused by name before
    /// this; a loop that does not have this exact shape is refused here.
    fn counted(
        &self,
        before: &[(&Statement, &Span)],
        span: Span,
        body: &Block,
        continuing: &Block,
        break_if: Option<Handle<Expression>>,
    ) -> Result<Counted, Refusal> {
        let shape = || (span, LOOP_SHAPE.to_owned());
        if break_if.is_some() {
            return Err(shape());
        }
        // The step: one store of the counter plus or minus a constant.
        let mut steps = continuing
            .iter()
            .filter(|statement| !matches!(statement, Statement::Emit(_)));
        let (Some(Statement::Store { pointer, value }), None) = (steps.next(), steps.next()) else {
            return Err(shape());
        };
        let Some(counter) = (match self.function.expressions[*pointer] {
            Expression::LocalVariable(local) => Some(local),
            _ => None,
        }) else {
            return Err(shape());
        };
        let step = match self.function.expressions[*value] {
            Expression::Binary {
                op: op @ (BinaryOperator::Add | BinaryOperator::Subtract),
                left,
                right,
            } if self.loads(left) == Some(counter) => {
                let step = self.constant(right).ok_or_else(shape)?;
                if op == BinaryOperator::Subtract {
                    -step
                } else {
                    step
                }
            }
            _ => return Err(shape()),
        };
        // The test, first: the counter against a constant, breaking when
        // it fails; then the body as one block.
        let mut parts = body
            .iter()
            .filter(|statement| !matches!(statement, Statement::Emit(_)));
        let (
            Some(Statement::If {
                condition,
                accept,
                reject,
            }),
            Some(Statement::Block(_)),
            None,
        ) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(shape());
        };
        if !accept.is_empty() || reject.len() != 1 || !matches!(reject[0], Statement::Break) {
            return Err(shape());
        }
        let (test, bound) = match self.function.expressions[*condition] {
            Expression::Binary {
                op:
                    op @ (BinaryOperator::Less
                    | BinaryOperator::LessEqual
                    | BinaryOperator::Greater
                    | BinaryOperator::GreaterEqual
                    | BinaryOperator::NotEqual),
                left,
                right,
            } if self.loads(left) == Some(counter) => (op, self.constant(right).ok_or_else(shape)?),
            _ => return Err(shape()),
        };
        // The counter is the for statement's own integer var.
        let local = &self.function.local_variables[counter];
        let Some(kind) = integer(&self.module.types[local.ty].inner) else {
            return Err(shape());
        };
        if !within(self.function.local_variables.get_span(counter), span) {
            return Err(shape());
        }
        // It starts from its declaration's value: a store just before the
        // loop inside another loop, else the var's own initial value.
        let stored = before
            .iter()
            .rev()
            .find(|(statement, _)| !matches!(statement, Statement::Emit(_)))
            .and_then(|(statement, _)| match statement {
                Statement::Store { pointer, value } if self.local(*pointer) == Some(counter) => {
                    Some(*value)
                }
                _ => None,
            });
        let start = match stored.or(local.init) {
            Some(value) => self.constant(value).ok_or_else(shape)?,
            None => 0,
        };
        let turns = turns(kind, start, test, bound, step).ok_or_else(|| {
            (
                span,
                format!("this for loop runs more than {MAX_TURNS} turns; at most {MAX_TURNS}"),
            )
        })?;
        Ok(Counted { counter, turns })
    }
}

/// The integer kind of a 32-bit integer scalar type.
fn integer(ty: &TypeInner) -> Option<ScalarKind> {
    match *ty {
        TypeInner::Scalar(Scalar {
            kind: kind @ (ScalarKind::Sint | ScalarKind::Uint),
            width: 4,
        }) => Some(kind),
        _ => None,
    }
}

fn within(inner: Span, outer: Span) -> bool {
    match (inner.to_range(), outer.to_range()) {
        (Some(inner), Some(outer)) => outer.start <= inner.start && inner.end <= outer.end,
        _ => false,
    }
}

/// How many turns a loop runs, counting in the counter's own wrapping
/// arithmetic, or `None` past [`MAX_TURNS`].
fn turns(kind: ScalarKind, start: i64, test: BinaryOperator, bound: i64, step: i64) -> Option<i64> {
    let wrap = |value: i64| match kind {
        ScalarKind::Uint => i64::from(value as u32),
        _ => i64::from(value as i32),
    };
    let holds = |value: i64| match test {
        BinaryOperator::Less => value < bound,
        BinaryOperator::LessEqual => value <= bound,
        BinaryOperator::Greater => value > bound,
        BinaryOperator::GreaterEqual => value >= bound,
        _ => value != bound,
    };
    let mut value = wrap(start);
    for turn in 0..=MAX_TURNS {
        if !holds(value) {
            return Some(turn);
        }
        value = wrap(value + step);
    }
    None
}

/// Whether an expression is allowed in a structured function: the
/// straight-line forms, plus reading and naming vars, a helper's result
/// and integer counting.
pub(super) fn allowed_expression(
    expression: &Expression,
    ty: &TypeInner,
    module: &Module,
    helper_or_builtin: impl Fn(Handle<Function>) -> bool,
) -> Result<(), &'static str> {
    const FLOAT: &str = "expected a pure floating-point scalar or vector expression";
    let allowed = match expression {
        Expression::CallResult(function) => helper_or_builtin(*function),
        Expression::LocalVariable(_) | Expression::Load { .. } => true,
        // Shader Values and switches: the caller counts every declaration.
        Expression::GlobalVariable(_) | Expression::Override(_) => true,
        Expression::Literal(Literal::I32(_) | Literal::U32(_)) => true,
        other => super::screen_color::allowed_expression(other),
    };
    if !allowed {
        return Err(FLOAT);
    }
    let pointee = match *ty {
        TypeInner::Pointer { base, .. } => &module.types[base].inner,
        TypeInner::ValuePointer {
            size: None, scalar, ..
        } => {
            return if matches!(scalar, Scalar::F32 | Scalar::BOOL) {
                Ok(())
            } else {
                Err(FLOAT)
            }
        }
        ref other => other,
    };
    if super::screen_color::allowed_type(pointee) {
        return Ok(());
    }
    if integer(pointee).is_some() {
        // Integers come only from constants and counters; they add,
        // subtract, multiply, take a remainder, compare and convert to f32.
        return match expression {
            Expression::Literal(_)
            | Expression::ZeroValue(_)
            | Expression::LocalVariable(_)
            | Expression::Load { .. }
            | Expression::Unary {
                op: UnaryOperator::Negate,
                ..
            }
            | Expression::Binary {
                op:
                    BinaryOperator::Add
                    | BinaryOperator::Subtract
                    | BinaryOperator::Multiply
                    | BinaryOperator::Modulo,
                ..
            } => Ok(()),
            _ => Err(INTEGERS),
        };
    }
    Err(FLOAT)
}

/// What a call reaches.
#[derive(Clone, Copy)]
pub(super) enum Callee {
    /// A hook: never callable.
    Hook,
    /// The index of an authored helper.
    Helper(usize),
    /// An engine function: whether it is arithmetic alone, and its name.
    Builtin { pure: bool, name: &'static str },
}

/// One authored function and its walk.
pub(super) struct Authored<'a> {
    pub(super) name: &'a str,
    pub(super) span: Span,
    /// For a hook, whether it may call the engine's functions; `None` for
    /// a helper.
    pub(super) engine_calls: Option<bool>,
    pub(super) walked: Walked,
}

/// Check the calls between authored functions and return the cost of the
/// whole source, refusing it past [`MAX_COST`]. `functions` holds the
/// hooks and helpers; `callee` names what a call reaches, with helper
/// indexes into `functions`.
pub(super) fn check_calls(
    label: &str,
    functions: &[Authored],
    callee: impl Fn(Handle<Function>) -> Callee,
) -> Result<u64, Refusal> {
    // Hooks are called only by the engine.
    for function in functions {
        for call in &function.walked.calls {
            if let Callee::Hook = callee(call.function) {
                return Err((
                    call.span,
                    "a hook function cannot be called; move shared code into a helper".into(),
                ));
            }
        }
    }
    let helpers = |function: &Authored| -> Vec<(usize, Span)> {
        function
            .walked
            .calls
            .iter()
            .filter_map(|call| match callee(call.function) {
                Callee::Helper(index) => Some((index, call.span)),
                _ => None,
            })
            .collect()
    };
    // No helper reaches itself. At most 16 functions, so the search is short.
    for (start, function) in functions.iter().enumerate() {
        if function.engine_calls.is_some() {
            continue;
        }
        let mut stack: Vec<(usize, Span)> = helpers(function);
        let mut seen = vec![false; functions.len()];
        while let Some((index, span)) = stack.pop() {
            if index == start {
                return Err((
                    span,
                    format!("recursion is not allowed: {} calls itself", function.name),
                ));
            }
            if !std::mem::replace(&mut seen[index], true) {
                stack.extend(
                    helpers(&functions[index])
                        .into_iter()
                        .map(|(next, _)| (next, span)),
                );
            }
        }
    }
    // Every helper is called from a hook, and helpers a vertex hook calls
    // use no engine function that needs a pixel.
    let mut reached = vec![false; functions.len()];
    for function in functions {
        let Some(engine_calls) = function.engine_calls else {
            continue;
        };
        let mut stack = vec![(function, None::<&str>)];
        let mut seen = vec![false; functions.len()];
        while let Some((current, through)) = stack.pop() {
            for call in &current.walked.calls {
                match callee(call.function) {
                    Callee::Helper(index) => {
                        reached[index] = true;
                        if !std::mem::replace(&mut seen[index], true) {
                            stack.push((&functions[index], Some(functions[index].name)));
                        }
                    }
                    Callee::Builtin { pure: false, name } if !engine_calls => {
                        let through =
                            through.map_or_else(String::new, |helper| format!(" through {helper}"));
                        return Err((
                            call.span,
                            format!(
                                "{} cannot call {name}{through}: it runs on vertices, where engine functions are not available",
                                function.name
                            ),
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(unused) = functions
        .iter()
        .zip(&reached)
        .find(|(function, reached)| function.engine_calls.is_none() && !**reached)
    {
        return Err((
            unused.0.span,
            format!("{} is not called from any hook function", unused.0.name),
        ));
    }
    // The cost: each function's own work plus, for each call, its times
    // the callee's cost. Helpers are acyclic, so callees settle first.
    let mut costs: Vec<Option<u64>> = vec![None; functions.len()];
    // Repeatedly settle functions whose helper callees are settled: one
    // pass per function at most.
    for _ in 0..functions.len() {
        for (index, function) in functions.iter().enumerate() {
            if costs[index].is_some() {
                continue;
            }
            let mut cost = Some(function.walked.own_cost);
            for call in &function.walked.calls {
                let each = match callee(call.function) {
                    Callee::Helper(helper) => costs[helper].map(|cost| cost.saturating_add(1)),
                    _ => Some(1),
                };
                cost = cost
                    .zip(each)
                    .map(|(cost, each)| cost.saturating_add(call.times.saturating_mul(each)));
            }
            costs[index] = cost;
        }
    }
    let hooks = functions
        .iter()
        .zip(&costs)
        .filter(|(function, _)| function.engine_calls.is_some());
    let total = hooks
        .clone()
        .map(|(_, cost)| cost.unwrap_or(u64::MAX))
        .fold(0_u64, u64::saturating_add);
    if total > MAX_COST {
        let (costliest, _) = hooks
            .max_by_key(|(_, cost)| cost.unwrap_or(u64::MAX))
            .expect("a source has a hook");
        return Err((
            costliest.span,
            format!(
                "{label} costs {total} operations a pixel; at most {MAX_COST}: shorten its loops"
            ),
        ));
    }
    Ok(total)
}

/// The first statement in a function's text that no rule allows, by its
/// leading word, with its byte range and the message. Naga folds `const`
/// and `const_assert` away and lowers `while` and `loop` to the same IR as
/// `for`, so these are refused from the text; everything else is refused
/// on the IR.
pub(super) fn refused_statement(text: &str) -> Option<(std::ops::Range<usize>, &'static str)> {
    let mut rest = text;
    while let Some(index) = rest.find(['{', '}', ';', '/']) {
        rest = &rest[index..];
        if rest.starts_with("//") || rest.starts_with("/*") {
            rest = super::screen_color::skip_trivia(rest);
            continue;
        }
        let boundary = rest.as_bytes()[0];
        rest = &rest[1..];
        if boundary == b'/' {
            continue;
        }
        let after = super::screen_color::skip_trivia(rest);
        let word = after
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or_default();
        let message = match word {
            "while" => "while is not allowed: use a for loop, such as for (var i = 0; i < 8; i++)",
            "loop" => "loop is not allowed: use a for loop, such as for (var i = 0; i < 8; i++)",
            "switch" => "switch is not allowed: use if and else",
            "const" | "const_assert" => "const is not allowed in a function: use let",
            "discard" => "discard is not allowed: return a value, and cut holes with alpha",
            "_" => "a phony assignment (_ =) is not allowed",
            _ => continue,
        };
        let start = text.len() - after.len();
        return Some((start..start + word.len(), message));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_count_in_the_counters_own_arithmetic() {
        use BinaryOperator as B;
        let int = ScalarKind::Sint;
        assert_eq!(turns(int, 0, B::Less, 8, 1), Some(8));
        assert_eq!(turns(int, 0, B::LessEqual, 8, 2), Some(5));
        assert_eq!(turns(int, 8, B::Greater, 0, -1), Some(8));
        assert_eq!(turns(int, 0, B::NotEqual, 9, 3), Some(3));
        assert_eq!(turns(int, 0, B::Less, 64, 1), Some(64));
        assert_eq!(turns(int, 0, B::Less, 65, 1), None);
        assert_eq!(
            turns(int, 0, B::NotEqual, 9, 2),
            None,
            "steps past its bound"
        );
        assert_eq!(turns(int, 0, B::Less, 8, 0), None, "never moves");
        assert_eq!(turns(int, 0, B::Less, 8, -1), None, "moves away");
        assert_eq!(turns(int, 9, B::Less, 8, 1), Some(0));
        // An unsigned counter wraps below zero instead of ending.
        assert_eq!(turns(ScalarKind::Uint, 3, B::GreaterEqual, 0, -1), None);
        assert_eq!(turns(int, 3, B::GreaterEqual, 0, -1), Some(4));
        // A signed counter wraps at its own limit.
        assert_eq!(turns(int, i64::from(i32::MAX), B::Greater, 0, 1), Some(1));
    }
}
