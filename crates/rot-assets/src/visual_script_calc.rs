//! Calculated values: `{ "calc": "multiply", "args": [{ "var": "speed" }, 2] }`.
//! The operations, what they take and give, the Lua each compiles to, and
//! the sentence the editor shows, such as `speed × 2 + 1`.
//!
//! The rule for a result that is not a finite number (division or remainder
//! by zero, an overflow, normalizing a zero vector): it is 0 (or `[0, 0, 0]`),
//! and the Console shows one warning naming the place, once per object.
use super::{Expr, Get};

/// At most this many calculations inside one another in one value.
pub const MAX_CALC_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Min,
    Max,
    Abs,
    Round,
    Floor,
    Ceil,
    Clamp,
    Random,
    Scale,
    Length,
    Distance,
    Normalize,
    Dot,
}

/// A number or an `[x, y, z]` vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Number,
    Vector,
}

/// A calculation: one operation and its operands, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Calc {
    pub op: CalcOp,
    pub args: Vec<Expr>,
}

impl CalcOp {
    pub const ALL: [Self; 18] = [
        Self::Add,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Remainder,
        Self::Min,
        Self::Max,
        Self::Abs,
        Self::Round,
        Self::Floor,
        Self::Ceil,
        Self::Clamp,
        Self::Random,
        Self::Scale,
        Self::Length,
        Self::Distance,
        Self::Normalize,
        Self::Dot,
    ];

    /// The name in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Multiply => "multiply",
            Self::Divide => "divide",
            Self::Remainder => "remainder",
            Self::Min => "min",
            Self::Max => "max",
            Self::Abs => "abs",
            Self::Round => "round",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Clamp => "clamp",
            Self::Random => "random",
            Self::Scale => "scale",
            Self::Length => "length",
            Self::Distance => "distance",
            Self::Normalize => "normalize",
            Self::Dot => "dot",
        }
    }

    /// The name in words, for the editor.
    pub fn title(self) -> &'static str {
        match self {
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Multiply => "Multiply",
            Self::Divide => "Divide",
            Self::Remainder => "Remainder",
            Self::Min => "Minimum",
            Self::Max => "Maximum",
            Self::Abs => "Absolute",
            Self::Round => "Round",
            Self::Floor => "Floor",
            Self::Ceil => "Ceiling",
            Self::Clamp => "Clamp",
            Self::Random => "Random",
            Self::Scale => "Scale",
            Self::Length => "Length",
            Self::Distance => "Distance",
            Self::Normalize => "Normalize",
            Self::Dot => "Dot",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Add => "Two numbers or two vectors added.",
            Self::Subtract => "The second number or vector taken from the first.",
            Self::Multiply => "Two numbers multiplied.",
            Self::Divide => "The first number divided by the second. By zero: 0 and a warning.",
            Self::Remainder => {
                "What is left after dividing; it has the sign of the second number. By zero: 0."
            }
            Self::Min => "The smaller of two numbers.",
            Self::Max => "The larger of two numbers.",
            Self::Abs => "The number without its sign.",
            Self::Round => "The nearest whole number; halves round away from zero.",
            Self::Floor => "The whole number at or below.",
            Self::Ceil => "The whole number at or above.",
            Self::Clamp => "The number kept between a minimum and a maximum.",
            Self::Random => {
                "A number from the first up to the second, from the game's seeded random."
            }
            Self::Scale => "A vector multiplied by a number.",
            Self::Length => "A vector's length.",
            Self::Distance => "The distance between two points.",
            Self::Normalize => {
                "A vector in the same direction with length 1. A zero vector gives zero."
            }
            Self::Dot => "The dot product of two vectors.",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.name() == name)
    }

    pub fn arity(self) -> usize {
        self.operands(Shape::Number).0.len()
    }

    /// The operand shapes and the result. Add and Subtract follow their
    /// first operand; the rest always take the same shapes.
    pub fn operands(self, first: Shape) -> (&'static [Shape], Shape) {
        use Shape::{Number as N, Vector as V};
        match self {
            Self::Add | Self::Subtract if first == V => (&[V, V], V),
            Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Divide
            | Self::Remainder
            | Self::Min
            | Self::Max
            | Self::Random => (&[N, N], N),
            Self::Abs | Self::Round | Self::Floor | Self::Ceil => (&[N], N),
            Self::Clamp => (&[N, N, N], N),
            Self::Scale => (&[V, N], V),
            Self::Length => (&[V], N),
            Self::Distance | Self::Dot => (&[V, V], N),
            Self::Normalize => (&[V], V),
        }
    }

    /// Whether this operation can give `result`.
    pub fn gives(self, result: Shape) -> bool {
        self.operands(Shape::Number).1 == result || self.operands(Shape::Vector).1 == result
    }

    /// The operator between operands in a sentence, and how tightly it binds.
    fn infix(self) -> Option<(&'static str, u8)> {
        Some(match self {
            Self::Add => ("+", 1),
            Self::Subtract => ("\u{2212}", 1),
            Self::Multiply | Self::Scale => ("\u{00d7}", 2),
            Self::Divide => ("\u{00f7}", 2),
            Self::Remainder => ("mod", 2),
            _ => return None,
        })
    }

    /// The Lua for this operation on operand code `args` with result `shape`.
    /// `at` is the quoted place for warnings.
    pub(super) fn lua(self, args: &[String], result: Shape, at: &str) -> String {
        let a = args.first().map_or("0", String::as_str);
        let b = args.get(1).map_or("0", String::as_str);
        match (self, result) {
            (Self::Add, Shape::Vector) => format!("vadd(host, {a}, {b}, {at})"),
            (Self::Subtract, Shape::Vector) => format!("vsub(host, {a}, {b}, {at})"),
            (Self::Add, _) => format!("finite(host, {a} + {b}, {at})"),
            (Self::Subtract, _) => format!("finite(host, {a} - {b}, {at})"),
            (Self::Multiply, _) => format!("finite(host, {a} * {b}, {at})"),
            (Self::Divide, _) => format!("divide(host, {a}, {b}, {at})"),
            (Self::Remainder, _) => format!("remainder(host, {a}, {b}, {at})"),
            (Self::Min, _) => format!("math.min({a}, {b})"),
            (Self::Max, _) => format!("math.max({a}, {b})"),
            (Self::Abs, _) => format!("math.abs({a})"),
            (Self::Round, _) => format!("round({a})"),
            (Self::Floor, _) => format!("math.floor({a})"),
            (Self::Ceil, _) => format!("math.ceil({a})"),
            (Self::Clamp, _) => format!(
                "clamp({a}, {b}, {})",
                args.get(2).map_or("0", String::as_str)
            ),
            (Self::Random, _) => format!("between(host, {a}, {b}, {at})"),
            (Self::Scale, _) => format!("vscale(host, {a}, {b}, {at})"),
            (Self::Length, _) => format!("finite(host, vlength({a}), {at})"),
            (Self::Distance, _) => {
                format!("finite(host, vlength(vsub(host, {a}, {b}, {at})), {at})")
            }
            (Self::Normalize, _) => format!("normalize(host, {a}, {at})"),
            (Self::Dot, _) => format!("vdot(host, {a}, {b}, {at})"),
        }
    }
}

/// Helpers the Lua of a script with calculations starts with. Every one
/// that can give a non-finite number goes through `finite`.
pub(super) const LUA_HELPERS: &str = "\
local function finite(host, n, at)
    if n ~= n or n == math.huge or n == -math.huge then
        warn_once(host, at, at .. \": the result is not a finite number; using 0\")
        return 0
    end
    return n
end
local function divide(host, a, b, at)
    if b == 0 then
        warn_once(host, at, at .. \": division by zero; using 0\")
        return 0
    end
    return finite(host, a / b, at)
end
local function remainder(host, a, b, at)
    if b == 0 then
        warn_once(host, at, at .. \": remainder by zero; using 0\")
        return 0
    end
    return finite(host, a % b, at)
end
local function round(n)
    if n >= 0 then
        return math.floor(n + 0.5)
    end
    return -math.floor(-n + 0.5)
end
local function clamp(n, low, high)
    return math.max(low, math.min(high, n))
end
local function between(host, low, high, at)
    return finite(host, low + math.random() * (high - low), at)
end
local function vector(host, x, y, z, at)
    return { finite(host, x, at), finite(host, y, at), finite(host, z, at) }
end
local function vadd(host, a, b, at)
    return vector(host, a[1] + b[1], a[2] + b[2], a[3] + b[3], at)
end
local function vsub(host, a, b, at)
    return vector(host, a[1] - b[1], a[2] - b[2], a[3] - b[3], at)
end
local function vscale(host, a, n, at)
    return vector(host, a[1] * n, a[2] * n, a[3] * n, at)
end
local function vlength(a)
    return math.sqrt(a[1] * a[1] + a[2] * a[2] + a[3] * a[3])
end
local function vdot(host, a, b, at)
    return finite(host, a[1] * b[1] + a[2] * b[2] + a[3] * b[3], at)
end
local function normalize(host, a, at)
    local length = vlength(a)
    if length == 0 or length ~= length or length == math.huge then
        warn_once(host, at, at .. \": cannot normalize a zero vector; using [0, 0, 0]\")
        return { 0, 0, 0 }
    end
    return { a[1] / length, a[2] / length, a[3] / length }
end
";

fn number_words(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// A value as the editor reads it out, such as `speed × 2 + 1` or
/// `clamp(height, 0, 10)`.
pub fn sentence(expr: &Expr) -> String {
    phrase(expr, 0, false)
}

/// `expr` inside an operator that binds as tightly as `outer`. `right` is
/// true for the right side, where an equal binding needs brackets too.
fn phrase(expr: &Expr, outer: u8, right: bool) -> String {
    match expr {
        Expr::Number(value) => number_words(*value),
        Expr::Bool(flag) => flag.to_string(),
        Expr::Text(text) => format!("\u{201c}{text}\u{201d}"),
        Expr::Vector(items) => format!(
            "[{}, {}, {}]",
            phrase(&items[0], 0, false),
            phrase(&items[1], 0, false),
            phrase(&items[2], 0, false)
        ),
        Expr::Var(name) | Expr::Game(name, _) | Expr::Input(name) => name.clone(),
        Expr::Property(read) => {
            let property = read.row().map_or_else(
                || format!("{} {}", read.component, read.field),
                |row| format!("{} {}", row.component_title, row.label),
            );
            match read.target.as_deref() {
                None | Some("self") => property,
                Some("other") => format!("Other's {property}"),
                Some(super::CURRENT_OBJECT_TARGET) => format!("Current Object's {property}"),
                Some(target) => format!("{target}'s {property}"),
            }
        }
        Expr::Get(get) => match get {
            Get::TickLength => "Tick Length".into(),
            Get::Time => "Time".into(),
            Get::Axis(name) => format!("Axis {name}"),
            Get::Button(name) => format!("Button {name}"),
            Get::Index => "Index".into(),
        },
        Expr::Calc(calc) => {
            let args: Vec<_> = calc.args.iter().collect();
            match calc.op.infix() {
                Some((symbol, binding)) if args.len() == 2 => {
                    let text = format!(
                        "{} {symbol} {}",
                        phrase(args[0], binding, false),
                        phrase(args[1], binding, true)
                    );
                    if binding < outer || (right && binding == outer) {
                        format!("({text})")
                    } else {
                        text
                    }
                }
                _ => format!(
                    "{}({})",
                    calc.op.name(),
                    args.iter()
                        .map(|arg| phrase(arg, 0, false))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }
        }
    }
}
