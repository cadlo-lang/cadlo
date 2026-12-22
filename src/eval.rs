use crate::host_runtime::{self, CsvTable};
use crate::ir::{BinaryMath, Expr, ExprKind, Host, Program, Reduce, Stmt, Type};
use crate::syntax::{Binary, Unary};
use std::cell::Cell;
use std::sync::Once;

thread_local! {
    static SILENCE_ASSERT: Cell<bool> = const { Cell::new(false) };
}

fn silence_assert_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if SILENCE_ASSERT.with(Cell::get) && is_assert_panic(info) {
                return;
            }
            previous(info);
        }));
    });
}

fn is_assert_panic(info: &std::panic::PanicHookInfo<'_>) -> bool {
    info.payload()
        .downcast_ref::<&str>()
        .is_some_and(|message| message.starts_with("cadlo assertion failed"))
        || info
            .payload()
            .downcast_ref::<String>()
            .is_some_and(|message| message.starts_with("cadlo assertion failed"))
}

#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    I64(i64),
    F32(f32),
    F64(f64),
    Fixed {
        raw: i64,
        bits: u8,
        frac: u8,
    },
    Duration(i64),
    Instant(i64),
    String(String),
    Csv(CsvTable),
    Record(Vec<Value>),
    Tuple(Vec<Value>),
    Vector(Vec<Value>),
    Matrix {
        rows: usize,
        cols: usize,
        items: Vec<Value>,
    },
    List(Vec<Value>),
    Variant(usize, usize, Vec<Value>),
}

impl Value {
    pub fn integer(&self) -> i64 {
        let Self::I64(value) = self else {
            unreachable!("checked I64")
        };
        *value
    }

    pub fn boolean(&self) -> bool {
        let Self::Bool(value) = self else {
            unreachable!("checked Bool")
        };
        *value
    }

    pub fn number(&self) -> f64 {
        let Self::F64(value) = self else {
            unreachable!("checked F64")
        };
        *value
    }

    fn text(self) -> String {
        let Self::String(value) = self else {
            unreachable!("checked String")
        };
        value
    }

    fn csv(self) -> CsvTable {
        let Self::Csv(value) = self else {
            unreachable!("checked CsvTable")
        };
        value
    }
}

impl Program {
    /// Validate host arguments and evaluate a checked function by index.
    ///
    /// # Panics
    ///
    /// Program traps, such as integer overflow and invalid array indices, panic.
    pub fn evaluate(&self, function: usize, arguments: Vec<Value>) -> Result<Value, String> {
        let signature = self
            .functions
            .get(function)
            .ok_or_else(|| format!("unknown Cadlo function index {function}"))?;
        if signature.parameters.len() != arguments.len() {
            return Err(format!(
                "'{}' expects {} arguments, got {}",
                signature.name,
                signature.parameters.len(),
                arguments.len()
            ));
        }
        for (index, (arg, ty)) in arguments.iter().zip(&signature.parameters).enumerate() {
            if !self.value_matches(arg, ty) {
                return Err(format!(
                    "argument {} to '{}' must match {}",
                    index + 1,
                    signature.name,
                    self.type_name(ty)
                ));
            }
        }
        silence_assert_panics();
        SILENCE_ASSERT.with(|flag| flag.set(true));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.evaluate_checked(function, arguments)
        }));
        SILENCE_ASSERT.with(|flag| flag.set(false));
        match result {
            Ok(value) => Ok(value),
            Err(payload) => {
                if let Some(message) = payload.downcast_ref::<String>() {
                    if message.starts_with("cadlo assertion failed") {
                        return Err(message.clone());
                    }
                }
                if let Some(message) = payload.downcast_ref::<&str>() {
                    if message.starts_with("cadlo assertion failed") {
                        return Err((*message).to_owned());
                    }
                }
                std::panic::resume_unwind(payload)
            }
        }
    }

    /// Build the clock value for one controller tick.
    pub fn clock(&self, tick: i64, elapsed_ticks: i64) -> Result<Value, String> {
        let period = self
            .period()
            .ok_or("controller requires a period declaration, such as `period 1 s`")?;
        if self.clock_record().is_none() {
            return Err("controller clock requires import std.Time".into());
        }
        let now = tick
            .checked_mul(period)
            .ok_or("controller clock overflowed Instant")?;
        Ok(Value::Record(vec![
            Value::I64(tick),
            Value::Instant(now),
            Value::I64(elapsed_ticks),
        ]))
    }

    fn value_matches(&self, value: &Value, ty: &Type) -> bool {
        match (value, ty) {
            (Value::Bool(_), Type::Bool)
            | (Value::I64(_), Type::I64)
            | (Value::F32(_), Type::F32)
            | (Value::F64(_), Type::F64)
            | (Value::Duration(_), Type::Duration)
            | (Value::Instant(_), Type::Instant)
            | (Value::String(_), Type::String)
            | (Value::Csv(_), Type::CsvTable) => true,
            (Value::Fixed { bits, frac, .. }, Type::Fixed(format)) => {
                *bits == format.bits && *frac == format.frac
            }
            (Value::List(items), Type::List(item)) => {
                items.iter().all(|value| self.value_matches(value, item))
            }
            (Value::Vector(items), Type::Vector(item, size)) => {
                items.len() == *size && items.iter().all(|value| self.value_matches(value, item))
            }
            (
                Value::Matrix { rows, cols, items },
                Type::Matrix(item, expected_rows, expected_cols),
            ) => {
                *rows == *expected_rows
                    && *cols == *expected_cols
                    && items.len() == rows * cols
                    && items.iter().all(|value| self.value_matches(value, item))
            }
            (Value::Record(items), Type::Record(record)) => {
                self.values_match(items, self.records[*record].fields.iter().map(|(_, ty)| ty))
            }
            (Value::Tuple(items), Type::Tuple(types)) => self.values_match(items, types.iter()),
            (Value::Variant(id, slot, items), Type::Enum(expected)) => {
                id == expected
                    && self.enums[*expected]
                        .payloads
                        .get(*slot)
                        .is_some_and(|types| self.values_match(items, types.iter()))
            }
            _ => false,
        }
    }

    fn values_match<'a>(
        &self,
        values: &[Value],
        types: impl ExactSizeIterator<Item = &'a Type>,
    ) -> bool {
        values.len() == types.len()
            && values
                .iter()
                .zip(types)
                .all(|(value, ty)| self.value_matches(value, ty))
    }

    fn evaluate_checked(&self, function: usize, arguments: Vec<Value>) -> Value {
        if arguments.is_empty() {
            if let Some(value) = self.calibration_override(function) {
                return value;
            }
        }
        let function = &self.functions[function];
        let mut locals: Vec<_> = arguments.into_iter().map(Some).collect();
        locals.resize(function.locals.len(), None);
        self.evaluate_block(&function.body, &mut locals)
            .expect("checked return")
    }

    fn evaluate_block(&self, statements: &[Stmt], locals: &mut [Option<Value>]) -> Option<Value> {
        for statement in statements {
            match statement {
                Stmt::Assign(slot, value) => {
                    locals[*slot] = Some(self.evaluate_expr(value, locals))
                }
                Stmt::Unpack(slots, value) => {
                    let Value::Tuple(items) = self.evaluate_expr(value, locals) else {
                        unreachable!("checked tuple assignment");
                    };
                    for (&slot, item) in slots.iter().zip(items) {
                        locals[slot] = Some(item);
                    }
                }
                Stmt::Evaluate(value) => {
                    self.evaluate_expr(value, locals);
                }
                Stmt::Assert(value) => {
                    if !self.evaluate_expr(value, locals).boolean() {
                        panic!("cadlo assertion failed");
                    }
                }
                Stmt::For {
                    index,
                    first,
                    last,
                    body,
                } => {
                    let first = self.evaluate_expr(first, locals).integer();
                    let last = self.evaluate_expr(last, locals).integer();
                    for value in first..=last {
                        locals[*index] = Some(Value::I64(value));
                        if let Some(value) = self.evaluate_block(body, locals) {
                            return Some(value);
                        }
                    }
                }
                Stmt::Return(value) => return Some(self.evaluate_expr(value, locals)),
                Stmt::If {
                    branches,
                    otherwise,
                } => {
                    let body = branches
                        .iter()
                        .find(|(condition, _)| self.evaluate_expr(condition, locals).boolean())
                        .map_or(otherwise, |(_, body)| body);
                    if let Some(value) = self.evaluate_block(body, locals) {
                        return Some(value);
                    }
                }
                Stmt::Match { value, arms } => {
                    let Value::Variant(_, variant, payload) = self.evaluate_expr(value, locals)
                    else {
                        unreachable!("checked enum");
                    };
                    let arm = arms
                        .iter()
                        .find(|arm| arm.variant == variant)
                        .expect("exhaustive match");
                    for (&slot, item) in arm.bindings.iter().zip(payload) {
                        locals[slot] = Some(item);
                    }
                    if let Some(value) = self.evaluate_block(&arm.body, locals) {
                        return Some(value);
                    }
                }
            }
        }
        None
    }

    fn evaluate_expr(&self, expr: &Expr, locals: &[Option<Value>]) -> Value {
        match &expr.kind {
            ExprKind::Local(slot) => locals[*slot]
                .as_ref()
                .expect("checked initialization")
                .clone(),
            ExprKind::Bool(value) => Value::Bool(*value),
            ExprKind::I64(value) => Value::I64(*value),
            ExprKind::F32(value) => Value::F32(*value),
            ExprKind::F64(value) => Value::F64(*value),
            ExprKind::Fixed(raw) => {
                let Type::Fixed(format) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                Value::Fixed {
                    raw: *raw,
                    bits: format.bits,
                    frac: format.frac,
                }
            }
            ExprKind::Rescale(value) => {
                let Value::Fixed { raw, bits, frac } = self.evaluate_expr(value, locals) else {
                    unreachable!("checked Fixed rescale")
                };
                let Type::Fixed(to) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                Value::Fixed {
                    raw: crate::fixed::rescale(raw, crate::fixed::Format { bits, frac }, to),
                    bits: to.bits,
                    frac: to.frac,
                }
            }
            ExprKind::ToFixed(value) => {
                let Type::Fixed(format) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                let number = match self.evaluate_expr(value, locals) {
                    Value::I64(value) => value as f64,
                    Value::F32(value) => f64::from(value),
                    Value::F64(value) => value,
                    Value::Fixed { raw, bits, frac } => {
                        crate::fixed::to_f64(raw, crate::fixed::Format { bits, frac })
                    }
                    _ => unreachable!("checked fixed conversion"),
                };
                let (raw, _) = crate::fixed::from_f64(number, format).unwrap_or((
                    if number.is_sign_negative() {
                        format.min_raw()
                    } else {
                        format.max_raw()
                    },
                    0.0,
                ));
                Value::Fixed {
                    raw,
                    bits: format.bits,
                    frac: format.frac,
                }
            }
            ExprKind::FixedToF64(value) => {
                let Value::Fixed { raw, bits, frac } = self.evaluate_expr(value, locals) else {
                    unreachable!("checked Fixed")
                };
                Value::F64(crate::fixed::to_f64(
                    raw,
                    crate::fixed::Format { bits, frac },
                ))
            }
            ExprKind::Duration(value) => Value::Duration(*value),
            ExprKind::Nanoseconds(value) => match self.evaluate_expr(value, locals) {
                Value::Duration(ns) => Value::I64(ns),
                _ => unreachable!("checked Duration"),
            },
            ExprKind::Instant(value) => match self.evaluate_expr(value, locals) {
                Value::I64(ns) => Value::Instant(ns),
                _ => unreachable!("checked I64"),
            },
            ExprKind::String(value) => Value::String(value.clone()),
            ExprKind::Tuple(items) => Value::Tuple(
                items
                    .iter()
                    .map(|item| self.evaluate_expr(item, locals))
                    .collect(),
            ),
            ExprKind::Vector(items) => Value::Vector(
                items
                    .iter()
                    .map(|item| self.evaluate_expr(item, locals))
                    .collect(),
            ),
            ExprKind::Matrix(items) => {
                let Type::Matrix(_, rows, cols) = expr.ty else {
                    unreachable!("checked matrix");
                };
                Value::Matrix {
                    rows,
                    cols,
                    items: items
                        .iter()
                        .map(|item| self.evaluate_expr(item, locals))
                        .collect(),
                }
            }
            ExprKind::Index(base, index) => {
                let base = self.evaluate_expr(base, locals);
                let index = vector_index(self.evaluate_expr(index, locals).integer());
                match base {
                    Value::Vector(items) | Value::List(items) => items
                        .into_iter()
                        .nth(index)
                        .expect("Cadlo vector index out of bounds"),
                    Value::Matrix { cols, items, .. } => {
                        let start = index
                            .checked_mul(cols)
                            .expect("Cadlo matrix index out of bounds");
                        let end = start + cols;
                        Value::Vector(
                            items
                                .get(start..end)
                                .expect("Cadlo matrix index out of bounds")
                                .to_vec(),
                        )
                    }
                    _ => unreachable!("checked collection"),
                }
            }
            ExprKind::SetIndex(base, item, index) => {
                let Value::Vector(mut items) = self.evaluate_expr(base, locals) else {
                    unreachable!("checked vector");
                };
                let item = self.evaluate_expr(item, locals);
                let index = vector_index(self.evaluate_expr(index, locals).integer());
                *items
                    .get_mut(index)
                    .expect("Cadlo vector index out of bounds") = item;
                Value::Vector(items)
            }
            ExprKind::Record(_, fields) => {
                let mut values = vec![Value::Bool(false); fields.len()];
                self.update_values(&mut values, fields, locals);
                Value::Record(values)
            }
            ExprKind::Update(base, fields) => {
                let Value::Record(mut values) = self.evaluate_expr(base, locals) else {
                    unreachable!("checked record");
                };
                self.update_values(&mut values, fields, locals);
                Value::Record(values)
            }
            ExprKind::Variant(id, slot, payload) => Value::Variant(
                *id,
                *slot,
                payload
                    .iter()
                    .map(|value| self.evaluate_expr(value, locals))
                    .collect(),
            ),
            ExprKind::Field(base, index) => {
                let Value::Record(fields) = self.evaluate_expr(base, locals) else {
                    unreachable!("checked record")
                };
                fields.into_iter().nth(*index).expect("checked field")
            }
            ExprKind::Call(function, arguments) => self.evaluate_checked(
                *function,
                arguments
                    .iter()
                    .map(|argument| self.evaluate_expr(argument, locals))
                    .collect(),
            ),
            ExprKind::Math(operation, value) => {
                let value = self.evaluate_expr(value, locals);
                match value {
                    Value::F32(number) => Value::F32(operation.apply32(number)),
                    other => Value::F64(operation.apply(other.number())),
                }
            }
            ExprKind::BinaryMath(operation, left, right) => binary_math(
                *operation,
                self.evaluate_expr(left, locals),
                self.evaluate_expr(right, locals),
            ),
            ExprKind::Reduce(operation, value) => {
                reduce_vector(*operation, self.evaluate_expr(value, locals))
            }
            ExprKind::Dot(left, right) => dot_product(
                self.evaluate_expr(left, locals),
                self.evaluate_expr(right, locals),
            ),
            ExprKind::Norm(value) => vector_norm(self.evaluate_expr(value, locals)),
            ExprKind::ToF64(value) => {
                Value::F64(self.evaluate_expr(value, locals).integer() as f64)
            }
            ExprKind::ToInt(mode, value) => {
                let number = match self.evaluate_expr(value, locals) {
                    Value::F32(number) => f64::from(number),
                    Value::F64(number) => number,
                    _ => unreachable!("checked float to I64 conversion"),
                };
                Value::I64(mode.apply(number))
            }
            ExprKind::ToF32(value) => match self.evaluate_expr(value, locals) {
                Value::I64(number) => Value::F32(number as f32),
                Value::F32(number) => Value::F32(number),
                Value::F64(number) => Value::F32(number as f32),
                _ => unreachable!("checked F32 conversion"),
            },
            ExprKind::Approx {
                left,
                right,
                tolerance,
            } => {
                let left = self.evaluate_expr(left, locals);
                let right = self.evaluate_expr(right, locals);
                let tolerance = self.evaluate_expr(tolerance, locals);
                Value::Bool(approx_within(&left, &right, &tolerance))
            }
            ExprKind::Abs(value) => match self.evaluate_expr(value, locals) {
                Value::I64(number) => Value::I64(number.wrapping_abs()),
                Value::F32(number) => Value::F32(number.abs()),
                Value::F64(number) => Value::F64(number.abs()),
                Value::Fixed { raw, bits, frac } => Value::Fixed {
                    raw: crate::fixed::abs(raw, crate::fixed::Format { bits, frac }),
                    bits,
                    frac,
                },
                _ => unreachable!("checked abs"),
            },
            ExprKind::Length(value) => {
                let (Value::Vector(items) | Value::List(items)) = self.evaluate_expr(value, locals)
                else {
                    unreachable!("checked collection");
                };
                Value::I64(items.len() as i64)
            }
            ExprKind::Host(operation, values) => evaluate_host(
                *operation,
                values.iter().map(|value| self.evaluate_expr(value, locals)),
            ),
            ExprKind::Unary(op, value) => {
                let value = self.evaluate_expr(value, locals);
                match op {
                    Unary::Not => Value::Bool(!value.boolean()),
                    Unary::Neg if matches!(value, Value::I64(_)) => {
                        Value::I64(value.integer().checked_neg().expect("Cadlo I64 overflow"))
                    }
                    Unary::Neg if matches!(value, Value::Duration(_)) => {
                        let Value::Duration(ns) = value else {
                            unreachable!("checked Duration")
                        };
                        Value::Duration(ns.checked_neg().expect("Cadlo Duration overflow"))
                    }
                    Unary::Neg if matches!(value, Value::F32(_)) => {
                        let Value::F32(number) = value else {
                            unreachable!("checked F32")
                        };
                        Value::F32(-number)
                    }
                    Unary::Neg if matches!(value, Value::Fixed { .. }) => {
                        let Value::Fixed { raw, bits, frac } = value else {
                            unreachable!("checked Fixed")
                        };
                        Value::Fixed {
                            raw: crate::fixed::neg(raw, crate::fixed::Format { bits, frac }),
                            bits,
                            frac,
                        }
                    }
                    Unary::Neg => Value::F64(-value.number()),
                }
            }
            ExprKind::If(condition, then, otherwise) => {
                if self.evaluate_expr(condition, locals).boolean() {
                    self.evaluate_expr(then, locals)
                } else {
                    self.evaluate_expr(otherwise, locals)
                }
            }
            ExprKind::Binary(op, left, right) => {
                let left = self.evaluate_expr(left, locals);
                match op {
                    Binary::And => {
                        Value::Bool(left.boolean() && self.evaluate_expr(right, locals).boolean())
                    }
                    Binary::Or => {
                        Value::Bool(left.boolean() || self.evaluate_expr(right, locals).boolean())
                    }
                    op => binary(*op, left, self.evaluate_expr(right, locals)),
                }
            }
        }
    }
    fn update_values(
        &self,
        values: &mut [Value],
        fields: &[(usize, Expr)],
        locals: &[Option<Value>],
    ) {
        for (index, field) in fields {
            values[*index] = self.evaluate_expr(field, locals);
        }
    }
}

fn vector_index(index: i64) -> usize {
    usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1))
        .expect("Cadlo vector index out of bounds")
}

fn binary(op: Binary, left: Value, right: Value) -> Value {
    if matches!(left, Value::Matrix { .. }) || matches!(right, Value::Matrix { .. }) {
        return matrix_binary(op, left, right);
    }
    if matches!(left, Value::Vector(_)) || matches!(right, Value::Vector(_)) {
        return vector_binary(op, left, right);
    }
    if let (Value::Variant(left_id, left, _), Value::Variant(right_id, right, _)) = (&left, &right)
    {
        let equal = (left_id, left) == (right_id, right);
        return match op {
            Binary::Eq => Value::Bool(equal),
            Binary::Ne => Value::Bool(!equal),
            _ => unreachable!("checked enum comparison"),
        };
    }
    if let (Value::String(left), Value::String(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            _ => unreachable!("checked string comparison"),
        };
    }
    if let (Value::Duration(left), Value::Duration(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            Binary::Lt => Value::Bool(left < right),
            Binary::Le => Value::Bool(left <= right),
            Binary::Gt => Value::Bool(left > right),
            Binary::Ge => Value::Bool(left >= right),
            Binary::Add => {
                Value::Duration(left.checked_add(*right).expect("Cadlo Duration overflow"))
            }
            Binary::Sub => {
                Value::Duration(left.checked_sub(*right).expect("Cadlo Duration overflow"))
            }
            _ => unreachable!("checked Duration operation"),
        };
    }
    if let (Value::Instant(left), Value::Instant(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            Binary::Lt => Value::Bool(left < right),
            Binary::Le => Value::Bool(left <= right),
            Binary::Gt => Value::Bool(left > right),
            Binary::Ge => Value::Bool(left >= right),
            Binary::Sub => {
                Value::Duration(left.checked_sub(*right).expect("Cadlo Instant overflow"))
            }
            _ => unreachable!("checked Instant operation"),
        };
    }
    if let (Value::Instant(left), Value::Duration(right)) = (&left, &right) {
        return match op {
            Binary::Add => {
                Value::Instant(left.checked_add(*right).expect("Cadlo Instant overflow"))
            }
            Binary::Sub => {
                Value::Instant(left.checked_sub(*right).expect("Cadlo Instant overflow"))
            }
            _ => unreachable!("checked Instant operation"),
        };
    }
    if let (Value::I64(left), Value::I64(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            Binary::Lt => Value::Bool(left < right),
            Binary::Le => Value::Bool(left <= right),
            Binary::Gt => Value::Bool(left > right),
            Binary::Ge => Value::Bool(left >= right),
            Binary::Add => Value::I64(left.checked_add(*right).expect("Cadlo I64 overflow")),
            Binary::Sub => Value::I64(left.checked_sub(*right).expect("Cadlo I64 overflow")),
            Binary::Mul => Value::I64(left.checked_mul(*right).expect("Cadlo I64 overflow")),
            _ => unreachable!("checked I64 operation"),
        };
    }
    if let (Value::Bool(left), Value::Bool(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            _ => unreachable!("checked Boolean comparison"),
        };
    }
    if let (
        Value::Fixed {
            raw: left,
            bits: left_bits,
            frac: left_frac,
        },
        Value::Fixed {
            raw: right,
            bits: right_bits,
            frac: right_frac,
        },
    ) = (&left, &right)
    {
        let left_fmt = crate::fixed::Format {
            bits: *left_bits,
            frac: *left_frac,
        };
        let right_fmt = crate::fixed::Format {
            bits: *right_bits,
            frac: *right_frac,
        };
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            Binary::Lt => Value::Bool(left < right),
            Binary::Le => Value::Bool(left <= right),
            Binary::Gt => Value::Bool(left > right),
            Binary::Ge => Value::Bool(left >= right),
            Binary::Add => Value::Fixed {
                raw: crate::fixed::add(*left, *right, left_fmt),
                bits: left_fmt.bits,
                frac: left_fmt.frac,
            },
            Binary::Sub => Value::Fixed {
                raw: crate::fixed::sub(*left, *right, left_fmt),
                bits: left_fmt.bits,
                frac: left_fmt.frac,
            },
            Binary::Mul => {
                let (raw, format) = crate::fixed::mul(*left, *right, left_fmt, right_fmt)
                    .expect("checked fixed product");
                Value::Fixed {
                    raw,
                    bits: format.bits,
                    frac: format.frac,
                }
            }
            Binary::Div => Value::Fixed {
                raw: crate::fixed::div(*left, *right, left_fmt),
                bits: left_fmt.bits,
                frac: left_fmt.frac,
            },
            Binary::Or | Binary::And => unreachable!("handled with short-circuit evaluation"),
            Binary::ElMul | Binary::ElDiv => unreachable!("lowered to element operations"),
        };
    }
    if let (Value::F32(left), Value::F32(right)) = (&left, &right) {
        return match op {
            Binary::Eq => Value::Bool(left == right),
            Binary::Ne => Value::Bool(left != right),
            Binary::Lt => Value::Bool(left < right),
            Binary::Le => Value::Bool(left <= right),
            Binary::Gt => Value::Bool(left > right),
            Binary::Ge => Value::Bool(left >= right),
            Binary::Add => Value::F32(left + right),
            Binary::Sub => Value::F32(left - right),
            Binary::Mul => Value::F32(left * right),
            Binary::Div => Value::F32(left / right),
            Binary::Or | Binary::And => unreachable!("handled with short-circuit evaluation"),
            Binary::ElMul | Binary::ElDiv => unreachable!("lowered to element operations"),
        };
    }
    let (left, right) = (left.number(), right.number());
    match op {
        Binary::Eq => Value::Bool(left == right),
        Binary::Ne => Value::Bool(left != right),
        Binary::Lt => Value::Bool(left < right),
        Binary::Le => Value::Bool(left <= right),
        Binary::Gt => Value::Bool(left > right),
        Binary::Ge => Value::Bool(left >= right),
        Binary::Add => Value::F64(left + right),
        Binary::Sub => Value::F64(left - right),
        Binary::Mul => Value::F64(left * right),
        Binary::Div => Value::F64(left / right),
        Binary::Or | Binary::And => unreachable!("handled with short-circuit evaluation"),
        Binary::ElMul | Binary::ElDiv => unreachable!("lowered to element operations"),
    }
}

fn evaluate_host(operation: Host, mut arguments: impl Iterator<Item = Value>) -> Value {
    let mut argument = || arguments.next().expect("checked host argument");
    match operation {
        Host::ReadCsv => {
            let (ok, table, row, message) = host_runtime::read_csv(argument().text());
            Value::Tuple(vec![
                Value::Bool(ok),
                Value::Csv(table),
                Value::I64(row),
                Value::String(message),
            ])
        }
        Host::CsvRows => Value::I64(host_runtime::csv_rows(argument().csv())),
        Host::CsvColumn => Value::I64(host_runtime::csv_column(
            argument().csv(),
            argument().text(),
        )),
        Host::CsvField => Value::String(host_runtime::csv_field(
            argument().csv(),
            argument().integer(),
            argument().integer(),
        )),
        Host::CsvLine => Value::I64(host_runtime::csv_line(
            argument().csv(),
            argument().integer(),
        )),
        Host::ParseNumber => {
            let (ok, value) = host_runtime::parse_number(argument().text());
            Value::Tuple(vec![Value::Bool(ok), Value::F64(value)])
        }
        Host::FormatNumber => Value::String(host_runtime::format_number(argument().number())),
        Host::FormatInteger => Value::String(host_runtime::format_integer(argument().integer())),
        Host::Concat => Value::String(host_runtime::concat(argument().text(), argument().text())),
        Host::PrintLine => Value::Bool(host_runtime::print_line(argument().text())),
        Host::ErrorLine => Value::Bool(host_runtime::error_line(argument().text())),
    }
}

fn matrix_binary(op: Binary, left: Value, right: Value) -> Value {
    match (op, left, right) {
        (
            Binary::Add | Binary::Sub,
            Value::Matrix {
                rows,
                cols,
                items: left,
            },
            Value::Matrix { items: right, .. },
        ) => Value::Matrix {
            rows,
            cols,
            items: left
                .into_iter()
                .zip(right)
                .map(|(left, right)| binary(op, left, right))
                .collect(),
        },
        (
            Binary::Mul,
            Value::Matrix {
                rows,
                cols: inner,
                items: left,
            },
            Value::Matrix {
                cols, items: right, ..
            },
        ) => {
            let mut items = Vec::with_capacity(rows * cols);
            for row in 0..rows {
                for col in 0..cols {
                    let mut total =
                        binary(Binary::Mul, left[row * inner].clone(), right[col].clone());
                    for k in 1..inner {
                        total = binary(
                            Binary::Add,
                            total,
                            binary(
                                Binary::Mul,
                                left[row * inner + k].clone(),
                                right[k * cols + col].clone(),
                            ),
                        );
                    }
                    items.push(total);
                }
            }
            Value::Matrix { rows, cols, items }
        }
        (
            Binary::Mul,
            Value::Matrix {
                rows,
                cols,
                items: matrix,
            },
            Value::Vector(vector),
        ) => {
            let mut items = Vec::with_capacity(rows);
            for row in 0..rows {
                let mut total = binary(Binary::Mul, matrix[row * cols].clone(), vector[0].clone());
                for col in 1..cols {
                    total = binary(
                        Binary::Add,
                        total,
                        binary(
                            Binary::Mul,
                            matrix[row * cols + col].clone(),
                            vector[col].clone(),
                        ),
                    );
                }
                items.push(total);
            }
            Value::Vector(items)
        }
        (Binary::Mul, Value::Matrix { rows, cols, items }, scale) => Value::Matrix {
            rows,
            cols,
            items: items
                .into_iter()
                .map(|item| binary(Binary::Mul, item, scale.clone()))
                .collect(),
        },
        (Binary::Mul, scale, Value::Matrix { rows, cols, items }) => Value::Matrix {
            rows,
            cols,
            items: items
                .into_iter()
                .map(|item| binary(Binary::Mul, scale.clone(), item))
                .collect(),
        },
        (Binary::Div, Value::Matrix { rows, cols, items }, scale) => Value::Matrix {
            rows,
            cols,
            items: items
                .into_iter()
                .map(|item| binary(Binary::Div, item, scale.clone()))
                .collect(),
        },
        _ => unreachable!("checked matrix operation"),
    }
}

fn vector_binary(op: Binary, left: Value, right: Value) -> Value {
    match (op, left, right) {
        (Binary::Add | Binary::Sub, Value::Vector(left), Value::Vector(right)) => Value::Vector(
            left.into_iter()
                .zip(right)
                .map(|(left, right)| binary(op, left, right))
                .collect(),
        ),
        (Binary::Mul, Value::Vector(items), scale) => Value::Vector(
            items
                .into_iter()
                .map(|item| binary(Binary::Mul, item, scale.clone()))
                .collect(),
        ),
        (Binary::Mul, scale, Value::Vector(items)) => Value::Vector(
            items
                .into_iter()
                .map(|item| binary(Binary::Mul, scale.clone(), item))
                .collect(),
        ),
        (Binary::Div, Value::Vector(items), scale) => Value::Vector(
            items
                .into_iter()
                .map(|item| binary(Binary::Div, item, scale.clone()))
                .collect(),
        ),
        _ => unreachable!("checked vector operation"),
    }
}

fn binary_math(operation: BinaryMath, left: Value, right: Value) -> Value {
    match operation {
        BinaryMath::Atan2 => match (left, right) {
            (Value::F32(y), Value::F32(x)) => Value::F32(y.atan2(x)),
            (left, right) => Value::F64(left.number().atan2(right.number())),
        },
        BinaryMath::Min => min_max_value(left, right, true),
        BinaryMath::Max => min_max_value(left, right, false),
    }
}

fn min_max_value(left: Value, right: Value, take_min: bool) -> Value {
    match (left, right) {
        (Value::I64(left), Value::I64(right)) => Value::I64(if take_min {
            left.min(right)
        } else {
            left.max(right)
        }),
        // A NaN operand is returned, never replaced by the other number: Rust's `min` and `max`
        // would turn `max(nan, 0.0)` into 0.0 and hide a bad measurement behind a bound, where
        // `Math.clamp` keeps it. The generated Rust does the same.
        (Value::F32(left), Value::F32(right)) => Value::F32(if left.is_nan() {
            left
        } else if right.is_nan() {
            right
        } else if take_min {
            left.min(right)
        } else {
            left.max(right)
        }),
        (Value::F64(left), Value::F64(right)) => Value::F64(if left.is_nan() {
            left
        } else if right.is_nan() {
            right
        } else if take_min {
            left.min(right)
        } else {
            left.max(right)
        }),
        (
            Value::Fixed {
                raw: left,
                bits,
                frac,
            },
            Value::Fixed { raw: right, .. },
        ) => Value::Fixed {
            raw: if take_min {
                left.min(right)
            } else {
                left.max(right)
            },
            bits,
            frac,
        },
        _ => unreachable!("checked min/max"),
    }
}

fn reduce_vector(operation: Reduce, value: Value) -> Value {
    let Value::Vector(items) = value else {
        unreachable!("checked vector reduction");
    };
    let mut items = items.into_iter();
    let mut current = items.next().expect("checked non-empty vector");
    for item in items {
        current = min_max_value(current, item, matches!(operation, Reduce::Min));
    }
    current
}

fn dot_product(left: Value, right: Value) -> Value {
    let (Value::Vector(left), Value::Vector(right)) = (left, right) else {
        unreachable!("checked dot product");
    };
    let mut items = left.into_iter().zip(right);
    let (first_left, first_right) = items.next().expect("checked non-empty vector");
    let mut total = binary(Binary::Mul, first_left, first_right);
    for (left, right) in items {
        total = binary(Binary::Add, total, binary(Binary::Mul, left, right));
    }
    total
}

fn vector_norm(value: Value) -> Value {
    let Value::Vector(items) = value else {
        unreachable!("checked vector norm");
    };
    match items.first() {
        Some(Value::F32(_)) => {
            let sum = items
                .into_iter()
                .map(|item| match item {
                    Value::F32(number) => number * number,
                    _ => unreachable!("checked F32 vector"),
                })
                .sum::<f32>();
            Value::F32(sum.sqrt())
        }
        Some(Value::F64(_)) => {
            let sum = items
                .into_iter()
                .map(|item| match item {
                    Value::F64(number) => number * number,
                    _ => unreachable!("checked F64 vector"),
                })
                .sum::<f64>();
            Value::F64(sum.sqrt())
        }
        _ => unreachable!("checked floating-point vector"),
    }
}

fn approx_within(left: &Value, right: &Value, tolerance: &Value) -> bool {
    match (left, right, tolerance) {
        (Value::I64(left), Value::I64(right), Value::I64(tolerance)) => {
            left.abs_diff(*right) <= tolerance.unsigned_abs() && *tolerance >= 0
        }
        (Value::F32(left), Value::F32(right), Value::F32(tolerance)) => {
            *tolerance >= 0.0 && (left - right).abs() <= *tolerance
        }
        (Value::F64(left), Value::F64(right), Value::F64(tolerance)) => {
            *tolerance >= 0.0 && (left - right).abs() <= *tolerance
        }
        (
            Value::Fixed {
                raw: left,
                bits,
                frac,
            },
            Value::Fixed { raw: right, .. },
            Value::Fixed { raw: tolerance, .. },
        ) => {
            let format = crate::fixed::Format {
                bits: *bits,
                frac: *frac,
            };
            *tolerance >= 0 && crate::fixed::abs(left.saturating_sub(*right), format) <= *tolerance
        }
        _ => unreachable!("checked approximate equality"),
    }
}
