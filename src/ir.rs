use crate::project::Project;
use crate::syntax::{self, Binary, Diagnostic, Name, Span, Unary};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Type {
    Bool,
    I64,
    F32,
    F64,
    Fixed(crate::fixed::Format),
    Duration,
    Instant,
    String,
    CsvTable,
    Record(usize),
    Enum(usize),
    Tuple(Vec<Type>),
    Vector(Box<Type>, usize),
    Matrix(Box<Type>, usize, usize),
    List(Box<Type>),
}

pub struct Program {
    pub(crate) records: Vec<Record>,
    pub(crate) enums: Vec<Enum>,
    pub(crate) functions: Vec<Function>,
    pub(crate) entrypoints: BTreeMap<String, usize>,
    pub(crate) uses_host_math: bool,
    pub(crate) uses_host_runtime: bool,
    pub(crate) period_ns: Option<i64>,
    pub(crate) trace_names: Vec<String>,
    pub(crate) signature: Option<PortSignature>,
    pub(crate) warnings: Vec<String>,
    pub(crate) calibration: Option<CalibrationRuntime>,
    pub(crate) ranges: Option<crate::ranges::Block>,
    pub(crate) range_report: Option<crate::ranges::Report>,
}

/// A port of the exported block: its name and unit as written in the source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PortUnit {
    pub name: String,
    /// Exponent of each unit name, such as `W` 1 and `K` -1; `None` when the
    /// port has no unit annotation.
    pub unit: Option<BTreeMap<String, i32>>,
}

/// The inputs, outputs and calibration values of the exported block.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PortSignature {
    /// The exported block's name as written in the source.
    pub block: String,
    pub inputs: Vec<PortUnit>,
    pub outputs: Vec<PortUnit>,
    pub calibrations: Vec<PortUnit>,
    /// The type arguments of a generic exported block, by parameter name: `Signal` is `F32`.
    pub types: Vec<(String, String)>,
}

pub(crate) struct CalibrationRuntime {
    pub function: usize,
    pub record: usize,
    pub defaults: crate::eval::Value,
    pub overrides: BTreeMap<usize, crate::eval::Value>,
}

impl Program {
    /// Port and variable paths of the lowered top-level block.
    pub fn trace_names(&self) -> &[String] {
        &self.trace_names
    }

    /// Names and units of the exported block's ports, when the program has one.
    pub fn port_signature(&self) -> Option<&PortSignature> {
        self.signature.as_ref()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

pub struct Enum {
    pub name: String,
    pub variants: Vec<String>,
    pub payloads: Vec<Vec<Type>>,
}

pub struct Record {
    pub name: String,
    pub fields: Vec<(String, Type)>,
}

pub struct Function {
    pub name: String,
    pub parameters: Vec<Type>,
    pub result: Type,
    pub(crate) locals: Vec<Type>,
    pub(crate) body: Vec<Stmt>,
    calls: BTreeSet<usize>,
    controller_effect: Option<Diagnostic>,
    controller_type: Option<Diagnostic>,
}

pub enum Stmt {
    Assign(usize, Expr),
    Unpack(Vec<usize>, Expr),
    Evaluate(Expr),
    For {
        index: usize,
        first: Expr,
        last: Expr,
        body: Vec<Stmt>,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        otherwise: Vec<Stmt>,
    },
    Match {
        value: Expr,
        arms: Vec<MatchArm>,
    },
    Return(Expr),
    Assert(Expr),
}

pub struct MatchArm {
    pub variant: usize,
    pub bindings: Vec<usize>,
    pub body: Vec<Stmt>,
}

pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: Span,
}

pub enum ExprKind {
    Local(usize),
    Bool(bool),
    I64(i64),
    F32(f32),
    F64(f64),
    Fixed(i64),
    Rescale(Box<Expr>),
    ToFixed(Box<Expr>),
    FixedToF64(Box<Expr>),
    Duration(i64),
    Nanoseconds(Box<Expr>),
    Instant(Box<Expr>),
    String(String),
    Tuple(Vec<Expr>),
    Vector(Vec<Expr>),
    Matrix(Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    SetIndex(Box<Expr>, Box<Expr>, Box<Expr>),
    Record(usize, Vec<(usize, Expr)>),
    Update(Box<Expr>, Vec<(usize, Expr)>),
    Variant(usize, usize, Vec<Expr>),
    Field(Box<Expr>, usize),
    Call(usize, Vec<Expr>),
    Math(Math, Box<Expr>),
    BinaryMath(BinaryMath, Box<Expr>, Box<Expr>),
    Reduce(Reduce, Box<Expr>),
    Dot(Box<Expr>, Box<Expr>),
    Norm(Box<Expr>),
    ToF64(Box<Expr>),
    ToF32(Box<Expr>),
    ToInt(IntRound, Box<Expr>),
    Abs(Box<Expr>),
    Length(Box<Expr>),
    Host(Host, Vec<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Approx {
        left: Box<Expr>,
        right: Box<Expr>,
        tolerance: Box<Expr>,
    },
}

#[derive(Clone, Copy)]
pub enum Host {
    ReadCsv,
    CsvRows,
    CsvColumn,
    CsvField,
    CsvLine,
    ParseNumber,
    FormatNumber,
    FormatInteger,
    Concat,
    PrintLine,
    ErrorLine,
}

impl Host {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "__host_read_csv" => Some(Self::ReadCsv),
            "__host_csv_rows" => Some(Self::CsvRows),
            "__host_csv_column" => Some(Self::CsvColumn),
            "__host_csv_field" => Some(Self::CsvField),
            "__host_csv_line" => Some(Self::CsvLine),
            "__host_parse_number" => Some(Self::ParseNumber),
            "__host_format_number" => Some(Self::FormatNumber),
            "__host_format_integer" => Some(Self::FormatInteger),
            "__host_concat" => Some(Self::Concat),
            "__host_print_line" => Some(Self::PrintLine),
            "__host_error_line" => Some(Self::ErrorLine),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ReadCsv => "read_csv",
            Self::CsvRows => "csv_rows",
            Self::CsvColumn => "csv_column",
            Self::CsvField => "csv_field",
            Self::CsvLine => "csv_line",
            Self::ParseNumber => "parse_number",
            Self::FormatNumber => "format_number",
            Self::FormatInteger => "format_integer",
            Self::Concat => "concat",
            Self::PrintLine => "print_line",
            Self::ErrorLine => "error_line",
        }
    }

    fn signature(self) -> (&'static [Type], Type) {
        use Type::{Bool, CsvTable, String, Tuple, F64, I64};
        match self {
            Self::ReadCsv => (&[String], Tuple(vec![Bool, CsvTable, I64, String])),
            Self::CsvRows => (&[CsvTable], I64),
            Self::CsvColumn => (&[CsvTable, String], I64),
            Self::CsvField => (&[CsvTable, I64, I64], String),
            Self::CsvLine => (&[CsvTable, I64], I64),
            Self::ParseNumber => (&[String], Tuple(vec![Bool, F64])),
            Self::FormatNumber => (&[F64], String),
            Self::FormatInteger => (&[I64], String),
            Self::Concat => (&[String, String], String),
            Self::PrintLine | Self::ErrorLine => (&[String], Bool),
        }
    }
}

/// How a float becomes an `I64`: `Exact` traps unless the value is already an integer, as Julia's
/// `Int(x)` throws; the others follow `floor`, `trunc` and `round` (ties to even, as Julia's
/// `round(Int, x)`). Every mode traps on NaN, infinity and values outside the `I64` range.
/// The emitted Rust spells the same logic out in `rust_emit::to_int_source`.
#[derive(Clone, Copy)]
pub enum IntRound {
    Exact,
    Floor,
    Trunc,
    Round,
}

impl IntRound {
    pub fn apply(self, value: f64) -> i64 {
        const LIMIT: f64 = 9_223_372_036_854_775_808.0;
        assert!(
            (-LIMIT..LIMIT).contains(&value),
            "Cadlo float to I64 conversion out of range: {value}"
        );
        let truncated = value as i64;
        let floor = if (truncated as f64) > value {
            truncated - 1
        } else {
            truncated
        };
        match self {
            Self::Exact => {
                assert!(
                    truncated as f64 == value,
                    "Cadlo float to I64 conversion is not exact: {value}"
                );
                truncated
            }
            Self::Trunc => truncated,
            Self::Floor => floor,
            Self::Round => {
                let above = value - floor as f64;
                if above > 0.5 || (above == 0.5 && floor % 2 != 0) {
                    floor + 1
                } else {
                    floor
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Math {
    Sin,
    Cos,
    Sqrt,
    Floor,
}

impl Math {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "sin" => Some(Self::Sin),
            "cos" => Some(Self::Cos),
            "sqrt" => Some(Self::Sqrt),
            "floor" => Some(Self::Floor),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Sqrt => "sqrt",
            Self::Floor => "floor",
        }
    }

    pub fn apply(self, value: f64) -> f64 {
        match self {
            Self::Sin => value.sin(),
            Self::Cos => value.cos(),
            Self::Sqrt => value.sqrt(),
            Self::Floor => value.floor(),
        }
    }

    pub fn apply32(self, value: f32) -> f32 {
        match self {
            Self::Sin => value.sin(),
            Self::Cos => value.cos(),
            Self::Sqrt => value.sqrt(),
            Self::Floor => value.floor(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum BinaryMath {
    Atan2,
    Min,
    Max,
}

impl BinaryMath {
    pub fn name(self) -> &'static str {
        match self {
            Self::Atan2 => "atan2",
            Self::Min => "min",
            Self::Max => "max",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Reduce {
    Min,
    Max,
}

impl Reduce {
    pub fn name(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Max => "max",
        }
    }
}

fn vector_numeric_item(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Vector(item, _) if matches!(item.as_ref(), Type::I64 | Type::F32 | Type::F64) => {
            Some(item)
        }
        _ => None,
    }
}

fn matrix_numeric_item(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Matrix(item, _, _) if matches!(item.as_ref(), Type::I64 | Type::F32 | Type::F64) => {
            Some(item)
        }
        _ => None,
    }
}

fn is_matrix(ty: &Type) -> bool {
    matches!(ty, Type::Matrix(_, _, _))
}

fn ordered_numeric(ty: &Type) -> bool {
    matches!(ty, Type::I64 | Type::F32 | Type::F64 | Type::Fixed(_))
}

impl Program {
    /// Read-only record declarations, indexed by `Type::Record`.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Read-only enum declarations, indexed by `Type::Enum`.
    pub fn enums(&self) -> &[Enum] {
        &self.enums
    }

    /// Read-only checked signatures, indexed by the function lookup methods.
    pub fn functions(&self) -> &[Function] {
        &self.functions
    }

    /// Look up a checked function by its exact qualified name.
    pub fn function_index(&self, name: &str) -> Option<usize> {
        self.functions
            .iter()
            .position(|function| function.name == name)
    }

    pub fn requires_host(&self) -> bool {
        self.uses_host_math || self.uses_host_runtime
    }

    pub(crate) fn is_copy(&self, ty: &Type) -> bool {
        match ty {
            Type::String | Type::List(_) | Type::CsvTable => false,
            Type::Record(index) => self.records[*index]
                .fields
                .iter()
                .all(|(_, ty)| self.is_copy(ty)),
            Type::Enum(index) => self.enums[*index].payloads.iter().all(Vec::is_empty),
            Type::Tuple(items) => items.iter().all(|ty| self.is_copy(ty)),
            Type::Vector(item, _) | Type::Matrix(item, _, _) => self.is_copy(item),
            Type::Bool
            | Type::I64
            | Type::F32
            | Type::F64
            | Type::Fixed(_)
            | Type::Duration
            | Type::Instant => true,
        }
    }

    pub fn entrypoint(&self, name: &str) -> Option<usize> {
        self.entrypoints.get(name).copied()
    }

    pub(crate) fn check_controller(&self, init: usize, step: usize) -> Result<(), &Diagnostic> {
        let mut pending = vec![step, init];
        let mut visited = vec![false; self.functions.len()];
        let mut unsupported_type = None;
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut visited[index], true) {
                continue;
            }
            let function = &self.functions[index];
            if let Some(error) = &function.controller_effect {
                return Err(error);
            }
            unsupported_type = unsupported_type.or(function.controller_type.as_ref());
            pending.extend(function.calls.iter().rev().copied());
        }
        unsupported_type.map_or(Ok(()), Err)
    }

    pub(crate) fn controller_entries(
        &self,
        init: &str,
        step: &str,
    ) -> Result<(usize, usize), String> {
        let initial = self
            .entrypoint(init)
            .ok_or_else(|| format!("missing controller entry point '{init}'"))?;
        let update = self
            .entrypoint(step)
            .ok_or_else(|| format!("missing controller entry point '{step}'"))?;
        let initialize = &self.functions[initial];
        let advance = &self.functions[update];
        if !initialize.parameters.is_empty() {
            return Err(format!("controller '{init}' must take no arguments"));
        }
        let state = &initialize.result;
        let valid_step = match (advance.parameters.as_slice(), &advance.result) {
            ([previous, _], Type::Tuple(items)) => {
                matches!(items.as_slice(), [next, _] if previous == state && next == state)
            }
            ([previous, _, clock], Type::Tuple(items)) => {
                matches!(items.as_slice(), [next, _] if previous == state && next == state)
                    && self.is_clock(clock)
            }
            _ => false,
        };
        if !valid_step {
            return Err(format!(
                "controller '{step}' must take (State, Input) or (State, Input, Time.Clock) and return (State, Output), using the {} returned by '{init}' as State",
                self.type_name(state)
            ));
        }
        Ok((initial, update))
    }

    fn is_clock(&self, ty: &Type) -> bool {
        let Type::Record(index) = ty else {
            return false;
        };
        let record = &self.records[*index];
        display_name(&record.name) == "Time.Clock"
            && record.fields
                == [
                    ("tick".into(), Type::I64),
                    ("now".into(), Type::Instant),
                    ("elapsed_ticks".into(), Type::I64),
                ]
    }

    /// Sample period declared in the root source, in nanoseconds.
    pub fn period(&self) -> Option<i64> {
        self.period_ns
    }

    pub(crate) fn clock_record(&self) -> Option<usize> {
        (0..self.records.len()).find(|&index| self.is_clock(&Type::Record(index)))
    }

    pub fn step_uses_clock(&self, step: usize) -> bool {
        matches!(
            self.functions[step].parameters.as_slice(),
            [_, _, clock] if self.is_clock(clock)
        )
    }

    fn controller_host_type(&self, ty: &Type) -> Option<&'static str> {
        match ty {
            Type::String => Some("String"),
            Type::CsvTable => Some("CsvTable"),
            Type::List(_) => Some("List"),
            Type::Record(index) => self.records[*index]
                .fields
                .iter()
                .find_map(|(_, ty)| self.controller_host_type(ty)),
            Type::Enum(index) => self.enums[*index]
                .payloads
                .iter()
                .flatten()
                .find_map(|ty| self.controller_host_type(ty)),
            Type::Tuple(items) => items.iter().find_map(|ty| self.controller_host_type(ty)),
            Type::Vector(item, _) | Type::Matrix(item, _, _) => self.controller_host_type(item),
            Type::Bool
            | Type::I64
            | Type::F32
            | Type::F64
            | Type::Fixed(_)
            | Type::Duration
            | Type::Instant => None,
        }
    }

    pub fn type_name(&self, ty: &Type) -> String {
        match ty {
            Type::Bool => "Bool".into(),
            Type::I64 => "I64".into(),
            Type::F32 => "F32".into(),
            Type::F64 => "F64".into(),
            Type::Fixed(format) => format.name(),
            Type::Duration => "Duration".into(),
            Type::Instant => "Instant".into(),
            Type::String => "String".into(),
            Type::CsvTable => "CsvTable".into(),
            Type::Record(index) => display_name(&self.records[*index].name).into(),
            Type::Enum(index) => display_name(&self.enums[*index].name).into(),
            Type::Vector(item, size) => format!("Vec<{}, {size}>", self.type_name(item)),
            Type::Matrix(item, rows, cols) => {
                format!("Mat<{}, {rows}, {cols}>", self.type_name(item))
            }
            Type::List(item) => format!("List<{}>", self.type_name(item)),
            Type::Tuple(items) => {
                let mut out = items
                    .iter()
                    .map(|ty| self.type_name(ty))
                    .collect::<Vec<_>>()
                    .join(", ");
                if items.len() == 1 {
                    out.push(',');
                }
                format!("({out})")
            }
        }
    }

    fn mismatch(&self, span: Span, expected: &Type, actual: &Type) -> Diagnostic {
        Diagnostic::new(
            "E0201",
            span,
            format!(
                "expected {}, found {}",
                self.type_name(expected),
                self.type_name(actual)
            ),
        )
    }
}

fn inject_period<'a>(
    scope: &mut Scope<'a>,
    period: &'a syntax::Period,
    public: bool,
) -> Result<(), Diagnostic> {
    if scope
        .insert(
            "PERIOD",
            Member {
                symbol: Symbol::Constant(Cow::Borrowed(&period.value)),
                public,
            },
        )
        .is_some()
    {
        return Err(Diagnostic::new(
            "E0102",
            period.span,
            "PERIOD is reserved for the declared sample period",
        ));
    }
    Ok(())
}

fn time_or_numeric_binary(
    op: Binary,
    left: &Type,
    right: &Type,
    left_copy: bool,
) -> (Type, Type, Type) {
    match op {
        Binary::And | Binary::Or => (Type::Bool, Type::Bool, Type::Bool),
        Binary::Eq | Binary::Ne
            if matches!(
                left,
                Type::Bool | Type::String | Type::Duration | Type::Instant
            ) || matches!(left, Type::Enum(_)) && left_copy =>
        {
            (left.clone(), left.clone(), Type::Bool)
        }
        Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge
            if matches!(left, Type::Duration | Type::Instant | Type::I64) =>
        {
            (left.clone(), left.clone(), Type::Bool)
        }
        Binary::Add | Binary::Sub if *left == Type::Duration => {
            (Type::Duration, Type::Duration, Type::Duration)
        }
        Binary::Sub if *left == Type::Instant && *right == Type::Duration => {
            (Type::Instant, Type::Duration, Type::Instant)
        }
        Binary::Sub if *left == Type::Instant => (Type::Instant, Type::Instant, Type::Duration),
        Binary::Add if *left == Type::Instant => (Type::Instant, Type::Duration, Type::Instant),
        Binary::Div if *left == Type::F32 => (Type::F32, Type::F32, Type::F32),
        Binary::Div => (Type::F64, Type::F64, Type::F64),
        _ if *left == Type::I64 => (
            Type::I64,
            Type::I64,
            match op {
                Binary::Add | Binary::Sub | Binary::Mul | Binary::Div => Type::I64,
                _ => Type::Bool,
            },
        ),
        _ if *left == Type::F32 => (
            Type::F32,
            Type::F32,
            match op {
                Binary::Add | Binary::Sub | Binary::Mul | Binary::Div => Type::F32,
                _ => Type::Bool,
            },
        ),
        op => (
            Type::F64,
            Type::F64,
            match op {
                Binary::Add | Binary::Sub | Binary::Mul | Binary::Div => Type::F64,
                _ => Type::Bool,
            },
        ),
    }
}

fn duration_literal(expr: &syntax::Expr) -> Result<i64, Diagnostic> {
    match expr.kind {
        syntax::ExprKind::Duration(ns) => Ok(ns),
        _ => Err(Diagnostic::new(
            "E0211",
            expr.span,
            "period requires a duration literal, such as `1 s` or `100 us`",
        )),
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Namespace<'a> {
    file: usize,
    module: Option<&'a str>,
}

impl Namespace<'_> {
    fn root(file: usize) -> Self {
        Self { file, module: None }
    }
}

enum Symbol<'a> {
    Type(Type),
    /// A constant, evaluated to a literal where it is declared.
    Constant(Cow<'a, syntax::Expr>),
    Function(usize),
    Module(Namespace<'a>),
}

struct Member<'a> {
    symbol: Symbol<'a>,
    public: bool,
}

type Scope<'a> = BTreeMap<&'a str, Member<'a>>;
type Scopes<'a> = BTreeMap<Namespace<'a>, Scope<'a>>;

fn add_symbol<'a>(
    scope: &mut Scope<'a>,
    name: &'a Name,
    symbol: Symbol<'a>,
) -> Result<(), Diagnostic> {
    if scope
        .insert(
            &name.text,
            Member {
                symbol,
                public: false,
            },
        )
        .is_some()
    {
        return Err(duplicate(name));
    }
    Ok(())
}

fn resolve<'a>(
    scopes: &'a Scopes<'a>,
    namespace: Namespace<'a>,
    name: &Name,
) -> Result<Option<&'a Symbol<'a>>, Diagnostic> {
    if let Some((module, member)) = name.text.split_once('.') {
        let Some(target) = module_namespace(scopes, namespace.file, module) else {
            return Ok(None);
        };
        let Some(entry) = scopes[&target].get(member) else {
            return Ok(None);
        };
        if target != namespace && !entry.public {
            return Err(Diagnostic::new(
                "E0104",
                name.span,
                format!("'{}' is private", name.text),
            ));
        }
        return Ok(Some(&entry.symbol));
    }
    Ok(scopes[&namespace]
        .get(name.text.as_str())
        .or_else(|| scopes[&Namespace::root(namespace.file)].get(name.text.as_str()))
        .map(|entry| &entry.symbol))
}

fn module_namespace<'a>(scopes: &Scopes<'a>, file: usize, module: &str) -> Option<Namespace<'a>> {
    match &scopes[&Namespace::root(file)].get(module)?.symbol {
        Symbol::Module(namespace) => Some(*namespace),
        _ => None,
    }
}

/// Evaluate every `const` to a literal, in the namespace that declares it. A constant is a
/// constant expression: literals, other constants (`Math.PI` too), `+ - * /`, negation and
/// parentheses. Folding at the declaration keeps a constant's meaning independent of where it is
/// used: a local variable at the use site cannot capture a name inside it.
fn fold_constants<'a>(scopes: &mut Scopes<'a>) -> Result<(), Diagnostic> {
    let names: Vec<(Namespace<'a>, &'a str)> = scopes
        .iter()
        .flat_map(|(namespace, scope)| {
            scope
                .iter()
                .filter(|(_, member)| matches!(member.symbol, Symbol::Constant(_)))
                .map(move |(name, _)| (*namespace, *name))
        })
        .collect();
    let mut folded = Vec::with_capacity(names.len());
    for &(namespace, name) in &names {
        let value = fold_constant(scopes, namespace, name, &mut Vec::new())?;
        folded.push((namespace, name, value));
    }
    for (namespace, name, value) in folded {
        if let Some(member) = scopes
            .get_mut(&namespace)
            .and_then(|scope| scope.get_mut(name))
        {
            member.symbol = Symbol::Constant(Cow::Owned(value));
        }
    }
    Ok(())
}

type Visiting = Vec<(usize, Option<String>, String)>;

fn fold_constant(
    scopes: &Scopes<'_>,
    namespace: Namespace<'_>,
    name: &str,
    visiting: &mut Visiting,
) -> Result<syntax::Expr, Diagnostic> {
    let Some(Member {
        symbol: Symbol::Constant(expr),
        ..
    }) = scopes[&namespace].get(name)
    else {
        unreachable!("a folded name is a constant");
    };
    let key = (
        namespace.file,
        namespace.module.map(str::to_owned),
        name.to_owned(),
    );
    if visiting.contains(&key) {
        return Err(Diagnostic::new(
            "E0211",
            expr.span,
            format!("the constant '{name}' is defined in terms of itself"),
        ));
    }
    visiting.push(key);
    let result = fold_expr(scopes, namespace, expr, visiting);
    visiting.pop();
    result
}

fn not_constant(span: Span) -> Diagnostic {
    Diagnostic::new(
        "E0211",
        span,
        "a const is a constant expression: numbers, other constants (`Math.PI` too), `+ - * /`, negation and parentheses",
    )
}

fn fold_expr(
    scopes: &Scopes<'_>,
    namespace: Namespace<'_>,
    expr: &syntax::Expr,
    visiting: &mut Visiting,
) -> Result<syntax::Expr, Diagnostic> {
    use syntax::ExprKind as K;
    let span = expr.span;
    let kind = match &expr.kind {
        K::Bool(_) | K::I64(_) | K::F32(_) | K::F64(_) | K::String(_) | K::Duration(_) => {
            expr.kind.clone()
        }
        K::Unit(inner, unit) => K::Unit(
            Box::new(fold_expr(scopes, namespace, inner, visiting)?),
            unit.clone(),
        ),
        K::Unary(Unary::Neg, inner) => {
            negate(fold_expr(scopes, namespace, inner, visiting)?, span)?
        }
        K::Binary(op @ (Binary::Add | Binary::Sub | Binary::Mul | Binary::Div), left, right) => {
            arithmetic(
                *op,
                fold_expr(scopes, namespace, left, visiting)?,
                fold_expr(scopes, namespace, right, visiting)?,
                span,
            )?
        }
        K::Name(name) => return folded_name(scopes, namespace, &name.text, span, visiting),
        K::Field(base, member) => match &base.kind {
            K::Name(head) => {
                let text = format!("{}.{}", head.text, member.text);
                return folded_name(scopes, namespace, &text, span, visiting);
            }
            _ => return Err(not_constant(span)),
        },
        _ => return Err(not_constant(span)),
    };
    Ok(syntax::Expr { kind, span })
}

/// The folded value of the constant `text` names, found from `namespace` as a use site finds it.
fn folded_name(
    scopes: &Scopes<'_>,
    namespace: Namespace<'_>,
    text: &str,
    span: Span,
    visiting: &mut Visiting,
) -> Result<syntax::Expr, Diagnostic> {
    let unknown = || Diagnostic::new("E0101", span, format!("unknown constant '{text}'"));
    let (target, member) = match text.split_once('.') {
        Some((module, member)) => (
            module_namespace(scopes, namespace.file, module).ok_or_else(unknown)?,
            member,
        ),
        None if scopes[&namespace].contains_key(text) => (namespace, text),
        None => (Namespace::root(namespace.file), text),
    };
    let entry = scopes[&target].get(member).ok_or_else(unknown)?;
    if !matches!(entry.symbol, Symbol::Constant(_)) {
        return Err(Diagnostic::new(
            "E0211",
            span,
            format!("'{text}' is not a constant"),
        ));
    }
    if target != namespace && !entry.public {
        return Err(Diagnostic::new(
            "E0104",
            span,
            format!("'{text}' is private"),
        ));
    }
    let mut value = fold_constant(scopes, target, member, visiting)?;
    value.span = span;
    Ok(value)
}

fn negate(value: syntax::Expr, span: Span) -> Result<syntax::ExprKind, Diagnostic> {
    use syntax::ExprKind as K;
    match value.kind {
        K::I64(number) => number
            .checked_neg()
            .map(K::I64)
            .ok_or_else(|| Diagnostic::new("E0211", span, "the constant overflows I64")),
        K::F64(number) => Ok(K::F64(-number)),
        K::F32(number) => Ok(K::F32(-number)),
        _ => Err(not_constant(span)),
    }
}

fn arithmetic(
    op: Binary,
    left: syntax::Expr,
    right: syntax::Expr,
    span: Span,
) -> Result<syntax::ExprKind, Diagnostic> {
    use syntax::ExprKind as K;
    let overflow = || Diagnostic::new("E0211", span, "the constant overflows I64");
    let finite = |number: f64| {
        if number.is_finite() {
            Ok(number)
        } else {
            Err(Diagnostic::new("E0211", span, "the constant is not finite"))
        }
    };
    let float = |op: Binary, a: f64, b: f64| match op {
        Binary::Add => a + b,
        Binary::Sub => a - b,
        Binary::Mul => a * b,
        _ => a / b,
    };
    match (left.kind, right.kind) {
        (K::I64(a), K::I64(b)) => match op {
            Binary::Add => a.checked_add(b).map(K::I64).ok_or_else(overflow),
            Binary::Sub => a.checked_sub(b).map(K::I64).ok_or_else(overflow),
            Binary::Mul => a.checked_mul(b).map(K::I64).ok_or_else(overflow),
            _ => Err(Diagnostic::new(
                "E0211",
                span,
                "integer division is not defined in a constant; write one operand as a float",
            )),
        },
        (K::F64(a), K::F64(b)) => Ok(K::F64(finite(float(op, a, b))?)),
        (K::I64(a), K::F64(b)) => Ok(K::F64(finite(float(op, a as f64, b))?)),
        (K::F64(a), K::I64(b)) => Ok(K::F64(finite(float(op, a, b as f64))?)),
        (K::F32(a), K::F32(b)) => Ok(K::F32(finite(float(op, f64::from(a), f64::from(b)))? as f32)),
        (K::I64(a), K::F32(b)) => Ok(K::F32(finite(float(op, a as f64, f64::from(b)))? as f32)),
        (K::F32(a), K::I64(b)) => Ok(K::F32(finite(float(op, f64::from(a), b as f64))? as f32)),
        (K::F32(_), K::F64(_)) | (K::F64(_), K::F32(_)) => Err(Diagnostic::new(
            "E0201",
            span,
            "a constant cannot combine F32 and F64",
        )),
        _ => Err(Diagnostic::new(
            "E0211",
            span,
            "a constant combines numbers; a constant with a unit is one literal such as `25.0 [K]`",
        )),
    }
}

fn qualified(namespace: Namespace<'_>, name: &Name) -> String {
    let local = namespace.module.map_or_else(
        || name.text.clone(),
        |module| format!("{module}.{}", name.text),
    );
    if namespace.file == 0 {
        local
    } else {
        format!("{}:{local}", namespace.file)
    }
}

fn display_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, local)| local)
}

pub(crate) fn local_type_name(name: &str) -> &str {
    display_name(name)
        .rsplit_once('.')
        .map_or(display_name(name), |(_, local)| local)
}

pub fn check(
    project: &mut Project,
    controller_profile: bool,
    block: Option<&str>,
) -> Result<Program, Diagnostic> {
    crate::generics::specialize(project)?;
    let lowered = crate::blocks::lower(project, block)?;
    let mut program = Program {
        records: Vec::new(),
        enums: Vec::new(),
        functions: Vec::new(),
        entrypoints: BTreeMap::new(),
        uses_host_math: false,
        uses_host_runtime: false,
        period_ns: None,
        trace_names: lowered.trace_names,
        signature: lowered.signature,
        warnings: project
            .warnings
            .iter()
            .map(|warning| project.render(warning.clone()))
            .collect(),
        calibration: None,
        ranges: lowered.ranges,
        range_report: None,
    };

    let mut scopes = Scopes::new();
    for (file, source) in project.sources.iter().enumerate() {
        let mut root = Scope::new();
        for (name, ty) in [
            ("Bool", Type::Bool),
            ("I64", Type::I64),
            ("F32", Type::F32),
            ("F64", Type::F64),
            ("Duration", Type::Duration),
            ("Instant", Type::Instant),
            ("String", Type::String),
            ("CsvTable", Type::CsvTable),
        ] {
            root.insert(
                name,
                Member {
                    symbol: Symbol::Type(ty),
                    public: false,
                },
            );
        }
        for module in &source.ast.modules {
            let namespace = Namespace {
                file,
                module: Some(&module.name.text),
            };
            add_symbol(&mut root, &module.name, Symbol::Module(namespace))?;
        }
        for (import, &imported_file) in source.ast.imports.iter().zip(&source.imports) {
            let namespace = Namespace {
                file: imported_file,
                module: Some(&import.module.text),
            };
            add_symbol(&mut root, &import.module, Symbol::Module(namespace))?;
        }
        scopes.insert(Namespace::root(file), root);
    }
    let mut records = Vec::new();
    let mut enums = Vec::new();
    let mut functions = Vec::new();
    let declarations = project
        .sources
        .iter()
        .enumerate()
        .flat_map(|(file, source)| {
            std::iter::once((Namespace::root(file), &source.ast.root)).chain(
                source.ast.modules.iter().map(move |module| {
                    (
                        Namespace {
                            file,
                            module: Some(module.name.text.as_str()),
                        },
                        &module.scope,
                    )
                }),
            )
        });
    for (namespace, source) in declarations {
        let scope = scopes.entry(namespace).or_default();
        for record in &source.records {
            add_symbol(
                scope,
                &record.name,
                Symbol::Type(Type::Record(records.len())),
            )?;
            records.push((namespace, record));
        }
        for item in &source.enums {
            add_symbol(scope, &item.name, Symbol::Type(Type::Enum(enums.len())))?;
            let mut variants = BTreeMap::new();
            for (index, (name, _)) in item.variants.iter().enumerate() {
                declare(&mut variants, name, index)?;
            }
            enums.push((namespace, item));
        }
        for (name, value) in &source.constants {
            add_symbol(scope, name, Symbol::Constant(Cow::Borrowed(value)))?;
        }
        if let Some(period) = &source.period {
            let ns = duration_literal(&period.value)?;
            if namespace.file == 0 {
                if program.period_ns.replace(ns).is_some() {
                    return Err(Diagnostic::new(
                        "E0211",
                        period.span,
                        "a controller source declares its sample period once",
                    ));
                }
            } else if ns <= 0 {
                return Err(Diagnostic::new(
                    "E0211",
                    period.span,
                    "a sample period must be positive",
                ));
            }
            if ns <= 0 {
                return Err(Diagnostic::new(
                    "E0211",
                    period.span,
                    "a sample period must be positive",
                ));
            }
            inject_period(scope, period, namespace.module.is_some())?;
        }
        for function in &source.functions {
            add_symbol(scope, &function.name, Symbol::Function(functions.len()))?;
            functions.push((namespace, function));
        }
        for name in &source.public {
            if source
                .blocks
                .iter()
                .any(|block| block.name.text == name.text)
            {
                continue;
            }
            let entry = scope.get_mut(name.text.as_str()).ok_or_else(|| {
                Diagnostic::new(
                    "E0101",
                    name.span,
                    format!("unknown module member '{}'", name.text),
                )
            })?;
            if entry.public {
                return Err(duplicate(name));
            }
            entry.public = true;
        }
    }
    fold_constants(&mut scopes)?;
    for &(namespace, record) in &records {
        program.records.push(Record {
            name: qualified(namespace, &record.name),
            fields: typed_names(&record.fields, &scopes, namespace)?,
        });
    }
    for &(namespace, item) in &enums {
        let payloads = item
            .variants
            .iter()
            .map(|(_, fields)| {
                fields
                    .iter()
                    .map(|ty| resolve_type(ty, &scopes, namespace))
                    .collect::<Result<_, _>>()
            })
            .collect::<Result<_, _>>()?;
        program.enums.push(Enum {
            name: qualified(namespace, &item.name),
            variants: item
                .variants
                .iter()
                .map(|(name, _)| name.text.clone())
                .collect(),
            payloads,
        });
    }

    let record_count = program.records.len();
    let type_edges = program
        .records
        .iter()
        .map(|record| {
            let mut edges = BTreeSet::new();
            for (_, ty) in &record.fields {
                type_dependencies(ty, record_count, &mut edges);
            }
            edges
        })
        .chain(program.enums.iter().map(|item| {
            let mut edges = BTreeSet::new();
            for ty in item.payloads.iter().flatten() {
                type_dependencies(ty, record_count, &mut edges);
            }
            edges
        }))
        .collect::<Vec<_>>();
    check_cycles(
        records
            .iter()
            .map(|(_, record)| &record.name)
            .chain(enums.iter().map(|(_, item)| &item.name))
            .collect(),
        &type_edges,
        "recursive value types are not supported",
    )?;

    for &(namespace, function) in &functions {
        let parameters = typed_names(&function.parameters, &scopes, namespace)?
            .into_iter()
            .map(|(_, ty)| ty)
            .collect();
        let name = qualified(namespace, &function.name);
        if namespace.file == 0 && function.exported {
            let index = program.functions.len();
            program.entrypoints.insert(name.clone(), index);
            let local = function.name.text.as_str();
            if matches!(local, "init" | "step" | "default_calibration" | "main") {
                program.entrypoints.entry(local.to_owned()).or_insert(index);
            }
        }
        program.functions.push(Function {
            name,
            parameters,
            result: resolve_type(&function.result, &scopes, namespace)?,
            locals: Vec::new(),
            body: Vec::new(),
            calls: BTreeSet::new(),
            controller_effect: None,
            controller_type: None,
        });
    }

    for (index, &(namespace, function)) in functions.iter().enumerate() {
        let signature = &program.functions[index];
        let mut checker = Checker {
            program: &program,
            scopes: &scopes,
            namespace,
            result: &signature.result,
            locals: signature.parameters.clone(),
            slots: function
                .parameters
                .iter()
                .enumerate()
                .map(|(slot, (name, _))| (name.text.clone(), slot))
                .collect(),
            calls: BTreeSet::new(),
            controller_profile,
            controller_effect: None,
            controller_type: if controller_profile {
                signature
                    .parameters
                    .iter()
                    .chain(std::iter::once(&signature.result))
                    .find_map(|ty| program.controller_host_type(ty))
                    .map(|name| controller_type_error(function.name.span, name))
            } else {
                None
            },
            uses_host_math: false,
            uses_host_runtime: false,
            bundled_source: project.sources[namespace.file].is_bundled,
            warnings: Vec::new(),
        };
        let mut flow = Some((0..signature.parameters.len()).collect());
        let body = checker.block(&function.body, &mut flow)?;
        if flow.is_some() {
            return Err(Diagnostic::new(
                "E0202",
                function.name.span,
                "function must return on every path",
            ));
        }
        let Checker {
            locals,
            calls,
            controller_effect,
            controller_type,
            uses_host_math,
            uses_host_runtime,
            warnings,
            ..
        } = checker;
        program.functions[index].locals = locals;
        program.functions[index].body = body;
        program.functions[index].calls = calls;
        program.functions[index].controller_effect = controller_effect;
        program.functions[index].controller_type = controller_type;
        program.uses_host_math |= uses_host_math;
        program.uses_host_runtime |= uses_host_runtime;
        program.warnings.extend(warnings);
    }
    check_cycles(
        functions
            .iter()
            .map(|(_, function)| &function.name)
            .collect(),
        program.functions.iter().map(|function| &function.calls),
        "recursive calls are not supported in this slice",
    )?;
    program.uses_host_runtime |= program
        .records
        .iter()
        .flat_map(|record| record.fields.iter().map(|(_, ty)| ty))
        .chain(
            program
                .enums
                .iter()
                .flat_map(|item| item.payloads.iter().flatten()),
        )
        .chain(program.functions.iter().flat_map(|function| {
            function
                .locals
                .iter()
                .chain(std::iter::once(&function.result))
        }))
        .any(contains_host_type);
    Ok(program)
}

fn duplicate(name: &Name) -> Diagnostic {
    Diagnostic::new(
        "E0102",
        name.span,
        format!("duplicate declaration '{}'", name.text),
    )
}

fn declare<'a>(
    names: &mut BTreeMap<&'a str, usize>,
    name: &'a Name,
    index: usize,
) -> Result<(), Diagnostic> {
    if names.insert(&name.text, index).is_some() {
        return Err(duplicate(name));
    }
    Ok(())
}

fn typed_names(
    items: &[(Name, syntax::TypeRef)],
    scopes: &Scopes<'_>,
    namespace: Namespace<'_>,
) -> Result<Vec<(String, Type)>, Diagnostic> {
    let mut names = BTreeMap::new();
    items
        .iter()
        .enumerate()
        .map(|(index, (name, ty))| {
            declare(&mut names, name, index)?;
            Ok((name.text.clone(), resolve_type(ty, scopes, namespace)?))
        })
        .collect()
}

fn resolve_type(
    reference: &syntax::TypeRef,
    scopes: &Scopes<'_>,
    namespace: Namespace<'_>,
) -> Result<Type, Diagnostic> {
    match reference {
        syntax::TypeRef::Tuple(items) => Ok(Type::Tuple(
            items
                .iter()
                .map(|ty| resolve_type(ty, scopes, namespace))
                .collect::<Result<_, _>>()?,
        )),
        syntax::TypeRef::Vector(item, length) => Ok(Type::Vector(
            Box::new(resolve_type(item, scopes, namespace)?),
            *length,
        )),
        syntax::TypeRef::Matrix(item, rows, cols) => Ok(Type::Matrix(
            Box::new(resolve_type(item, scopes, namespace)?),
            *rows,
            *cols,
        )),
        syntax::TypeRef::List(item) => {
            Ok(Type::List(Box::new(resolve_type(item, scopes, namespace)?)))
        }
        syntax::TypeRef::Named(name) => match resolve(scopes, namespace, name)? {
            Some(Symbol::Type(ty)) => Ok(ty.clone()),
            _ => Err(Diagnostic::new(
                "E0101",
                name.span,
                format!("unknown type '{}'", name.text),
            )),
        },
        syntax::TypeRef::Apply(name, _) => Err(Diagnostic::new(
            "E0101",
            name.span,
            format!("unknown type '{}'", name.text),
        )),
        syntax::TypeRef::Fixed { word, frac, span } => crate::fixed::Format::new(&word.text, *frac)
            .map(Type::Fixed)
            .ok_or_else(|| {
                Diagnostic::new(
                    "E0101",
                    *span,
                    format!("invalid fixed-point type Fixed<{}, {frac}>", word.text),
                )
            }),
    }
}

fn type_dependencies(ty: &Type, record_count: usize, edges: &mut BTreeSet<usize>) {
    match ty {
        Type::Record(index) => {
            edges.insert(*index);
        }
        Type::Enum(index) => {
            edges.insert(record_count + index);
        }
        Type::Tuple(items) => {
            for item in items {
                type_dependencies(item, record_count, edges);
            }
        }
        Type::Vector(item, _) | Type::Matrix(item, _, _) => {
            type_dependencies(item, record_count, edges)
        }
        Type::Bool
        | Type::I64
        | Type::F32
        | Type::F64
        | Type::Fixed(_)
        | Type::Duration
        | Type::Instant
        | Type::String
        | Type::CsvTable
        | Type::List(_) => {}
    }
}

fn contains_host_type(ty: &Type) -> bool {
    match ty {
        Type::String | Type::List(_) | Type::CsvTable => true,
        Type::Tuple(items) => items.iter().any(contains_host_type),
        Type::Vector(item, _) | Type::Matrix(item, _, _) => contains_host_type(item),
        _ => false,
    }
}

fn check_cycles<'a>(
    names: Vec<&Name>,
    edges: impl IntoIterator<Item = &'a BTreeSet<usize>>,
    message: &str,
) -> Result<(), Diagnostic> {
    let mut remaining = Vec::with_capacity(names.len());
    let mut dependents = vec![Vec::new(); names.len()];
    for (node, dependencies) in edges.into_iter().enumerate() {
        remaining.push(dependencies.len());
        for &dependency in dependencies {
            dependents[dependency].push(node);
        }
    }
    let mut ready = (0..names.len())
        .filter(|&node| remaining[node] == 0)
        .collect::<Vec<_>>();
    while let Some(node) = ready.pop() {
        for &dependent in &dependents[node] {
            remaining[dependent] -= 1;
            if remaining[dependent] == 0 {
                ready.push(dependent);
            }
        }
    }
    if let Some(node) = remaining.iter().position(|&count| count != 0) {
        return Err(Diagnostic::new("E0203", names[node].span, message));
    }
    Ok(())
}

type Flow = Option<BTreeSet<usize>>;

fn controller_type_error(span: Span, name: &str) -> Diagnostic {
    Diagnostic::new(
        "E0217",
        span,
        format!("controller subset v1 excludes the host type {name}"),
    )
}

fn static_integer(expr: &Expr) -> Option<i64> {
    match &expr.kind {
        ExprKind::I64(value) => Some(*value),
        ExprKind::Unary(Unary::Neg, value) => static_integer(value)?.checked_neg(),
        ExprKind::Binary(Binary::Add, left, right) => {
            static_integer(left)?.checked_add(static_integer(right)?)
        }
        ExprKind::Binary(Binary::Sub, left, right) => {
            static_integer(left)?.checked_sub(static_integer(right)?)
        }
        ExprKind::Binary(Binary::Mul, left, right) => {
            static_integer(left)?.checked_mul(static_integer(right)?)
        }
        ExprKind::Length(value) => match &value.ty {
            Type::Vector(_, length) => i64::try_from(*length).ok(),
            _ => None,
        },
        _ => None,
    }
}

struct Checker<'a> {
    program: &'a Program,
    scopes: &'a Scopes<'a>,
    namespace: Namespace<'a>,
    result: &'a Type,
    locals: Vec<Type>,
    slots: BTreeMap<String, usize>,
    calls: BTreeSet<usize>,
    controller_profile: bool,
    controller_effect: Option<Diagnostic>,
    controller_type: Option<Diagnostic>,
    uses_host_math: bool,
    uses_host_runtime: bool,
    bundled_source: bool,
    warnings: Vec<String>,
}

impl Checker<'_> {
    fn block(
        &mut self,
        statements: &[syntax::Stmt],
        flow: &mut Flow,
    ) -> Result<Vec<Stmt>, Diagnostic> {
        statements
            .iter()
            .map(|statement| self.statement(statement, flow))
            .collect()
    }

    fn statement(&mut self, statement: &syntax::Stmt, flow: &mut Flow) -> Result<Stmt, Diagnostic> {
        use syntax::Stmt as S;
        let Some(initialized) = flow.as_mut() else {
            let span = match statement {
                S::Assign(names, _) => names[0].span,
                S::Return(value) | S::Evaluate(value) | S::Assert(value) => value.span,
                S::For { index, .. } => index.span,
                S::If { branches, .. } => branches[0].0.span,
                S::Match { value, .. } => value.span,
            };
            return Err(Diagnostic::new(
                "E0204",
                span,
                "unreachable statement after return",
            ));
        };
        match statement {
            S::Assign(names, value) => {
                let mut checked = self.expr(value, initialized)?;
                if let [name] = names.as_slice() {
                    if let Some(&slot) = self.slots.get(&name.text) {
                        checked = self.coerce(checked, &self.locals[slot].clone())?;
                    }
                    let slot = self.assign_slot(name, &checked.ty, value.span)?;
                    initialized.insert(slot);
                    return Ok(Stmt::Assign(slot, checked));
                }
                let Type::Tuple(items) = &checked.ty else {
                    return Err(Diagnostic::new(
                        "E0201",
                        value.span,
                        "unpacking requires a tuple",
                    ));
                };
                if names.len() != items.len() {
                    return Err(Diagnostic::new(
                        "E0201",
                        value.span,
                        "tuple and assignment have different lengths",
                    ));
                }
                let mut unique = BTreeMap::new();
                let mut slots = Vec::new();
                for (name, ty) in names.iter().zip(items) {
                    declare(&mut unique, name, slots.len())?;
                    slots.push(self.assign_slot(name, ty, value.span)?);
                }
                initialized.extend(slots.iter().copied());
                Ok(Stmt::Unpack(slots, checked))
            }
            S::Evaluate(value) => Ok(Stmt::Evaluate(self.expr(value, initialized)?)),
            S::Assert(value) => {
                let checked = self.expr(value, initialized)?;
                self.require(checked.span, &Type::Bool, &checked.ty)?;
                Ok(Stmt::Assert(checked))
            }
            S::For {
                index,
                first,
                last,
                body,
            } => {
                let first = self.expr(first, initialized)?;
                let last = self.expr(last, initialized)?;
                self.require(first.span, &Type::I64, &first.ty)?;
                self.require(last.span, &Type::I64, &last.ty)?;
                if self.controller_profile && self.controller_effect.is_none() {
                    if let Some(bound) = [&first, &last]
                        .into_iter()
                        .find(|bound| static_integer(bound).is_none())
                    {
                        self.controller_effect = Some(Diagnostic::new(
                            "E0217",
                            bound.span,
                            "controller subset v1 requires compile-time integer bounds for 'for' loops",
                        ));
                    }
                }
                let (slot, previous) = self.bind(index, &Type::I64);
                let mut body_flow = Some(initialized.clone());
                body_flow.as_mut().unwrap().insert(slot);
                let body = self.block(body, &mut body_flow)?;
                self.restore(index, previous);
                Ok(Stmt::For {
                    index: slot,
                    first,
                    last,
                    body,
                })
            }
            S::Return(value) => {
                let checked = self.expr(value, initialized)?;
                let expected = self.result.clone();
                let checked = self.coerce(checked, &expected)?;
                *flow = None;
                Ok(Stmt::Return(checked))
            }
            S::If {
                branches,
                otherwise,
            } => {
                let mut exits = Vec::new();
                let mut checked_branches = Vec::new();
                for (condition, body) in branches {
                    let checked = self.expr(condition, initialized)?;
                    self.require(condition.span, &Type::Bool, &checked.ty)?;
                    let mut branch_flow = Some(initialized.clone());
                    checked_branches.push((checked, self.block(body, &mut branch_flow)?));
                    exits.extend(branch_flow);
                }
                let mut else_flow = Some(initialized.clone());
                let otherwise = self.block(otherwise, &mut else_flow)?;
                exits.extend(else_flow);
                *flow = join_flows(exits);
                Ok(Stmt::If {
                    branches: checked_branches,
                    otherwise,
                })
            }
            S::Match { value, arms } => {
                let checked = self.expr(value, initialized)?;
                let Type::Enum(enum_id) = checked.ty else {
                    return Err(Diagnostic::new(
                        "E0212",
                        value.span,
                        "match requires an enum value",
                    ));
                };
                let mut used = BTreeSet::new();
                let mut checked_arms = Vec::new();
                let mut exits = Vec::new();
                for arm in arms {
                    let slot = self.variant(enum_id, &arm.ty, &arm.variant)?;
                    if !used.insert(slot) {
                        return Err(Diagnostic::new(
                            "E0212",
                            arm.variant.span,
                            "duplicate match case",
                        ));
                    }
                    let payload = &self.program.enums[enum_id].payloads[slot];
                    if arm.bindings.len() != payload.len() {
                        return Err(Diagnostic::new(
                            "E0212",
                            arm.variant.span,
                            format!("case expects {} payload bindings", payload.len()),
                        ));
                    }
                    let mut unique = BTreeMap::new();
                    let mut arm_initialized = initialized.clone();
                    let mut bindings = Vec::new();
                    let mut previous = Vec::new();
                    for (name, ty) in arm.bindings.iter().zip(payload) {
                        declare(&mut unique, name, bindings.len())?;
                        let (slot, old) = self.bind(name, ty);
                        arm_initialized.insert(slot);
                        bindings.push(slot);
                        previous.push(old);
                    }
                    let mut arm_flow = Some(arm_initialized);
                    let body = self.block(&arm.body, &mut arm_flow)?;
                    for (name, old) in arm.bindings.iter().zip(previous) {
                        self.restore(name, old);
                    }
                    checked_arms.push(MatchArm {
                        variant: slot,
                        bindings,
                        body,
                    });
                    exits.extend(arm_flow);
                }
                let missing = self.program.enums[enum_id]
                    .variants
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !used.contains(index))
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>();
                if !missing.is_empty() {
                    return Err(Diagnostic::new(
                        "E0212",
                        value.span,
                        format!("non-exhaustive match; missing {}", missing.join(", ")),
                    ));
                }
                *flow = join_flows(exits);
                Ok(Stmt::Match {
                    value: checked,
                    arms: checked_arms,
                })
            }
        }
    }

    fn bind(&mut self, name: &Name, ty: &Type) -> (usize, Option<usize>) {
        let slot = self.locals.len();
        self.locals.push(ty.clone());
        (slot, self.slots.insert(name.text.clone(), slot))
    }

    fn restore(&mut self, name: &Name, prior: Option<usize>) {
        if let Some(slot) = prior {
            self.slots.insert(name.text.clone(), slot);
        } else {
            self.slots.remove(&name.text);
        }
    }

    fn assign_slot(&mut self, name: &Name, ty: &Type, span: Span) -> Result<usize, Diagnostic> {
        if let Some(&slot) = self.slots.get(&name.text) {
            self.require(span, &self.locals[slot], ty)?;
            Ok(slot)
        } else {
            Ok(self.bind(name, ty).0)
        }
    }

    fn variant(&self, enum_id: usize, ty: &Name, variant: &Name) -> Result<usize, Diagnostic> {
        let item = &self.program.enums[enum_id];
        if !matches!(
            resolve(self.scopes, self.namespace, ty)?,
            Some(Symbol::Type(Type::Enum(id))) if *id == enum_id
        ) {
            return Err(Diagnostic::new(
                "E0212",
                ty.span,
                format!("expected enum '{}'", display_name(&item.name)),
            ));
        }
        item.variants
            .iter()
            .position(|name| *name == variant.text)
            .ok_or_else(|| {
                Diagnostic::new(
                    "E0103",
                    variant.span,
                    format!(
                        "enum '{}' has no variant '{}'",
                        display_name(&item.name),
                        variant.text
                    ),
                )
            })
    }

    fn require(&self, span: Span, expected: &Type, actual: &Type) -> Result<(), Diagnostic> {
        if expected != actual {
            return Err(self.program.mismatch(span, expected, actual));
        }
        Ok(())
    }

    fn coerce(&mut self, expr: Expr, expected: &Type) -> Result<Expr, Diagnostic> {
        if &expr.ty == expected {
            return Ok(expr);
        }
        let span = expr.span;
        match (expected, &expr.kind, &expr.ty) {
            (Type::Fixed(format), ExprKind::I64(value), _) => {
                self.fixed_literal(*value as f64, *format, span)
            }
            (Type::Fixed(format), ExprKind::F32(value), _) => {
                self.fixed_literal(f64::from(*value), *format, span)
            }
            (Type::Fixed(format), ExprKind::F64(value), _) => {
                self.fixed_literal(*value, *format, span)
            }
            (Type::Fixed(format), ExprKind::Unary(Unary::Neg, inner), _) => match inner.kind {
                ExprKind::I64(value) => self.fixed_literal(-(value as f64), *format, span),
                ExprKind::F32(value) => self.fixed_literal(-f64::from(value), *format, span),
                ExprKind::F64(value) => self.fixed_literal(-value, *format, span),
                _ => rescale_fixed(expr, *format),
            },
            (Type::Fixed(format), _, Type::Fixed(_)) => rescale_fixed(expr, *format),
            (Type::F32, ExprKind::I64(value), _) => Ok(Expr {
                kind: ExprKind::F32(*value as f32),
                ty: Type::F32,
                span,
            }),
            (Type::F32, ExprKind::F32(value), _) => Ok(Expr {
                kind: ExprKind::F32(*value),
                ty: Type::F32,
                span,
            }),
            (Type::F32, ExprKind::F64(value), _) => Ok(Expr {
                kind: ExprKind::F32(*value as f32),
                ty: Type::F32,
                span,
            }),
            (Type::F64, ExprKind::I64(value), _) => Ok(Expr {
                kind: ExprKind::F64(*value as f64),
                ty: Type::F64,
                span,
            }),
            (Type::F32, ExprKind::Unary(Unary::Neg, inner), _) => {
                let kind = match inner.kind {
                    ExprKind::I64(value) => ExprKind::F32(-(value as f32)),
                    ExprKind::F64(value) => ExprKind::F32(-(value as f32)),
                    _ => {
                        self.require(span, expected, &expr.ty)?;
                        return Ok(expr);
                    }
                };
                Ok(Expr {
                    kind,
                    ty: Type::F32,
                    span,
                })
            }
            (Type::F64, ExprKind::Unary(Unary::Neg, inner), _) => {
                let ExprKind::I64(value) = inner.kind else {
                    self.require(span, expected, &expr.ty)?;
                    return Ok(expr);
                };
                Ok(Expr {
                    kind: ExprKind::F64(-(value as f64)),
                    ty: Type::F64,
                    span,
                })
            }
            _ => {
                self.require(span, expected, &expr.ty)?;
                Ok(expr)
            }
        }
    }

    fn expr(
        &mut self,
        source: &syntax::Expr,
        initialized: &BTreeSet<usize>,
    ) -> Result<Expr, Diagnostic> {
        let expr = self.check_expr(source, initialized)?;
        if self.controller_profile && self.controller_type.is_none() {
            self.controller_type = self
                .program
                .controller_host_type(&expr.ty)
                .map(|name| controller_type_error(expr.span, name));
        }
        Ok(expr)
    }

    fn check_expr(
        &mut self,
        source: &syntax::Expr,
        initialized: &BTreeSet<usize>,
    ) -> Result<Expr, Diagnostic> {
        use syntax::ExprKind as E;
        let (kind, ty) = match &source.kind {
            E::Bool(value) => (ExprKind::Bool(*value), Type::Bool),
            E::I64(value) => (ExprKind::I64(*value), Type::I64),
            E::F32(value) => (ExprKind::F32(*value), Type::F32),
            E::F64(value) => (ExprKind::F64(*value), Type::F64),
            E::Duration(value) => (ExprKind::Duration(*value), Type::Duration),
            E::After(_) => {
                return Err(Diagnostic::new(
                    "E0221",
                    source.span,
                    "`after` is valid in a state transition guard",
                ))
            }
            E::Approx {
                left,
                right,
                tolerance,
            } => {
                let left = self.expr(left, initialized)?;
                let right = self.expr(right, initialized)?;
                let tolerance = self.expr(tolerance, initialized)?;
                if left.ty != right.ty
                    || !matches!(left.ty, Type::I64 | Type::F32 | Type::F64 | Type::Fixed(_))
                {
                    return Err(Diagnostic::new(
                        "E0201",
                        source.span,
                        "`~=` compares two values of the same numeric type",
                    ));
                }
                self.require(tolerance.span, &left.ty, &tolerance.ty)?;
                return Ok(Expr {
                    kind: ExprKind::Approx {
                        left: Box::new(left),
                        right: Box::new(right),
                        tolerance: Box::new(tolerance),
                    },
                    ty: Type::Bool,
                    span: source.span,
                });
            }
            E::If(condition, then, otherwise) => {
                let condition_checked = self.expr(condition, initialized)?;
                self.require(condition.span, &Type::Bool, &condition_checked.ty)?;
                let mut then_checked = self.expr(then, initialized)?;
                let mut otherwise_checked = self.expr(otherwise, initialized)?;
                if then_checked.ty != otherwise_checked.ty {
                    let target = then_checked.ty.clone();
                    match self.coerce(otherwise_checked, &target) {
                        Ok(value) => otherwise_checked = value,
                        Err(_) => {
                            // The else value is rebuilt, as `coerce` consumed it.
                            otherwise_checked = self.expr(otherwise, initialized)?;
                            let target = otherwise_checked.ty.clone();
                            then_checked = self.coerce(then_checked, &target)?;
                        }
                    }
                }
                let ty = then_checked.ty.clone();
                (
                    ExprKind::If(
                        Box::new(condition_checked),
                        Box::new(then_checked),
                        Box::new(otherwise_checked),
                    ),
                    ty,
                )
            }
            E::Unit(inner, _) => return self.check_expr(inner, initialized),
            E::String(value) => {
                self.uses_host_runtime = true;
                (ExprKind::String(value.clone()), Type::String)
            }
            E::Name(name) => {
                if !self.slots.contains_key(&name.text) {
                    if let Some(Symbol::Constant(value)) =
                        resolve(self.scopes, self.namespace, name)?
                    {
                        let mut literal = self.expr(value, initialized)?;
                        literal.span = source.span;
                        return Ok(literal);
                    }
                }
                let slot = self.slots.get(&name.text).copied().ok_or_else(|| {
                    Diagnostic::new("E0101", name.span, format!("unknown local '{}'", name.text))
                })?;
                if !initialized.contains(&slot) {
                    return Err(Diagnostic::new(
                        "E0205",
                        name.span,
                        format!("'{}' may be uninitialized on this path", name.text),
                    ));
                }
                (ExprKind::Local(slot), self.locals[slot].clone())
            }
            E::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| self.expr(item, initialized))
                    .collect::<Result<Vec<_>, _>>()?;
                let ty = Type::Tuple(items.iter().map(|item| item.ty.clone()).collect());
                (ExprKind::Tuple(items), ty)
            }
            E::Vector(items) => {
                let items = items
                    .iter()
                    .map(|item| self.expr(item, initialized))
                    .collect::<Result<Vec<_>, _>>()?;
                let first = items.first().ok_or_else(|| {
                    Diagnostic::new("E0213", source.span, "empty vector literals need a type")
                })?;
                for item in &items[1..] {
                    self.require(item.span, &first.ty, &item.ty)?;
                }
                let ty = Type::Vector(Box::new(first.ty.clone()), items.len());
                (ExprKind::Vector(items), ty)
            }
            E::Matrix(rows) => {
                let row_count = rows.len();
                let first_row = rows.first().ok_or_else(|| {
                    Diagnostic::new("E0213", source.span, "empty matrix literals need a type")
                })?;
                let col_count = first_row.len();
                if col_count == 0 {
                    return Err(Diagnostic::new(
                        "E0213",
                        source.span,
                        "empty matrix literals need a type",
                    ));
                }
                for row in rows {
                    if row.len() != col_count {
                        return Err(Diagnostic::new(
                            "E0213",
                            source.span,
                            format!(
                                "matrix rows must have the same length, found {col_count} and {}; a `-` with a space on both sides is a subtraction, so write a negative entry as `-x` with no space after the sign",
                                row.len()
                            ),
                        ));
                    }
                }
                let mut items = Vec::with_capacity(row_count * col_count);
                for row in rows {
                    for item in row {
                        items.push(self.expr(item, initialized)?);
                    }
                }
                let first = &items[0];
                for item in &items[1..] {
                    self.require(item.span, &first.ty, &item.ty)?;
                }
                if !matches!(first.ty, Type::I64 | Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        source.span,
                        format!(
                            "matrix literals need I64, F32 or F64 entries, found {}",
                            self.program.type_name(&first.ty)
                        ),
                    ));
                }
                let ty = Type::Matrix(Box::new(first.ty.clone()), row_count, col_count);
                (ExprKind::Matrix(items), ty)
            }
            E::Index(base, index) => {
                let base = self.expr(base, initialized)?;
                let (length, ty) = match &base.ty {
                    Type::Vector(item, length) => (Some(*length), (**item).clone()),
                    Type::List(item) => (None, (**item).clone()),
                    Type::Matrix(item, rows, cols) => {
                        (Some(*rows), Type::Vector(item.clone(), *cols))
                    }
                    _ => {
                        return Err(Diagnostic::new(
                            "E0213",
                            base.span,
                            "indexing requires a vector, matrix or list",
                        ))
                    }
                };
                let index = self.index(index, length, initialized)?;
                (ExprKind::Index(Box::new(base), Box::new(index)), ty)
            }
            E::Field(base, name) => {
                if let Some(path) = base.path() {
                    let head = path.text.split('.').next().unwrap();
                    if !self.slots.contains_key(head) {
                        if let Some(Symbol::Type(Type::Enum(enum_id))) =
                            resolve(self.scopes, self.namespace, &path)?
                        {
                            let slot = self.variant(*enum_id, &path, name)?;
                            if !self.program.enums[*enum_id].payloads[slot].is_empty() {
                                return Err(Diagnostic::new(
                                    "E0212",
                                    name.span,
                                    "variant requires payload arguments",
                                ));
                            }
                            return Ok(Expr {
                                kind: ExprKind::Variant(*enum_id, slot, Vec::new()),
                                ty: Type::Enum(*enum_id),
                                span: source.span,
                            });
                        }
                        if path.text == head
                            && module_namespace(self.scopes, self.namespace.file, head).is_some()
                        {
                            let member = Name {
                                text: format!("{head}.{}", name.text),
                                span: source.span,
                            };
                            if let Some(Symbol::Constant(value)) =
                                resolve(self.scopes, self.namespace, &member)?
                            {
                                let mut literal = self.expr(value, initialized)?;
                                literal.span = source.span;
                                return Ok(literal);
                            }
                            return Err(Diagnostic::new(
                                "E0101",
                                member.span,
                                format!("unknown constant '{}'", member.text),
                            ));
                        }
                    }
                }
                let base = self.expr(base, initialized)?;
                let Type::Record(record) = base.ty else {
                    return Err(Diagnostic::new(
                        "E0201",
                        name.span,
                        "field access requires a record",
                    ));
                };
                let record = &self.program.records[record];
                let (index, (_, ty)) = record
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (field, _))| *field == name.text)
                    .ok_or_else(|| {
                        Diagnostic::new(
                            "E0103",
                            name.span,
                            format!(
                                "record '{}' has no field '{}'",
                                display_name(&record.name),
                                name.text
                            ),
                        )
                    })?;
                (ExprKind::Field(Box::new(base), index), ty.clone())
            }
            E::Call(name, arguments) => self.call(name, arguments, initialized)?,
            E::Convert(ty, value) => {
                let expected = resolve_type(ty, self.scopes, self.namespace)?;
                let checked = self.expr(value, initialized)?;
                return convert_explicit(checked, &expected);
            }
            E::Unary(op, value) => {
                let checked = self.expr(value, initialized)?;
                let ty = match op {
                    Unary::Not => Type::Bool,
                    Unary::Neg if checked.ty == Type::I64 => Type::I64,
                    Unary::Neg if checked.ty == Type::F32 => Type::F32,
                    Unary::Neg if matches!(checked.ty, Type::Fixed(_)) => checked.ty.clone(),
                    Unary::Neg if checked.ty == Type::Duration => Type::Duration,
                    Unary::Neg => Type::F64,
                };
                self.require(value.span, &ty, &checked.ty)?;
                (ExprKind::Unary(*op, Box::new(checked)), ty)
            }
            E::Binary(op @ (Binary::ElMul | Binary::ElDiv), left, right) => {
                return self.elementwise(*op, left, right, source.span, initialized);
            }
            E::Binary(op, left, right) => {
                let mut checked_left = self.expr(left, initialized)?;
                let mut checked_right = self.expr(right, initialized)?;
                if is_matrix(&checked_left.ty) || is_matrix(&checked_right.ty) {
                    return self.matrix_binary(*op, checked_left, checked_right, source.span);
                }
                if matches!(checked_left.ty, Type::Vector(_, _))
                    || matches!(checked_right.ty, Type::Vector(_, _))
                {
                    return self.vector_binary(*op, checked_left, checked_right, source.span);
                }
                if matches!(checked_left.ty, Type::Fixed(_))
                    || matches!(checked_right.ty, Type::Fixed(_))
                {
                    return fixed_binary(*op, checked_left, checked_right, source.span);
                }
                if matches!(checked_left.ty, Type::F32 | Type::F64) {
                    checked_right = self.coerce(checked_right, &checked_left.ty.clone())?;
                } else if matches!(checked_right.ty, Type::F32 | Type::F64) {
                    checked_left = self.coerce(checked_left, &checked_right.ty.clone())?;
                }
                let (operand, right_ty, result) = time_or_numeric_binary(
                    *op,
                    &checked_left.ty,
                    &checked_right.ty,
                    self.program.is_copy(&checked_left.ty),
                );
                self.require(left.span, &operand, &checked_left.ty)?;
                self.require(right.span, &right_ty, &checked_right.ty)?;
                (
                    ExprKind::Binary(*op, Box::new(checked_left), Box::new(checked_right)),
                    result,
                )
            }
        };
        Ok(Expr {
            kind,
            ty,
            span: source.span,
        })
    }

    fn call(
        &mut self,
        name: &Name,
        arguments: &[(Option<Name>, syntax::Expr)],
        initialized: &BTreeSet<usize>,
    ) -> Result<(ExprKind, Type), Diagnostic> {
        if name
            .text
            .split_once('.')
            .is_some_and(|(head, _)| self.slots.contains_key(head))
        {
            return Err(Diagnostic::new(
                "E0101",
                name.span,
                "function calls on values are not supported",
            ));
        }
        let target = resolve(self.scopes, self.namespace, name)?;
        let record = match target {
            Some(Symbol::Type(Type::Record(index))) => Some(*index),
            _ => None,
        };
        if let Some(index) = record {
            if arguments.iter().any(|(label, _)| label.is_some()) {
                let fields = self.named_fields(index, arguments, initialized)?;
                if fields.len() != self.program.records[index].fields.len() {
                    let missing = self.program.records[index]
                        .fields
                        .iter()
                        .enumerate()
                        .find(|(slot, _)| !fields.iter().any(|(index, _)| index == slot))
                        .unwrap()
                        .1;
                    return Err(Diagnostic::new(
                        "E0214",
                        name.span,
                        format!("missing field '{}'", missing.0),
                    ));
                }
                return Ok((ExprKind::Record(index, fields), Type::Record(index)));
            }
        }
        if !matches!(target, Some(Symbol::Function(_) | Symbol::Type(_))) {
            if name.text == "update" {
                let Some(((None, base), fields)) = arguments.split_first() else {
                    return Err(Diagnostic::new(
                        "E0214",
                        name.span,
                        "expected update(record, field = value, ...)",
                    ));
                };
                let base = self.expr(base, initialized)?;
                let Type::Record(index) = base.ty else {
                    return Err(Diagnostic::new(
                        "E0214",
                        base.span,
                        "update requires a record",
                    ));
                };
                let fields = self.named_fields(index, fields, initialized)?;
                return Ok((
                    ExprKind::Update(Box::new(base), fields),
                    Type::Record(index),
                ));
            }
            if name.text == "setindex" {
                let [(None, base), (None, value), (None, index)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0213",
                        name.span,
                        "expected setindex(vector, value, index)",
                    ));
                };
                let base = self.expr(base, initialized)?;
                let Type::Vector(item, length) = &base.ty else {
                    return Err(Diagnostic::new(
                        "E0213",
                        base.span,
                        "setindex requires a fixed vector",
                    ));
                };
                let value = self.expr(value, initialized)?;
                self.require(value.span, item, &value.ty)?;
                let index = self.index(index, Some(*length), initialized)?;
                let ty = base.ty.clone();
                return Ok((
                    ExprKind::SetIndex(Box::new(base), Box::new(value), Box::new(index)),
                    ty,
                ));
            }
        }
        if let Some((Some(label), _)) = arguments.iter().find(|(label, _)| label.is_some()) {
            return Err(Diagnostic::new(
                "E0214",
                label.span,
                "named arguments require a record constructor or update",
            ));
        }
        if let Some(converted) = self.float_to_int(name, arguments, target, initialized)? {
            return Ok(converted);
        }
        if target.is_none() {
            if let Some((ty, variant)) = name.text.rsplit_once('.') {
                let ty = Name {
                    text: ty.into(),
                    span: name.span,
                };
                if let Some(Symbol::Type(Type::Enum(id))) =
                    resolve(self.scopes, self.namespace, &ty)?
                {
                    let variant = Name {
                        text: variant.into(),
                        span: name.span,
                    };
                    let slot = self.variant(*id, &ty, &variant)?;
                    let expected = &self.program.enums[*id].payloads[slot];
                    let checked = self.check_arguments(name, arguments, expected, initialized)?;
                    return Ok((ExprKind::Variant(*id, slot, checked), Type::Enum(*id)));
                }
            }
            if name.text == "nanoseconds" {
                let [(_, value)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        "nanoseconds expects one argument",
                    ));
                };
                let value = self.expr(value, initialized)?;
                self.require(value.span, &Type::Duration, &value.ty)?;
                return Ok((ExprKind::Nanoseconds(Box::new(value)), Type::I64));
            }
            if name.text == "instant" {
                let [(_, value)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        "instant expects one argument",
                    ));
                };
                let value = self.expr(value, initialized)?;
                self.require(value.span, &Type::I64, &value.ty)?;
                return Ok((ExprKind::Instant(Box::new(value)), Type::Instant));
            }
            if name.text == "length" {
                let [(_, value)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        "length expects one argument",
                    ));
                };
                let value = self.expr(value, initialized)?;
                if !matches!(value.ty, Type::Vector(_, _) | Type::List(_)) {
                    return Err(Diagnostic::new(
                        "E0213",
                        value.span,
                        "length requires a vector or list",
                    ));
                }
                return Ok((ExprKind::Length(Box::new(value)), Type::I64));
            }
            if matches!(name.text.as_str(), "atan2" | "min" | "max" | "dot" | "norm") {
                return self.numeric_builtin(name, arguments, initialized);
            }
            if let Some(host) = Host::from_name(&name.text).filter(|_| self.bundled_source) {
                let (parameters, result) = host.signature();
                let checked = self.check_arguments(name, arguments, parameters, initialized)?;
                self.uses_host_runtime = true;
                if self.controller_profile {
                    self.controller_effect.get_or_insert_with(|| {
                        Diagnostic::new(
                            "E0217",
                            name.span,
                            format!(
                                "controller subset v1 excludes the host operation '{}'",
                                host.name()
                            ),
                        )
                    });
                }
                return Ok((ExprKind::Host(host, checked), result));
            }
        }
        let math = Math::from_name(&name.text);
        let (parameters, result, target) = if let Some(Symbol::Function(index)) = target {
            let index = *index;
            let function = &self.program.functions[index];
            self.calls.insert(index);
            (
                function.parameters.clone(),
                function.result.clone(),
                Ok(index),
            )
        } else if let Some(index) = record {
            let parameters = self.program.records[index]
                .fields
                .iter()
                .map(|(_, ty)| ty.clone())
                .collect();
            (parameters, Type::Record(index), Err(index))
        } else if math.is_some() || matches!(name.text.as_str(), "F64" | "F32" | "abs") {
            let [(_, argument)] = arguments else {
                return Err(Diagnostic::new(
                    "E0206",
                    name.span,
                    format!(
                        "'{}' expects 1 argument, got {}",
                        name.text,
                        arguments.len()
                    ),
                ));
            };
            let checked = self.expr(argument, initialized)?;
            if let Some(math) = math {
                if !matches!(checked.ty, Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        argument.span,
                        format!(
                            "'{}' is not provided by {}",
                            name.text,
                            self.program.type_name(&checked.ty)
                        ),
                    ));
                }
                self.uses_host_math = true;
                let ty = checked.ty.clone();
                return Ok((ExprKind::Math(math, Box::new(checked)), ty));
            }
            if name.text == "abs" {
                if !matches!(
                    checked.ty,
                    Type::I64 | Type::F32 | Type::F64 | Type::Fixed(_)
                ) {
                    return Err(Diagnostic::new(
                        "E0222",
                        argument.span,
                        format!(
                            "'abs' is not provided by {}",
                            self.program.type_name(&checked.ty)
                        ),
                    ));
                }
                let ty = checked.ty.clone();
                return Ok((ExprKind::Abs(Box::new(checked)), ty));
            }
            if matches!(checked.ty, Type::Fixed(_)) {
                if name.text == "F32" {
                    let as_f64 = Expr {
                        kind: ExprKind::FixedToF64(Box::new(checked)),
                        ty: Type::F64,
                        span: argument.span,
                    };
                    return Ok((ExprKind::ToF32(Box::new(as_f64)), Type::F32));
                }
                return Ok((ExprKind::FixedToF64(Box::new(checked)), Type::F64));
            }
            self.require(argument.span, &Type::I64, &checked.ty)?;
            if name.text == "F32" {
                return Ok((ExprKind::ToF32(Box::new(checked)), Type::F32));
            }
            return Ok((ExprKind::ToF64(Box::new(checked)), Type::F64));
        } else {
            return Err(Diagnostic::new(
                "E0101",
                name.span,
                format!("unknown function or record '{}'", name.text),
            ));
        };
        let checked = self.check_arguments(name, arguments, &parameters, initialized)?;
        let call = match target {
            Ok(function) => ExprKind::Call(function, checked),
            Err(record) => ExprKind::Record(record, checked.into_iter().enumerate().collect()),
        };
        Ok((call, result))
    }

    fn check_arguments(
        &mut self,
        name: &Name,
        arguments: &[(Option<Name>, syntax::Expr)],
        parameters: &[Type],
        initialized: &BTreeSet<usize>,
    ) -> Result<Vec<Expr>, Diagnostic> {
        if arguments.len() != parameters.len() {
            return Err(Diagnostic::new(
                "E0206",
                name.span,
                format!(
                    "'{}' expects {} arguments, got {}",
                    name.text,
                    parameters.len(),
                    arguments.len()
                ),
            ));
        }
        arguments
            .iter()
            .zip(parameters)
            .map(|((_, argument), expected)| {
                let checked = self.expr(argument, initialized)?;
                let checked = self.coerce(checked, expected)?;
                Ok(checked)
            })
            .collect()
    }

    fn named_fields(
        &mut self,
        record: usize,
        arguments: &[(Option<Name>, syntax::Expr)],
        initialized: &BTreeSet<usize>,
    ) -> Result<Vec<(usize, Expr)>, Diagnostic> {
        let fields = &self.program.records[record].fields;
        let mut used = BTreeSet::new();
        arguments
            .iter()
            .map(|(label, value)| {
                let label = label.as_ref().ok_or_else(|| {
                    Diagnostic::new("E0214", value.span, "expected a named field")
                })?;
                let (slot, (_, expected)) = fields
                    .iter()
                    .enumerate()
                    .find(|(_, (field, _))| *field == label.text)
                    .ok_or_else(|| {
                        Diagnostic::new(
                            "E0103",
                            label.span,
                            format!("unknown field '{}'", label.text),
                        )
                    })?;
                if !used.insert(slot) {
                    return Err(Diagnostic::new(
                        "E0214",
                        label.span,
                        format!("duplicate field '{}'", label.text),
                    ));
                }
                let value = self.expr(value, initialized)?;
                let expected = expected.clone();
                let value = self.coerce(value, &expected)?;
                Ok((slot, value))
            })
            .collect()
    }

    fn index(
        &mut self,
        index: &syntax::Expr,
        length: Option<usize>,
        initialized: &BTreeSet<usize>,
    ) -> Result<Expr, Diagnostic> {
        let index = self.expr(index, initialized)?;
        self.require(index.span, &Type::I64, &index.ty)?;
        if let ExprKind::I64(value) = index.kind {
            if usize::try_from(value)
                .ok()
                .is_none_or(|value| value == 0 || length.is_some_and(|length| value > length))
            {
                return Err(Diagnostic::new(
                    "E0213",
                    index.span,
                    length.map_or_else(
                        || "list index must be positive".into(),
                        |length| format!("vector index must be in 1:{length}"),
                    ),
                ));
            }
        }
        Ok(index)
    }

    fn vector_binary(
        &mut self,
        op: Binary,
        mut left: Expr,
        mut right: Expr,
        span: Span,
    ) -> Result<Expr, Diagnostic> {
        match op {
            Binary::Add | Binary::Sub => {
                let Type::Vector(item, length) = left.ty.clone() else {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "vector addition and subtraction need two vectors of the same shape",
                    ));
                };
                if vector_numeric_item(&left.ty).is_none() {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        format!(
                            "vector arithmetic is not provided by {}",
                            self.program.type_name(&left.ty)
                        ),
                    ));
                }
                self.require(right.span, &Type::Vector(item, length), &right.ty)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            Binary::Mul => {
                if matches!(left.ty, Type::Vector(_, _)) && matches!(right.ty, Type::Vector(_, _)) {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "vector products use dot(a, b); '*' scales a vector by a number",
                    ));
                }
                if matches!(right.ty, Type::Vector(_, _)) {
                    std::mem::swap(&mut left, &mut right);
                }
                let Some(item) = vector_numeric_item(&left.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        format!(
                            "vector scaling is not provided by {}",
                            self.program.type_name(&left.ty)
                        ),
                    ));
                };
                right = self.coerce(right, &item)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            Binary::Div => {
                let Some(item) = vector_numeric_item(&left.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "vector division needs a vector on the left and a number on the right",
                    ));
                };
                if !matches!(item, Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        "vector division needs a floating-point vector",
                    ));
                }
                right = self.coerce(right, &item)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            _ => Err(Diagnostic::new(
                "E0201",
                span,
                "this operator is not defined for vectors",
            )),
        }
    }

    fn matrix_binary(
        &mut self,
        op: Binary,
        mut left: Expr,
        mut right: Expr,
        span: Span,
    ) -> Result<Expr, Diagnostic> {
        match op {
            Binary::Add | Binary::Sub => {
                let Type::Matrix(item, rows, cols) = left.ty.clone() else {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "matrix addition and subtraction need two matrices of the same shape",
                    ));
                };
                if matrix_numeric_item(&left.ty).is_none() {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        format!(
                            "matrix arithmetic is not provided by {}",
                            self.program.type_name(&left.ty)
                        ),
                    ));
                }
                self.require(right.span, &Type::Matrix(item, rows, cols), &right.ty)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            Binary::Mul => {
                if let (Type::Matrix(left_item, rows, inner), Type::Matrix(_, right_inner, cols)) =
                    (left.ty.clone(), right.ty.clone())
                {
                    if inner != right_inner {
                        return Err(Diagnostic::new(
                            "E0213",
                            span,
                            format!(
                                "matrix product needs a {rows} × {inner} matrix and a {right_inner} × {cols} matrix"
                            ),
                        ));
                    }
                    self.require(
                        right.span,
                        &Type::Matrix(left_item.clone(), right_inner, cols),
                        &right.ty,
                    )?;
                    let Some(item) = matrix_numeric_item(&left.ty).cloned() else {
                        return Err(Diagnostic::new(
                            "E0222",
                            span,
                            format!(
                                "matrix products are not provided by {}",
                                self.program.type_name(&left.ty)
                            ),
                        ));
                    };
                    return Ok(Expr {
                        kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                        ty: Type::Matrix(Box::new(item), rows, cols),
                        span,
                    });
                }
                if let (Type::Matrix(item, rows, cols), Type::Vector(_, length)) =
                    (left.ty.clone(), right.ty.clone())
                {
                    if cols != length {
                        return Err(Diagnostic::new(
                            "E0213",
                            span,
                            format!(
                                "a {rows} × {cols} matrix expects a vector of length {cols}, found {}",
                                self.program.type_name(&right.ty)
                            ),
                        ));
                    }
                    self.require(right.span, &Type::Vector(item.clone(), cols), &right.ty)?;
                    return Ok(Expr {
                        kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                        ty: Type::Vector(item, rows),
                        span,
                    });
                }
                if matches!(left.ty, Type::Vector(_, _)) {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "matrix-vector products use A * x with the matrix on the left",
                    ));
                }
                if matches!(right.ty, Type::Matrix(_, _, _)) {
                    std::mem::swap(&mut left, &mut right);
                }
                let Some(item) = matrix_numeric_item(&left.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        format!(
                            "matrix scaling is not provided by {}",
                            self.program.type_name(&left.ty)
                        ),
                    ));
                };
                right = self.coerce(right, &item)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            Binary::Div => {
                let Some(item) = matrix_numeric_item(&left.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0201",
                        span,
                        "matrix division needs a matrix on the left and a number on the right",
                    ));
                };
                if !matches!(item, Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        span,
                        "matrix division needs a floating-point matrix",
                    ));
                }
                right = self.coerce(right, &item)?;
                let ty = left.ty.clone();
                Ok(Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    ty,
                    span,
                })
            }
            _ => Err(Diagnostic::new(
                "E0201",
                span,
                "this operator is not defined for matrices",
            )),
        }
    }

    /// `a .* b` and `a ./ b` become a vector or matrix literal of `a[i] * b[i]` items, so both
    /// backends, units and element types follow the scalar `*` and `/` rules.
    fn elementwise(
        &mut self,
        op: Binary,
        left: &syntax::Expr,
        right: &syntax::Expr,
        span: Span,
        initialized: &BTreeSet<usize>,
    ) -> Result<Expr, Diagnostic> {
        let scalar = if matches!(op, Binary::ElMul) {
            Binary::Mul
        } else {
            Binary::Div
        };
        let operator = if matches!(op, Binary::ElMul) {
            ".*"
        } else {
            "./"
        };
        let checked_left = self.expr(left, initialized)?;
        let checked_right = self.expr(right, initialized)?;
        if !matches!(checked_left.ty, Type::Vector(_, _) | Type::Matrix(_, _, _)) {
            return Err(Diagnostic::new(
                "E0201",
                span,
                format!("`{operator}` works on two vectors or two matrices of one shape; use the plain operator for numbers"),
            ));
        }
        self.require(right.span, &checked_left.ty, &checked_right.ty)?;
        let literal = |value: usize| syntax::Expr {
            kind: syntax::ExprKind::I64(value as i64),
            span,
        };
        let item = |base: &syntax::Expr, index: usize| syntax::Expr {
            kind: syntax::ExprKind::Index(Box::new(base.clone()), Box::new(literal(index))),
            span,
        };
        let product = |left: syntax::Expr, right: syntax::Expr| syntax::Expr {
            kind: syntax::ExprKind::Binary(scalar, Box::new(left), Box::new(right)),
            span,
        };
        let (kind, ty) = match &checked_left.ty {
            Type::Vector(_, length) => {
                let items = (1..=*length)
                    .map(|i| self.expr(&product(item(left, i), item(right, i)), initialized))
                    .collect::<Result<Vec<_>, _>>()?;
                let ty = Type::Vector(Box::new(items[0].ty.clone()), *length);
                (ExprKind::Vector(items), ty)
            }
            Type::Matrix(_, rows, cols) => {
                let mut items = Vec::new();
                for r in 1..=*rows {
                    for c in 1..=*cols {
                        let cell = |base: &syntax::Expr| item(&item(base, r), c);
                        items.push(self.expr(&product(cell(left), cell(right)), initialized)?);
                    }
                }
                let ty = Type::Matrix(Box::new(items[0].ty.clone()), *rows, *cols);
                (ExprKind::Matrix(items), ty)
            }
            _ => unreachable!("checked vector or matrix"),
        };
        Ok(Expr { kind, ty, span })
    }

    /// `I64(x)` (exact or trap) and `floor(I64, x)`, `trunc(I64, x)`, `round(I64, x)`.
    fn float_to_int(
        &mut self,
        name: &Name,
        arguments: &[(Option<Name>, syntax::Expr)],
        target: Option<&Symbol>,
        initialized: &BTreeSet<usize>,
    ) -> Result<Option<(ExprKind, Type)>, Diagnostic> {
        let (mode, value) = match (name.text.as_str(), arguments) {
            ("I64", [(_, value)]) if matches!(target, Some(Symbol::Type(Type::I64))) => {
                (IntRound::Exact, value)
            }
            ("floor" | "trunc" | "round", [(_, to), (_, value)])
                if target.is_none()
                    && matches!(&to.kind, syntax::ExprKind::Name(ty) if ty.text == "I64") =>
            {
                let mode = match name.text.as_str() {
                    "floor" => IntRound::Floor,
                    "trunc" => IntRound::Trunc,
                    _ => IntRound::Round,
                };
                (mode, value)
            }
            ("round" | "trunc", [_]) if target.is_none() => {
                return Err(Diagnostic::new(
                    "E0206",
                    name.span,
                    format!("'{0}' makes an integer: write `{0}(I64, x)`", name.text),
                ));
            }
            _ => return Ok(None),
        };
        let checked = self.expr(value, initialized)?;
        let operand = match checked.ty {
            Type::I64 => return Ok(Some((checked.kind, Type::I64))),
            Type::F32 | Type::F64 => checked,
            Type::Fixed(_) => Expr {
                span: checked.span,
                kind: ExprKind::FixedToF64(Box::new(checked)),
                ty: Type::F64,
            },
            _ => {
                return Err(Diagnostic::new(
                    "E0222",
                    value.span,
                    format!(
                        "'{}' to I64 takes a float or fixed-point value, found {}",
                        name.text,
                        self.program.type_name(&checked.ty)
                    ),
                ))
            }
        };
        Ok(Some((ExprKind::ToInt(mode, Box::new(operand)), Type::I64)))
    }

    fn numeric_builtin(
        &mut self,
        name: &Name,
        arguments: &[(Option<Name>, syntax::Expr)],
        initialized: &BTreeSet<usize>,
    ) -> Result<(ExprKind, Type), Diagnostic> {
        match name.text.as_str() {
            "atan2" => {
                let [(_, y), (_, x)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        format!("'atan2' expects 2 arguments, got {}", arguments.len()),
                    ));
                };
                let mut y = self.expr(y, initialized)?;
                let mut x = self.expr(x, initialized)?;
                if matches!(y.ty, Type::F32 | Type::F64) {
                    x = self.coerce(x, &y.ty.clone())?;
                } else if matches!(x.ty, Type::F32 | Type::F64) {
                    y = self.coerce(y, &x.ty.clone())?;
                }
                if !matches!(y.ty, Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        y.span,
                        format!(
                            "'atan2' is not provided by {}",
                            self.program.type_name(&y.ty)
                        ),
                    ));
                }
                self.require(x.span, &y.ty.clone(), &x.ty)?;
                self.uses_host_math = true;
                let ty = y.ty.clone();
                Ok((
                    ExprKind::BinaryMath(BinaryMath::Atan2, Box::new(y), Box::new(x)),
                    ty,
                ))
            }
            "min" | "max" => {
                let reduce = if name.text == "min" {
                    Reduce::Min
                } else {
                    Reduce::Max
                };
                let binary = if name.text == "min" {
                    BinaryMath::Min
                } else {
                    BinaryMath::Max
                };
                match arguments {
                    [(_, value)] => {
                        let value = self.expr(value, initialized)?;
                        let Some(item) =
                            vector_numeric_item(&value.ty)
                                .cloned()
                                .or_else(|| match &value.ty {
                                    Type::Vector(item, _)
                                        if matches!(item.as_ref(), Type::Fixed(_)) =>
                                    {
                                        Some((**item).clone())
                                    }
                                    _ => None,
                                })
                        else {
                            return Err(Diagnostic::new(
                                "E0213",
                                value.span,
                                format!("'{}' of one argument needs a numeric vector", name.text),
                            ));
                        };
                        Ok((ExprKind::Reduce(reduce, Box::new(value)), item))
                    }
                    [(_, left), (_, right)] => {
                        let mut left = self.expr(left, initialized)?;
                        let mut right = self.expr(right, initialized)?;
                        if matches!(left.ty, Type::F32 | Type::F64) {
                            right = self.coerce(right, &left.ty.clone())?;
                        } else if matches!(right.ty, Type::F32 | Type::F64) {
                            left = self.coerce(left, &right.ty.clone())?;
                        } else if matches!(left.ty, Type::Fixed(_))
                            || matches!(right.ty, Type::Fixed(_))
                        {
                            let checked = fixed_binary(Binary::Lt, left, right, name.span)?;
                            let ExprKind::Binary(_, left_expr, right_expr) = checked.kind else {
                                unreachable!("fixed comparison");
                            };
                            left = *left_expr;
                            right = *right_expr;
                        }
                        if !ordered_numeric(&left.ty) {
                            return Err(Diagnostic::new(
                                "E0222",
                                left.span,
                                format!(
                                    "'{}' is not provided by {}",
                                    name.text,
                                    self.program.type_name(&left.ty)
                                ),
                            ));
                        }
                        self.require(right.span, &left.ty.clone(), &right.ty)?;
                        let ty = left.ty.clone();
                        Ok((
                            ExprKind::BinaryMath(binary, Box::new(left), Box::new(right)),
                            ty,
                        ))
                    }
                    _ => Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        format!(
                            "'{}' expects 1 vector or 2 numbers, got {}",
                            name.text,
                            arguments.len()
                        ),
                    )),
                }
            }
            "dot" => {
                let [(_, left), (_, right)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        format!("'dot' expects 2 arguments, got {}", arguments.len()),
                    ));
                };
                let left = self.expr(left, initialized)?;
                let right = self.expr(right, initialized)?;
                let Some(item) = vector_numeric_item(&left.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0222",
                        left.span,
                        format!(
                            "'dot' is not provided by {}",
                            self.program.type_name(&left.ty)
                        ),
                    ));
                };
                self.require(right.span, &left.ty.clone(), &right.ty)?;
                Ok((ExprKind::Dot(Box::new(left), Box::new(right)), item))
            }
            "norm" => {
                let [(_, value)] = arguments else {
                    return Err(Diagnostic::new(
                        "E0206",
                        name.span,
                        format!("'norm' expects 1 argument, got {}", arguments.len()),
                    ));
                };
                let value = self.expr(value, initialized)?;
                let Some(item) = vector_numeric_item(&value.ty).cloned() else {
                    return Err(Diagnostic::new(
                        "E0222",
                        value.span,
                        format!(
                            "'norm' is not provided by {}",
                            self.program.type_name(&value.ty)
                        ),
                    ));
                };
                if !matches!(item, Type::F32 | Type::F64) {
                    return Err(Diagnostic::new(
                        "E0222",
                        value.span,
                        "'norm' needs a floating-point vector",
                    ));
                }
                self.uses_host_math = true;
                Ok((ExprKind::Norm(Box::new(value)), item))
            }
            _ => unreachable!("numeric builtin"),
        }
    }
}

fn join_flows(exits: Vec<BTreeSet<usize>>) -> Flow {
    exits.into_iter().reduce(|mut common, next| {
        common.retain(|slot| next.contains(slot));
        common
    })
}

impl Checker<'_> {
    fn fixed_literal(
        &mut self,
        value: f64,
        format: crate::fixed::Format,
        span: Span,
    ) -> Result<Expr, Diagnostic> {
        let (raw, error) = crate::fixed::from_f64(value, format)
            .map_err(|message| Diagnostic::new("E0222", span, message))?;
        if error != 0.0 {
            self.warnings.push(format!(
                "constant {value} converts to {} with quantization error {error}\n",
                format.name()
            ));
        }
        Ok(Expr {
            kind: ExprKind::Fixed(raw),
            ty: Type::Fixed(format),
            span,
        })
    }
}

fn fixed_literal(value: f64, format: crate::fixed::Format, span: Span) -> Result<Expr, Diagnostic> {
    let (raw, _) = crate::fixed::from_f64(value, format)
        .map_err(|message| Diagnostic::new("E0222", span, message))?;
    Ok(Expr {
        kind: ExprKind::Fixed(raw),
        ty: Type::Fixed(format),
        span,
    })
}

fn rescale_fixed(expr: Expr, format: crate::fixed::Format) -> Result<Expr, Diagnostic> {
    let Type::Fixed(_) = expr.ty else {
        return Err(Diagnostic::new(
            "E0201",
            expr.span,
            format!("expected {}, found a non-fixed value", format.name()),
        ));
    };
    if expr.ty == Type::Fixed(format) {
        return Ok(expr);
    }
    let span = expr.span;
    Ok(Expr {
        kind: ExprKind::Rescale(Box::new(expr)),
        ty: Type::Fixed(format),
        span,
    })
}

fn convert_explicit(expr: Expr, expected: &Type) -> Result<Expr, Diagnostic> {
    if &expr.ty == expected {
        return Ok(expr);
    }
    let span = expr.span;
    match (expected, &expr.ty) {
        (Type::Fixed(format), Type::F64 | Type::F32 | Type::I64) => {
            let value = match &expr.kind {
                ExprKind::I64(value) => *value as f64,
                ExprKind::F32(value) => f64::from(*value),
                ExprKind::F64(value) => *value,
                _ => {
                    return Ok(Expr {
                        kind: ExprKind::ToFixed(Box::new(expr)),
                        ty: Type::Fixed(*format),
                        span,
                    })
                }
            };
            fixed_literal(value, *format, span)
        }
        (Type::Fixed(format), Type::Fixed(_)) => rescale_fixed(expr, *format),
        (Type::F64, Type::Fixed(_)) => Ok(Expr {
            kind: ExprKind::FixedToF64(Box::new(expr)),
            ty: Type::F64,
            span,
        }),
        (Type::F32, Type::Fixed(_)) => {
            let as_f64 = Expr {
                kind: ExprKind::FixedToF64(Box::new(expr)),
                ty: Type::F64,
                span,
            };
            Ok(Expr {
                kind: ExprKind::ToF32(Box::new(as_f64)),
                ty: Type::F32,
                span,
            })
        }
        _ => Err(Diagnostic::new(
            "E0201",
            span,
            "explicit conversion is not supported for these types",
        )),
    }
}

fn fixed_binary(
    op: Binary,
    mut left: Expr,
    mut right: Expr,
    span: Span,
) -> Result<Expr, Diagnostic> {
    if !matches!(left.ty, Type::Fixed(_)) {
        let Type::Fixed(format) = right.ty else {
            unreachable!("fixed binary")
        };
        left = coerce_fixed_operand(left, format)?;
    }
    if !matches!(right.ty, Type::Fixed(_)) {
        let Type::Fixed(format) = left.ty else {
            unreachable!("fixed binary")
        };
        right = coerce_fixed_operand(right, format)?;
    }
    let (Type::Fixed(left_fmt), Type::Fixed(right_fmt)) = (left.ty.clone(), right.ty.clone())
    else {
        return Err(Diagnostic::new(
            "E0201",
            span,
            "fixed-point operators need fixed-point operands",
        ));
    };
    match op {
        Binary::Mul => {
            let (left, right, left_fmt, right_fmt) = align_mul(left, right, left_fmt, right_fmt)?;
            let bits = left_fmt.bits.saturating_add(right_fmt.bits);
            if bits > 64 {
                return Err(Diagnostic::new(
                    "E0222",
                    span,
                    format!(
                        "fixed-point product of {} and {} is wider than 64 bits",
                        left_fmt.name(),
                        right_fmt.name()
                    ),
                ));
            }
            let format = crate::fixed::Format {
                bits,
                frac: left_fmt.frac.saturating_add(right_fmt.frac),
            };
            Ok(Expr {
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                ty: Type::Fixed(format),
                span,
            })
        }
        Binary::Add
        | Binary::Sub
        | Binary::Div
        | Binary::Eq
        | Binary::Ne
        | Binary::Lt
        | Binary::Le
        | Binary::Gt
        | Binary::Ge => {
            let format = common_fixed(left_fmt, right_fmt);
            left = rescale_fixed(left, format)?;
            right = rescale_fixed(right, format)?;
            let ty = if matches!(
                op,
                Binary::Eq | Binary::Ne | Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge
            ) {
                Type::Bool
            } else {
                Type::Fixed(format)
            };
            Ok(Expr {
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                ty,
                span,
            })
        }
        _ => Err(Diagnostic::new(
            "E0201",
            span,
            "this operator is not defined for fixed-point values",
        )),
    }
}

fn coerce_fixed_operand(expr: Expr, format: crate::fixed::Format) -> Result<Expr, Diagnostic> {
    match (&expr.kind, &expr.ty) {
        (ExprKind::I64(value), _) => fixed_literal(*value as f64, format, expr.span),
        (ExprKind::F32(value), _) => fixed_literal(f64::from(*value), format, expr.span),
        (ExprKind::F64(value), _) => fixed_literal(*value, format, expr.span),
        (ExprKind::Unary(Unary::Neg, inner), _) => match inner.kind {
            ExprKind::I64(value) => fixed_literal(-(value as f64), format, expr.span),
            ExprKind::F32(value) => fixed_literal(-f64::from(value), format, expr.span),
            ExprKind::F64(value) => fixed_literal(-value, format, expr.span),
            _ => Err(Diagnostic::new(
                "E0201",
                expr.span,
                "fixed-point operators need fixed-point operands",
            )),
        },
        (_, Type::Fixed(_)) => rescale_fixed(expr, format),
        _ => Err(Diagnostic::new(
            "E0201",
            expr.span,
            "fixed-point operators need fixed-point operands",
        )),
    }
}

fn align_mul(
    left: Expr,
    right: Expr,
    left_fmt: crate::fixed::Format,
    right_fmt: crate::fixed::Format,
) -> Result<(Expr, Expr, crate::fixed::Format, crate::fixed::Format), Diagnostic> {
    if left_fmt.bits.saturating_add(right_fmt.bits) <= 64 {
        return Ok((left, right, left_fmt, right_fmt));
    }
    if left_fmt.bits > right_fmt.bits {
        let left = rescale_fixed(left, right_fmt)?;
        Ok((left, right, right_fmt, right_fmt))
    } else if right_fmt.bits > left_fmt.bits {
        let right = rescale_fixed(right, left_fmt)?;
        Ok((left, right, left_fmt, left_fmt))
    } else {
        Err(Diagnostic::new(
            "E0222",
            left.span,
            format!(
                "fixed-point product of {} and {} is wider than 64 bits",
                left_fmt.name(),
                right_fmt.name()
            ),
        ))
    }
}

fn common_fixed(left: crate::fixed::Format, right: crate::fixed::Format) -> crate::fixed::Format {
    if left.bits >= right.bits {
        left
    } else {
        right
    }
}
