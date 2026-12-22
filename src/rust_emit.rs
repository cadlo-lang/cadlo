use crate::eval::Value;
use crate::ir::{BinaryMath, Expr, ExprKind, IntRound, Program, Reduce, Stmt, Type};
use crate::syntax::{Binary, Unary};
use std::fmt::Write;

pub fn emit(program: &Program) -> String {
    emit_with(program, false)
}

pub fn emit_function_test(program: &Program, entry: usize) -> String {
    let mut rust = emit_with(program, true).replace("#![no_std]\n", "");
    let function = name(&program.functions[entry].name);
    writeln!(
        rust,
        "
pub fn __cadlo_block_test() -> bool {{
    false
}}

pub fn __cadlo_block_snapshots() -> ::std::vec::Vec<::std::string::String> {{
    ::std::vec::Vec::new()
}}

pub fn __cadlo_test_verdict() -> (
    ::core::option::Option<::core::primitive::i64>,
    ::core::option::Option<::std::string::String>
) {{
    ::std::panic::set_hook(::std::boxed::Box::new(|_| {{}}));
    match ::std::panic::catch_unwind(|| {function}()) {{
        Ok(_) => (::core::option::Option::None, ::core::option::Option::None),
        Err(_) => (
            ::core::option::Option::None,
            ::core::option::Option::Some(::std::string::String::from(\"assertion failed\")),
        ),
    }}
}}
"
    )
    .unwrap();
    rust
}

pub fn emit_block_test(program: &Program, period: i64, duration: i64) -> String {
    let mut rust = emit_with(program, true).replace("#![no_std]\n", "");
    let ticks = duration / period;
    let init = program
        .entrypoint("init")
        .or_else(|| {
            program
                .functions
                .iter()
                .position(|function| function.name == "init" || function.name.ends_with(".init"))
        })
        .map(|index| name(&program.functions[index].name))
        .unwrap_or_else(|| "r#init".into());
    let step = program
        .entrypoint("step")
        .or_else(|| {
            program
                .functions
                .iter()
                .position(|function| function.name == "step" || function.name.ends_with(".step"))
        })
        .map(|index| name(&program.functions[index].name))
        .unwrap_or_else(|| "r#step".into());
    let clock = program
        .clock_record()
        .map(|index| name(&program.records[index].name))
        .unwrap_or_else(|| "Clock".into());
    let input = program
        .records
        .iter()
        .position(|record| record.name == "Input" || record.name.ends_with(".Input"))
        .map(|index| format!("{} {{}}", name(&program.records[index].name)))
        .unwrap_or_else(|| "Input {}".into());
    writeln!(
        rust,
        "
pub fn __cadlo_block_test() -> bool {{
    true
}}

pub fn __cadlo_test_verdict() -> (
    ::core::option::Option<::core::primitive::i64>,
    ::core::option::Option<::std::string::String>
) {{
    (::core::option::Option::None, ::core::option::Option::None)
}}

pub fn __cadlo_block_snapshots() -> ::std::vec::Vec<::std::string::String> {{
    ::std::panic::set_hook(::std::boxed::Box::new(|_| {{}}));
    let mut state = {init}();
    let mut lines = ::std::vec::Vec::new();
    for tick in 0..{ticks} {{
        let clock = {clock} {{
            tick: tick as ::core::primitive::i64,
            now: Instant((tick as ::core::primitive::i64) * {period}_i64),
            elapsed_ticks: 1,
        }};
        let stepped = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{
            {step}(state.clone(), {input}, clock)
        }}));
        match stepped {{
            Ok((next, output)) => {{
                state = next;
                lines.push(__cadlo_snapshot(tick as ::core::primitive::i64, &state, &output));
            }}
            Err(_) => {{
                lines.push(::std::format!(\"INVARIANT {{}}\", tick));
                break;
            }}
        }}
    }}
    lines
}}
"
    )
    .unwrap();
    rust.push_str(&snapshot_fn(program));
    rust
}

fn snapshot_fn(program: &Program) -> String {
    let init = program
        .entrypoint("init")
        .or_else(|| program.function_index("init"));
    let Some(init) = init else {
        return String::new();
    };
    let Type::Record(state) = program.functions[init].result else {
        return String::new();
    };
    let mut fields = Vec::new();
    for path in program.trace_names() {
        let field = path.replace('.', "_");
        if let Some((_, ty)) = program.records[state]
            .fields
            .iter()
            .find(|(name, _)| *name == field)
        {
            let expr = format!("state.r#{field}");
            let rendered = match ty {
                Type::Bool | Type::I64 | Type::Fixed(_) => expr,
                Type::F32 | Type::F64 => format!("::std::format!(\"{{:?}}\", {expr})"),
                Type::Enum(_) => {
                    format!("::std::format!(\"{{:?}}\", {expr}).trim_start_matches(\"r#\")")
                }
                Type::Duration | Type::Instant => format!("{expr}.0"),
                _ => continue,
            };
            fields.push((path.clone(), rendered));
        }
    }
    let state_name = name(&program.records[state].name);
    let output_name = program
        .records
        .iter()
        .position(|record| record.name == "Output" || record.name.ends_with(".Output"))
        .map(|index| name(&program.records[index].name))
        .unwrap_or_else(|| "Output".into());
    let mut body = format!(
        "fn __cadlo_snapshot(tick: i64, state: &{state_name}, output: &{output_name}) -> ::std::string::String {{\n    let _ = output;\n    let mut line = ::std::format!(\"{{}} {{}}\", tick, tick * PERIOD_NS);\n"
    );
    // PERIOD_NS may be missing if emit used the export period; block tests always export.
    for (path, expr) in fields {
        body.push_str(&format!(
            "    line.push_str(&::std::format!(\" {path}={{}}\", {expr}));\n"
        ));
    }
    body.push_str("    line\n}\n");
    body
}

fn emit_with(program: &Program, calibration_overrides: bool) -> String {
    let mut emitter = Emitter {
        program,
        calibration_overrides,
        output: String::from("// Generated by Cadlo.\n"),
    };
    if !program.requires_host() {
        emitter.output.push_str("#![no_std]\n");
    }
    emitter.output.push_str("#![forbid(unsafe_code)]\n");
    if program.uses_host_runtime {
        emitter
            .output
            .push_str("#[allow(dead_code)]\nmod __cadlo_host {\n");
        emitter.output.push_str(include_str!("host_runtime.rs"));
        emitter.output.push_str("}\n");
    }
    if program_uses_time(program) {
        emitter.output.push_str(
            "\n#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]\n\
             pub struct Duration(pub ::core::primitive::i64);\n\
             \n#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]\n\
             pub struct Instant(pub ::core::primitive::i64);\n",
        );
    }
    if let Some(period) = program.period() {
        writeln!(
            emitter.output,
            "\npub const PERIOD_NS: ::core::primitive::i64 = {period};"
        )
        .unwrap();
    }
    if program_uses_fixed(program) {
        emitter.output.push_str(FIXED_HELPERS);
    }
    if program.clock_record().is_some() {
        emitter.output.push_str("pub type Clock = ");
        emitter.output.push_str(&name(
            &program.records()[program.clock_record().unwrap()].name,
        ));
        emitter.output.push_str(";\n");
    }
    for item in &program.enums {
        emitter.allow_namespaced_type(&item.name);
        writeln!(
            emitter.output,
            "\n#[derive({})]\npub enum {} {{",
            if item.payloads.iter().all(Vec::is_empty) {
                "Clone, Copy, Debug, PartialEq, Eq"
            } else {
                "Clone, Debug"
            },
            name(&item.name)
        )
        .unwrap();
        for (variant, payload) in item.variants.iter().zip(&item.payloads) {
            let payload = if payload.is_empty() {
                String::new()
            } else {
                format!(
                    "({})",
                    payload
                        .iter()
                        .map(|ty| emitter.ty(ty))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            writeln!(emitter.output, "    {}{payload},", name(variant)).unwrap();
        }
        emitter.output.push_str("}\n");
    }
    for (index, record) in program.records.iter().enumerate() {
        emitter.allow_namespaced_type(&record.name);
        writeln!(
            emitter.output,
            "\n#[derive({})]\npub struct {} {{",
            if program.is_copy(&Type::Record(index)) {
                "Clone, Copy, Debug, PartialEq"
            } else {
                "Clone, Debug"
            },
            name(&record.name)
        )
        .unwrap();
        for (field, ty) in &record.fields {
            writeln!(
                emitter.output,
                "    pub {}: {},",
                name(field),
                emitter.ty(ty)
            )
            .unwrap();
        }
        emitter.output.push_str("}\n");
    }
    for (index, function) in program.functions.iter().enumerate() {
        if internal_name(&function.name) {
            emitter
                .output
                .push_str("\n#[allow(non_snake_case, dead_code)]");
        }
        let visibility = if program.entrypoint(&function.name) == Some(index) {
            "pub "
        } else {
            ""
        };
        let parameters = function
            .parameters
            .iter()
            .enumerate()
            .map(|(slot, ty)| format!("mut local_{slot}: {}", emitter.ty(ty)))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            emitter.output,
            "\n#[allow(unused_mut)]\n{visibility}fn {}({parameters}) -> {} {{",
            name(&function.name),
            emitter.ty(&function.result)
        )
        .unwrap();
        for (slot, ty) in function
            .locals
            .iter()
            .enumerate()
            .skip(function.parameters.len())
        {
            writeln!(
                emitter.output,
                "    let mut local_{slot}: {};",
                emitter.ty(ty)
            )
            .unwrap();
        }
        if emitter.calibration_overrides {
            if let Some((cal_fn, value)) = program.calibration_emit_value() {
                if cal_fn == index {
                    writeln!(emitter.output, "    {}", emitter.calibration_return(&value)).unwrap();
                    emitter.output.push_str("}\n");
                    continue;
                }
            }
        }
        emitter.block(&function.body, 1);
        emitter.output.push_str("}\n");
    }
    for (alias, &index) in &program.entrypoints {
        let function = &program.functions[index];
        if *alias == function.name {
            continue;
        }
        let parameters = function
            .parameters
            .iter()
            .enumerate()
            .map(|(slot, ty)| format!("local_{slot}: {}", emitter.ty(ty)))
            .collect::<Vec<_>>()
            .join(", ");
        let arguments = (0..function.parameters.len())
            .map(|slot| format!("local_{slot}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            emitter.output,
            "\npub fn {}({parameters}) -> {} {{\n    {}({arguments})\n}}",
            name(alias),
            emitter.ty(&function.result),
            name(&function.name),
        )
        .unwrap();
    }
    emitter.output
}

struct Emitter<'a> {
    program: &'a Program,
    calibration_overrides: bool,
    output: String,
}

impl Emitter<'_> {
    fn calibration_return(&self, value: &Value) -> String {
        let (function, _) = self.program.calibration_emit_value().unwrap();
        format!(
            "return {};",
            self.rust_value(value, &self.program.functions[function].result)
        )
    }

    fn rust_value(&self, value: &Value, ty: &Type) -> String {
        match (value, ty) {
            (Value::Bool(value), Type::Bool) => {
                if *value {
                    "true".into()
                } else {
                    "false".into()
                }
            }
            (Value::I64(value), Type::I64) => format!("{value}_i64"),
            (Value::F32(value), Type::F32) => format!("{value:?}_f32"),
            (Value::F64(value), Type::F64) => format!("{value:?}_f64"),
            (Value::Fixed { raw, .. }, Type::Fixed(format)) => {
                format!("{raw} as {}", format.rust_ty())
            }
            (Value::Record(fields), Type::Record(index)) => {
                let record = &self.program.records[*index];
                let body = record
                    .fields
                    .iter()
                    .zip(fields)
                    .map(|((field, ty), value)| {
                        format!("{}: {}", name(field), self.rust_value(value, ty))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{} {{ {body} }}", name(&record.name))
            }
            _ => unreachable!("checked calibration value"),
        }
    }

    fn allow_namespaced_type(&mut self, name: &str) {
        if internal_name(name) {
            self.output.push_str("\n#[allow(non_camel_case_types)]");
        }
    }

    fn ty(&self, ty: &Type) -> String {
        match ty {
            Type::Bool => "::core::primitive::bool".into(),
            Type::I64 => "::core::primitive::i64".into(),
            Type::F32 => "::core::primitive::f32".into(),
            Type::F64 => "::core::primitive::f64".into(),
            Type::Fixed(format) => format.rust_ty().into(),
            Type::Duration => "Duration".into(),
            Type::Instant => "Instant".into(),
            Type::String => "::std::string::String".into(),
            Type::CsvTable => "__cadlo_host::CsvTable".into(),
            Type::Record(index) => name(&self.program.records[*index].name),
            Type::Enum(index) => name(&self.program.enums[*index].name),
            Type::Vector(item, length) => format!("[{}; {length}]", self.ty(item)),
            Type::Matrix(item, rows, cols) => format!("[[{}; {cols}]; {rows}]", self.ty(item)),
            Type::List(item) => format!("::std::vec::Vec<{}>", self.ty(item)),
            Type::Tuple(items) => tuple(items.iter().map(|item| self.ty(item)).collect()),
        }
    }

    fn block(&mut self, body: &[Stmt], indent: usize) {
        let spaces = "    ".repeat(indent);
        for statement in body {
            match statement {
                Stmt::Assign(slot, expr) => {
                    self.source_comment(&spaces, expr);
                    writeln!(self.output, "{spaces}local_{slot} = {};", self.expr(expr)).unwrap();
                }
                Stmt::Unpack(slots, expr) => {
                    self.source_comment(&spaces, expr);
                    let slots = slots.iter().map(|slot| format!("local_{slot}")).collect();
                    writeln!(
                        self.output,
                        "{spaces}{} = {};",
                        tuple(slots),
                        self.expr(expr)
                    )
                    .unwrap();
                }
                Stmt::Evaluate(expr) => {
                    self.source_comment(&spaces, expr);
                    writeln!(self.output, "{spaces}let _ = {};", self.expr(expr)).unwrap();
                }
                Stmt::Assert(expr) => {
                    self.source_comment(&spaces, expr);
                    writeln!(
                        self.output,
                        "{spaces}if !({}) {{ panic!(\"cadlo assertion failed\"); }}",
                        self.expr(expr)
                    )
                    .unwrap();
                }
                Stmt::For {
                    index,
                    first,
                    last,
                    body,
                } => {
                    self.source_comment(&spaces, first);
                    writeln!(
                        self.output,
                        "{spaces}for __cadlo_index in ({})..=({}) {{",
                        self.expr(first),
                        self.expr(last)
                    )
                    .unwrap();
                    writeln!(self.output, "{spaces}    local_{index} = __cadlo_index;").unwrap();
                    self.block(body, indent + 1);
                    writeln!(self.output, "{spaces}}}").unwrap();
                }
                Stmt::Return(expr) => {
                    self.source_comment(&spaces, expr);
                    writeln!(self.output, "{spaces}return {};", self.expr(expr)).unwrap();
                }
                Stmt::If {
                    branches,
                    otherwise,
                } => {
                    for (index, (condition, block)) in branches.iter().enumerate() {
                        self.source_comment(&spaces, condition);
                        let keyword = if index == 0 { "if" } else { "else if" };
                        writeln!(self.output, "{spaces}{keyword} {} {{", self.expr(condition))
                            .unwrap();
                        self.block(block, indent + 1);
                        writeln!(self.output, "{spaces}}}").unwrap();
                    }
                    if !otherwise.is_empty() {
                        writeln!(self.output, "{spaces}else {{").unwrap();
                        self.block(otherwise, indent + 1);
                        writeln!(self.output, "{spaces}}}").unwrap();
                    }
                }
                Stmt::Match { value, arms } => {
                    let Type::Enum(id) = value.ty else {
                        unreachable!("checked enum");
                    };
                    self.source_comment(&spaces, value);
                    writeln!(self.output, "{spaces}match {} {{", self.operand(value)).unwrap();
                    for arm in arms {
                        let variant = self.variant(id, arm.variant);
                        let bindings = arm
                            .bindings
                            .iter()
                            .map(|slot| format!("__cadlo_payload_{slot}"))
                            .collect::<Vec<_>>();
                        let pattern = if bindings.is_empty() {
                            variant
                        } else {
                            format!("{variant}({})", bindings.join(", "))
                        };
                        writeln!(self.output, "{spaces}    {pattern} => {{").unwrap();
                        for (slot, binding) in arm.bindings.iter().zip(bindings) {
                            writeln!(self.output, "{spaces}        local_{slot} = {binding};")
                                .unwrap();
                        }
                        self.block(&arm.body, indent + 2);
                        writeln!(self.output, "{spaces}    }}").unwrap();
                    }
                    writeln!(self.output, "{spaces}}}").unwrap();
                }
            }
        }
    }

    fn source_comment(&mut self, spaces: &str, expr: &Expr) {
        writeln!(
            self.output,
            "{spaces}// Cadlo bytes {}..{}",
            expr.span.start, expr.span.end
        )
        .unwrap();
    }

    fn expr(&self, expr: &Expr) -> String {
        match &expr.kind {
            ExprKind::Local(slot) if self.program.is_copy(&expr.ty) => format!("local_{slot}"),
            ExprKind::Local(slot) => format!("local_{slot}.clone()"),
            ExprKind::Bool(value) => value.to_string(),
            ExprKind::I64(i64::MIN) => "::core::primitive::i64::MIN".into(),
            ExprKind::I64(value) => format!("{value}_i64"),
            ExprKind::F32(value) => format!("{value:?}_f32"),
            ExprKind::F64(value) => format!("{value:?}_f64"),
            ExprKind::Fixed(raw) => {
                let Type::Fixed(format) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                format!("{raw} as {}", format.rust_ty())
            }
            ExprKind::Rescale(value) => {
                let Type::Fixed(from) = value.ty else {
                    unreachable!("checked Fixed rescale")
                };
                let Type::Fixed(to) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                format!(
                    "__cadlo_fixed_rescale({} as i64, {}, {}, {}, {}) as {}",
                    self.expr(value),
                    from.bits,
                    from.frac,
                    to.bits,
                    to.frac,
                    to.rust_ty()
                )
            }
            ExprKind::ToFixed(value) => {
                let Type::Fixed(to) = expr.ty else {
                    unreachable!("checked Fixed")
                };
                format!(
                    "__cadlo_to_fixed({} as f64, {}, {}) as {}",
                    self.expr(value),
                    to.bits,
                    to.frac,
                    to.rust_ty()
                )
            }
            ExprKind::FixedToF64(value) => {
                let Type::Fixed(from) = value.ty else {
                    unreachable!("checked Fixed")
                };
                format!(
                    "({} as f64) / {}.0_f64",
                    self.expr(value),
                    1u64 << from.frac
                )
            }
            ExprKind::Duration(value) => format!("Duration({value}_i64)"),
            ExprKind::Nanoseconds(value) => format!("{}.0", self.operand(value)),
            ExprKind::Instant(value) => format!("Instant({})", self.operand(value)),
            ExprKind::String(value) => format!("::std::string::String::from({value:?})"),
            ExprKind::Tuple(items) => tuple(items.iter().map(|item| self.expr(item)).collect()),
            ExprKind::Vector(items) => {
                let values = items.iter().map(|item| self.expr(item)).collect::<Vec<_>>().join(", ");
                format!("[{values}]")
            }
            ExprKind::Matrix(items) => {
                let Type::Matrix(_, rows, cols) = expr.ty else {
                    unreachable!("checked matrix");
                };
                let mut rendered_rows = Vec::new();
                for row in 0..rows {
                    let values = items[row * cols..(row + 1) * cols]
                        .iter()
                        .map(|item| self.expr(item))
                        .collect::<Vec<_>>()
                        .join(", ");
                    rendered_rows.push(format!("[{values}]"));
                }
                format!("[{}]", rendered_rows.join(", "))
            }
            ExprKind::Index(base, index) => {
                if matches!(base.ty, Type::Matrix(_, _, _)) {
                    format!(
                        "*{}.get({}).expect(\"Cadlo matrix index out of bounds\")",
                        self.borrowable(base),
                        vector_index(&self.expr(index))
                    )
                } else {
                    let item = format!("{}.get({}).expect(\"Cadlo vector index out of bounds\")",
                        self.borrowable(base), vector_index(&self.expr(index)));
                    if self.program.is_copy(&expr.ty) { format!("*{item}") } else { format!("{item}.clone()") }
                }
            }
            ExprKind::SetIndex(base, value, index) => format!(
                "{{ let mut __cadlo_vec = {}; let __cadlo_value = {}; *__cadlo_vec.get_mut({}).expect(\"Cadlo vector index out of bounds\") = __cadlo_value; __cadlo_vec }}",
                self.expr(base), self.expr(value), vector_index(&self.expr(index))),
            ExprKind::Record(index, values) => {
                let record = &self.program.records[*index];
                let fields = self.fields(*index, values).join(", ");
                format!("{} {{ {fields} }}", name(&record.name))
            }
            ExprKind::Update(base, values) => {
                let Type::Record(index) = base.ty else { unreachable!("checked record"); };
                let mut fields = self.fields(index, values);
                fields.push("..__cadlo_base".into());
                format!("{{ let __cadlo_base = {}; {} {{ {} }} }}", self.expr(base),
                    name(&self.program.records[index].name), fields.join(", "))
            }
            ExprKind::Variant(id, slot, payload) => {
                let variant = self.variant(*id, *slot);
                if payload.is_empty() {
                    variant
                } else {
                    format!("{variant}({})", payload.iter().map(|expr| self.expr(expr)).collect::<Vec<_>>().join(", "))
                }
            }
            ExprKind::Field(base, index) => {
                let Type::Record(record) = base.ty else {
                    unreachable!("checked record")
                };
                format!(
                    "{}.{}",
                    self.operand(base),
                    name(&self.program.records[record].fields[*index].0)
                )
            }
            ExprKind::Call(index, arguments) => {
                let arguments = arguments
                    .iter()
                    .map(|value| self.expr(value))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{}({arguments})",
                    name(&self.program.functions[*index].name)
                )
            }
            ExprKind::Math(operation, value) => {
                let primitive = if value.ty == Type::F32 { "f32" } else { "f64" };
                format!(
                    "::core::primitive::{primitive}::{}({})",
                    operation.name(),
                    self.expr(value)
                )
            }
            ExprKind::BinaryMath(operation, left, right) => {
                emit_binary_math(*operation, left, &self.expr(left), &self.expr(right))
            }
            ExprKind::Reduce(operation, value) => {
                emit_reduce(*operation, value, &self.expr(value))
            }
            ExprKind::Dot(left, right) => emit_dot(left, &self.expr(left), &self.expr(right)),
            ExprKind::Norm(value) => emit_norm(value, &self.expr(value)),
            ExprKind::ToF64(value) => format!("{} as ::core::primitive::f64", self.operand(value)),
            ExprKind::ToInt(mode, value) => to_int_source(*mode, &self.operand(value)),
            ExprKind::ToF32(value) => format!("{} as ::core::primitive::f32", self.operand(value)),
            ExprKind::Approx {
                left,
                right,
                tolerance,
            } => match left.ty {
                Type::I64 => format!(
                    "({} - {}).checked_abs().expect(\"Cadlo I64 overflow\") <= {}",
                    self.operand(left),
                    self.expr(right),
                    self.expr(tolerance)
                ),
                Type::F32 => format!(
                    "::core::primitive::f32::abs({} - {}) <= {}",
                    self.expr(left),
                    self.expr(right),
                    self.expr(tolerance)
                ),
                Type::Fixed(format) => format!(
                    "__cadlo_fixed_abs(({} - {}) as {}, {}) as {} <= {}",
                    self.operand(left),
                    self.expr(right),
                    format.rust_ty(),
                    format.bits,
                    format.rust_ty(),
                    self.expr(tolerance)
                ),
                _ => format!(
                    "::core::primitive::f64::abs({} - {}) <= {}",
                    self.expr(left),
                    self.expr(right),
                    self.expr(tolerance)
                ),
            },
            ExprKind::Abs(value) => match value.ty {
                Type::I64 => format!(
                    "{}.checked_abs().expect(\"Cadlo I64 overflow\")",
                    self.operand(value)
                ),
                Type::F32 => format!("::core::primitive::f32::abs({})", self.expr(value)),
                Type::Fixed(format) => format!(
                    "__cadlo_fixed_abs({}, {}) as {}",
                    self.expr(value),
                    format.bits,
                    format.rust_ty()
                ),
                _ => format!("::core::primitive::f64::abs({})", self.expr(value)),
            },
            ExprKind::Length(value) => format!("{}.len() as i64", self.borrowable(value)),
            ExprKind::Host(operation, values) => format!("__cadlo_host::{}({})", operation.name(), values.iter().map(|value| self.expr(value)).collect::<Vec<_>>().join(", ")),
            ExprKind::Unary(Unary::Neg, value) if value.ty == Type::I64 => {
                format!(
                    "{}.checked_neg().expect(\"Cadlo I64 overflow\")",
                    self.operand(value)
                )
            }
            ExprKind::Unary(Unary::Neg, value) if matches!(value.ty, Type::Fixed(_)) => {
                let Type::Fixed(format) = value.ty else {
                    unreachable!("checked Fixed")
                };
                format!(
                    "__cadlo_fixed_neg({}, {}) as {}",
                    self.expr(value),
                    format.bits,
                    format.rust_ty()
                )
            }
            ExprKind::Unary(Unary::Neg, value) if value.ty == Type::Duration => {
                format!(
                    "Duration({}.0.checked_neg().expect(\"Cadlo Duration overflow\"))",
                    self.operand(value)
                )
            }
            ExprKind::Unary(op, value) => {
                let text = match op {
                    Unary::Not => "!",
                    Unary::Neg => "-",
                };
                format!("{text}{}", self.operand(value))
            }
            ExprKind::If(condition, then, otherwise) => format!(
                "if {} {{ {} }} else {{ {} }}",
                self.expr(condition),
                self.expr(then),
                self.expr(otherwise)
            ),
            ExprKind::Binary(op, left, right) => {
                if matches!(left.ty, Type::Matrix(_, _, _))
                    || matches!(right.ty, Type::Matrix(_, _, _))
                {
                    return emit_matrix_binary(*op, left, right, &self.expr(left), &self.expr(right));
                }
                if matches!(left.ty, Type::Vector(_, _)) || matches!(right.ty, Type::Vector(_, _)) {
                    return emit_vector_binary(*op, left, right, &self.expr(left), &self.expr(right));
                }
                if matches!(left.ty, Type::Duration | Type::Instant) {
                    return time_binary(
                        *op,
                        &left.ty,
                        &right.ty,
                        &self.operand(left),
                        &self.expr(right),
                    );
                }
                if let Type::Fixed(format) = left.ty {
                    return fixed_binary(*op, format, &self.operand(left), &self.expr(right), &expr.ty);
                }
                if left.ty == Type::I64 {
                    let method = match op {
                        Binary::Add => Some("checked_add"),
                        Binary::Sub => Some("checked_sub"),
                        Binary::Mul => Some("checked_mul"),
                        _ => None,
                    };
                    if let Some(method) = method {
                        return format!(
                            "{}.{method}({}).expect(\"Cadlo I64 overflow\")",
                            self.operand(left),
                            self.expr(right)
                        );
                    }
                }
                let text = match op {
                    Binary::Or => "||",
                    Binary::And => "&&",
                    Binary::Eq => "==",
                    Binary::Ne => "!=",
                    Binary::Lt => "<",
                    Binary::Le => "<=",
                    Binary::Gt => ">",
                    Binary::Ge => ">=",
                    Binary::Add => "+",
                    Binary::Sub => "-",
                    Binary::Mul => "*",
                    Binary::Div => "/",
                    Binary::ElMul | Binary::ElDiv => {
                        unreachable!("lowered to element operations")
                    }
                };
                format!("{} {text} {}", self.operand(left), self.operand(right))
            }
        }
    }

    fn fields(&self, index: usize, values: &[(usize, Expr)]) -> Vec<String> {
        values
            .iter()
            .map(|(slot, value)| {
                format!(
                    "{}: {}",
                    name(&self.program.records[index].fields[*slot].0),
                    self.expr(value)
                )
            })
            .collect()
    }

    fn variant(&self, id: usize, slot: usize) -> String {
        let item = &self.program.enums[id];
        format!("{}::{}", name(&item.name), name(&item.variants[slot]))
    }

    fn operand(&self, expr: &Expr) -> String {
        let text = self.expr(expr);
        match expr.kind {
            ExprKind::Unary(..)
            | ExprKind::Binary(..)
            | ExprKind::If(..)
            | ExprKind::Record(..)
            | ExprKind::ToF64(..)
            | ExprKind::ToInt(..)
            | ExprKind::ToF32(..)
            | ExprKind::Abs(..)
            | ExprKind::BinaryMath(..)
            | ExprKind::Reduce(..)
            | ExprKind::Dot(..)
            | ExprKind::Norm(..)
            | ExprKind::Approx { .. }
            | ExprKind::Length(..)
            | ExprKind::Index(..)
            | ExprKind::Rescale(..)
            | ExprKind::ToFixed(..)
            | ExprKind::FixedToF64(..)
            | ExprKind::Fixed(..) => {
                format!("({text})")
            }
            _ => text,
        }
    }

    fn borrowable(&self, expr: &Expr) -> String {
        match expr.kind {
            ExprKind::Local(slot) => format!("local_{slot}"),
            _ => self.operand(expr),
        }
    }
}

fn emit_binary_math(
    operation: BinaryMath,
    left: &Expr,
    left_text: &str,
    right_text: &str,
) -> String {
    match operation {
        BinaryMath::Atan2 => {
            let primitive = if left.ty == Type::F32 { "f32" } else { "f64" };
            format!("::core::primitive::{primitive}::atan2({left_text}, {right_text})")
        }
        BinaryMath::Min | BinaryMath::Max => {
            let method = operation.name();
            match left.ty {
                Type::I64 => format!("::core::primitive::i64::{method}({left_text}, {right_text})"),
                Type::F32 => nan_propagating("f32", method, left_text, right_text),
                Type::Fixed(format) => format!(
                    "({{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; if __cadlo_left {cmp} __cadlo_right {{ __cadlo_left }} else {{ __cadlo_right }} }}) as {}",
                    format.rust_ty(),
                    cmp = if matches!(operation, BinaryMath::Min) {
                        "<="
                    } else {
                        ">="
                    }
                ),
                _ => nan_propagating("f64", method, left_text, right_text),
            }
        }
    }
}

/// `min` or `max` of two floats that returns a NaN operand instead of the other number, as the
/// interpreter does.
fn nan_propagating(primitive: &str, method: &str, left: &str, right: &str) -> String {
    format!(
        "({{ let __cadlo_left: {primitive} = {left}; let __cadlo_right: {primitive} = {right}; if __cadlo_left.is_nan() {{ __cadlo_left }} else if __cadlo_right.is_nan() {{ __cadlo_right }} else {{ __cadlo_left.{method}(__cadlo_right) }} }})"
    )
}

fn emit_reduce(operation: Reduce, value: &Expr, value_text: &str) -> String {
    let Type::Vector(item, length) = &value.ty else {
        unreachable!("checked vector reduction");
    };
    let method = operation.name();
    let mut body =
        format!("{{ let __cadlo_vec = {value_text}; let mut __cadlo_acc = __cadlo_vec[0];");
    for index in 1..*length {
        match item.as_ref() {
            Type::I64 => body.push_str(&format!(
                " __cadlo_acc = ::core::primitive::i64::{method}(__cadlo_acc, __cadlo_vec[{index}]);"
            )),
            Type::F32 => body.push_str(&format!(
                " __cadlo_acc = {};",
                nan_propagating("f32", method, "__cadlo_acc", &format!("__cadlo_vec[{index}]"))
            )),
            Type::Fixed(_) => {
                let cmp = if matches!(operation, Reduce::Min) { "<=" } else { ">=" };
                body.push_str(&format!(
                    " if !(__cadlo_acc {cmp} __cadlo_vec[{index}]) {{ __cadlo_acc = __cadlo_vec[{index}]; }}"
                ));
            }
            _ => body.push_str(&format!(
                " __cadlo_acc = {};",
                nan_propagating("f64", method, "__cadlo_acc", &format!("__cadlo_vec[{index}]"))
            )),
        }
    }
    body.push_str(" __cadlo_acc }");
    body
}

fn emit_dot(left: &Expr, left_text: &str, right_text: &str) -> String {
    let Type::Vector(item, length) = &left.ty else {
        unreachable!("checked dot product");
    };
    let mut terms = Vec::new();
    for index in 0..*length {
        let product = match item.as_ref() {
            Type::I64 => format!(
                "__cadlo_left[{index}].checked_mul(__cadlo_right[{index}]).expect(\"Cadlo I64 overflow\")"
            ),
            _ => format!("__cadlo_left[{index}] * __cadlo_right[{index}]"),
        };
        terms.push(product);
    }
    let sum = if matches!(item.as_ref(), Type::I64) {
        terms.into_iter().reduce(|left, right| {
            format!("({left}).checked_add({right}).expect(\"Cadlo I64 overflow\")")
        })
    } else {
        terms
            .into_iter()
            .reduce(|left, right| format!("({left}) + ({right})"))
    }
    .expect("checked non-empty vector");
    format!("{{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; {sum} }}")
}

fn emit_norm(value: &Expr, value_text: &str) -> String {
    let Type::Vector(item, length) = &value.ty else {
        unreachable!("checked vector norm");
    };
    let primitive = if matches!(item.as_ref(), Type::F32) {
        "f32"
    } else {
        "f64"
    };
    let mut terms = Vec::new();
    for index in 0..*length {
        terms.push(format!("__cadlo_vec[{index}] * __cadlo_vec[{index}]"));
    }
    let sum = terms
        .into_iter()
        .reduce(|left, right| format!("({left}) + ({right})"))
        .expect("checked non-empty vector");
    format!("{{ let __cadlo_vec = {value_text}; ::core::primitive::{primitive}::sqrt({sum}) }}")
}

fn emit_vector_binary(
    op: Binary,
    left: &Expr,
    right: &Expr,
    left_text: &str,
    right_text: &str,
) -> String {
    let (vector, vector_text, scale_text, vector_on_left) = if matches!(left.ty, Type::Vector(_, _))
    {
        (left, left_text, right_text, true)
    } else {
        (right, right_text, left_text, false)
    };
    let Type::Vector(item, length) = &vector.ty else {
        unreachable!("checked vector operation");
    };
    let mut elements = Vec::new();
    for index in 0..*length {
        let element = match op {
            Binary::Add | Binary::Sub if matches!(item.as_ref(), Type::I64) => {
                let method = if matches!(op, Binary::Add) {
                    "checked_add"
                } else {
                    "checked_sub"
                };
                format!(
                    "__cadlo_left[{index}].{method}(__cadlo_right[{index}]).expect(\"Cadlo I64 overflow\")"
                )
            }
            Binary::Add => format!("__cadlo_left[{index}] + __cadlo_right[{index}]"),
            Binary::Sub => format!("__cadlo_left[{index}] - __cadlo_right[{index}]"),
            Binary::Mul if matches!(item.as_ref(), Type::I64) => {
                if vector_on_left {
                    format!(
                        "__cadlo_vec[{index}].checked_mul(__cadlo_scale).expect(\"Cadlo I64 overflow\")"
                    )
                } else {
                    format!(
                        "__cadlo_scale.checked_mul(__cadlo_vec[{index}]).expect(\"Cadlo I64 overflow\")"
                    )
                }
            }
            Binary::Mul => format!("__cadlo_vec[{index}] * __cadlo_scale"),
            Binary::Div if matches!(item.as_ref(), Type::I64) => format!(
                "__cadlo_vec[{index}].checked_div(__cadlo_scale).expect(\"Cadlo I64 division error\")"
            ),
            Binary::Div => format!("__cadlo_vec[{index}] / __cadlo_scale"),
            _ => unreachable!("checked vector operator"),
        };
        elements.push(element);
    }
    match op {
        Binary::Add | Binary::Sub => format!(
            "{{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; [{}] }}",
            elements.join(", ")
        ),
        _ => format!(
            "{{ let __cadlo_vec = {vector_text}; let __cadlo_scale = {scale_text}; [{}] }}",
            elements.join(", ")
        ),
    }
}

fn emit_matrix_binary(
    op: Binary,
    left: &Expr,
    right: &Expr,
    left_text: &str,
    right_text: &str,
) -> String {
    match op {
        Binary::Add | Binary::Sub => {
            let Type::Matrix(item, rows, cols) = &left.ty else {
                unreachable!("checked matrix addition");
            };
            let mut rendered_rows = Vec::new();
            for row in 0..*rows {
                let mut elements = Vec::new();
                for col in 0..*cols {
                    let element = if matches!(item.as_ref(), Type::I64) {
                        let method = if matches!(op, Binary::Add) {
                            "checked_add"
                        } else {
                            "checked_sub"
                        };
                        format!(
                            "__cadlo_left[{row}][{col}].{method}(__cadlo_right[{row}][{col}]).expect(\"Cadlo I64 overflow\")"
                        )
                    } else if matches!(op, Binary::Add) {
                        format!("__cadlo_left[{row}][{col}] + __cadlo_right[{row}][{col}]")
                    } else {
                        format!("__cadlo_left[{row}][{col}] - __cadlo_right[{row}][{col}]")
                    };
                    elements.push(element);
                }
                rendered_rows.push(format!("[{}]", elements.join(", ")));
            }
            format!(
                "{{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; [{}] }}",
                rendered_rows.join(", ")
            )
        }
        Binary::Mul
            if matches!(left.ty, Type::Matrix(_, _, _))
                && matches!(right.ty, Type::Matrix(_, _, _)) =>
        {
            let Type::Matrix(item, rows, inner) = &left.ty else {
                unreachable!("checked matrix product");
            };
            let Type::Matrix(_, _, cols) = &right.ty else {
                unreachable!("checked matrix product");
            };
            let mut rendered_rows = Vec::new();
            for row in 0..*rows {
                let mut elements = Vec::new();
                for col in 0..*cols {
                    elements.push(matrix_dot(
                        item,
                        *inner,
                        &format!("__cadlo_left[{row}]"),
                        &|k| format!("__cadlo_right[{k}][{col}]"),
                    ));
                }
                rendered_rows.push(format!("[{}]", elements.join(", ")));
            }
            format!(
                "{{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; [{}] }}",
                rendered_rows.join(", ")
            )
        }
        Binary::Mul
            if matches!(left.ty, Type::Matrix(_, _, _))
                && matches!(right.ty, Type::Vector(_, _)) =>
        {
            let Type::Matrix(item, rows, cols) = &left.ty else {
                unreachable!("checked matrix-vector product");
            };
            let mut elements = Vec::new();
            for row in 0..*rows {
                elements.push(matrix_dot(
                    item,
                    *cols,
                    &format!("__cadlo_left[{row}]"),
                    &|k| format!("__cadlo_right[{k}]"),
                ));
            }
            format!(
                "{{ let __cadlo_left = {left_text}; let __cadlo_right = {right_text}; [{}] }}",
                elements.join(", ")
            )
        }
        Binary::Mul | Binary::Div => {
            let (matrix, matrix_text, scale_text, matrix_on_left) =
                if matches!(left.ty, Type::Matrix(_, _, _)) {
                    (left, left_text, right_text, true)
                } else {
                    (right, right_text, left_text, false)
                };
            let Type::Matrix(item, rows, cols) = &matrix.ty else {
                unreachable!("checked matrix scaling");
            };
            let mut rendered_rows = Vec::new();
            for row in 0..*rows {
                let mut elements = Vec::new();
                for col in 0..*cols {
                    let element = match op {
                        Binary::Mul if matches!(item.as_ref(), Type::I64) => {
                            if matrix_on_left {
                                format!(
                                    "__cadlo_mat[{row}][{col}].checked_mul(__cadlo_scale).expect(\"Cadlo I64 overflow\")"
                                )
                            } else {
                                format!(
                                    "__cadlo_scale.checked_mul(__cadlo_mat[{row}][{col}]).expect(\"Cadlo I64 overflow\")"
                                )
                            }
                        }
                        Binary::Mul => format!("__cadlo_mat[{row}][{col}] * __cadlo_scale"),
                        Binary::Div => format!("__cadlo_mat[{row}][{col}] / __cadlo_scale"),
                        _ => unreachable!("checked matrix operator"),
                    };
                    elements.push(element);
                }
                rendered_rows.push(format!("[{}]", elements.join(", ")));
            }
            format!(
                "{{ let __cadlo_mat = {matrix_text}; let __cadlo_scale = {scale_text}; [{}] }}",
                rendered_rows.join(", ")
            )
        }
        _ => unreachable!("checked matrix operator"),
    }
}

fn matrix_dot(item: &Type, length: usize, row: &str, right: &dyn Fn(usize) -> String) -> String {
    let mut terms = Vec::new();
    for index in 0..length {
        let product = match item {
            Type::I64 => format!(
                "{row}[{index}].checked_mul({}).expect(\"Cadlo I64 overflow\")",
                right(index)
            ),
            _ => format!("{row}[{index}] * {}", right(index)),
        };
        terms.push(product);
    }
    terms
        .into_iter()
        .reduce(|left, right| {
            if matches!(item, Type::I64) {
                format!("({left}).checked_add({right}).expect(\"Cadlo I64 overflow\")")
            } else {
                format!("({left}) + ({right})")
            }
        })
        .expect("checked non-empty matrix row")
}

fn vector_index(index: &str) -> String {
    format!("<usize as ::core::convert::TryFrom<i64>>::try_from({index}).ok().and_then(|index| index.checked_sub(1)).expect(\"Cadlo vector index out of bounds\")")
}

fn program_uses_fixed(program: &Program) -> bool {
    program.functions().iter().any(|function| {
        function
            .parameters
            .iter()
            .chain(function.locals.iter())
            .chain(std::iter::once(&function.result))
            .any(|ty| type_has_fixed(program, ty))
    }) || program.records().iter().any(|record| {
        record
            .fields
            .iter()
            .any(|(_, ty)| type_has_fixed(program, ty))
    })
}

fn type_has_fixed(program: &Program, ty: &Type) -> bool {
    match ty {
        Type::Fixed(_) => true,
        Type::Tuple(items) => items.iter().any(|item| type_has_fixed(program, item)),
        Type::Vector(item, _) | Type::Matrix(item, _, _) | Type::List(item) => {
            type_has_fixed(program, item)
        }
        Type::Record(index) => program.records()[*index]
            .fields
            .iter()
            .any(|(_, field)| type_has_fixed(program, field)),
        Type::Enum(index) => program.enums[*index]
            .payloads
            .iter()
            .flatten()
            .any(|payload| type_has_fixed(program, payload)),
        _ => false,
    }
}

fn fixed_binary(
    op: Binary,
    format: crate::fixed::Format,
    left: &str,
    right: &str,
    result: &Type,
) -> String {
    match op {
        Binary::Eq => format!("{left} == {right}"),
        Binary::Ne => format!("{left} != {right}"),
        Binary::Lt => format!("{left} < {right}"),
        Binary::Le => format!("{left} <= {right}"),
        Binary::Gt => format!("{left} > {right}"),
        Binary::Ge => format!("{left} >= {right}"),
        Binary::Add => format!(
            "__cadlo_fixed_add({left} as i64, {right} as i64, {}) as {}",
            format.bits,
            format.rust_ty()
        ),
        Binary::Sub => format!(
            "__cadlo_fixed_sub({left} as i64, {right} as i64, {}) as {}",
            format.bits,
            format.rust_ty()
        ),
        Binary::Mul => {
            let Type::Fixed(product) = result else {
                unreachable!("checked fixed product")
            };
            format!(
                "__cadlo_fixed_mul({left} as i64, {right} as i64, {}) as {}",
                product.bits,
                product.rust_ty()
            )
        }
        Binary::Div => format!(
            "__cadlo_fixed_div({left} as i64, {right} as i64, {}, {}) as {}",
            format.bits,
            format.frac,
            format.rust_ty()
        ),
        _ => format!("{left} {right}"),
    }
}

/// The Rust for `IntRound::apply`, inline so a program needs no helper and no libm.
fn to_int_source(mode: IntRound, value: &str) -> String {
    let finish = match mode {
        IntRound::Exact => {
            "if t as f64 != v { panic!(\"Cadlo float to I64 conversion is not exact\") } t"
        }
        IntRound::Trunc => "t",
        IntRound::Floor => "if (t as f64) > v { t - 1 } else { t }",
        IntRound::Round => {
            "let f = if (t as f64) > v { t - 1 } else { t }; \
             let above = v - f as f64; \
             if above > 0.5 || (above == 0.5 && f % 2 != 0) { f + 1 } else { f }"
        }
    };
    format!(
        "(|v: f64| -> i64 {{ \
         if !(v >= -9223372036854775808.0 && v < 9223372036854775808.0) {{ \
         panic!(\"Cadlo float to I64 conversion out of range\") }} \
         let t = v as i64; {finish} }})({value} as f64)"
    )
}

const FIXED_HELPERS: &str = r#"
#[allow(dead_code)]
fn __cadlo_fixed_min(bits: u32) -> i64 {
    if bits == 64 { i64::MIN } else { -(1i64 << (bits - 1)) }
}
#[allow(dead_code)]
fn __cadlo_fixed_max(bits: u32) -> i64 {
    if bits == 64 { i64::MAX } else { (1i64 << (bits - 1)) - 1 }
}
#[allow(dead_code)]
fn __cadlo_fixed_sat(raw: i64, bits: u32) -> i64 {
    raw.clamp(__cadlo_fixed_min(bits), __cadlo_fixed_max(bits))
}
#[allow(dead_code)]
fn __cadlo_fixed_add(left: i64, right: i64, bits: u32) -> i64 {
    __cadlo_fixed_sat(left.saturating_add(right), bits)
}
#[allow(dead_code)]
fn __cadlo_fixed_sub(left: i64, right: i64, bits: u32) -> i64 {
    __cadlo_fixed_sat(left.saturating_sub(right), bits)
}
#[allow(dead_code)]
fn __cadlo_fixed_neg(value: i64, bits: u32) -> i64 {
    __cadlo_fixed_sat(value.saturating_neg(), bits)
}
#[allow(dead_code)]
fn __cadlo_fixed_abs(value: i64, bits: u32) -> i64 {
    if value == __cadlo_fixed_min(bits) { __cadlo_fixed_max(bits) } else { value.abs() }
}
#[allow(dead_code)]
fn __cadlo_fixed_mul(left: i64, right: i64, bits: u32) -> i64 {
    __cadlo_fixed_sat(left.saturating_mul(right), bits)
}
#[allow(dead_code)]
fn __cadlo_fixed_div(left: i64, right: i64, bits: u32, frac: u32) -> i64 {
    if right == 0 {
        return if left.is_negative() { __cadlo_fixed_min(bits) } else { __cadlo_fixed_max(bits) };
    }
    let scaled = (left as i128) << frac;
    let denom = right as i128;
    let raw = if denom < 0 {
        let numer = -scaled;
        let denom = -denom;
        if numer >= 0 { (numer + denom / 2) / denom } else { -(((-numer) + denom / 2) / denom) }
    } else if scaled >= 0 {
        (scaled + denom / 2) / denom
    } else {
        -(((-scaled) + denom / 2) / denom)
    };
    __cadlo_fixed_sat(raw as i64, bits)
}
#[allow(dead_code)]
fn __cadlo_fixed_rescale(raw: i64, from_bits: u32, from_frac: u32, to_bits: u32, to_frac: u32) -> i64 {
    let _ = from_bits;
    let shifted = if to_frac >= from_frac {
        let shift = to_frac - from_frac;
        match raw.checked_shl(shift) {
            Some(value) if shift < 63 || raw == 0 => value,
            _ if raw.is_negative() => __cadlo_fixed_min(to_bits),
            _ => __cadlo_fixed_max(to_bits),
        }
    } else {
        let shift = from_frac - to_frac;
        if shift == 0 {
            raw
        } else {
            let half = 1i64 << (shift - 1);
            if raw >= 0 { (raw + half) >> shift } else { -(((-raw) + half) >> shift) }
        }
    };
    __cadlo_fixed_sat(shifted, to_bits)
}
#[allow(dead_code)]
fn __cadlo_to_fixed(value: f64, bits: u32, frac: u32) -> i64 {
    let scaled = value * ((1u64 << frac) as f64);
    let raw = if scaled >= 0.0 { (scaled + 0.5) as i64 } else { (scaled - 0.5) as i64 };
    __cadlo_fixed_sat(raw, bits)
}
"#;

fn program_uses_time(program: &Program) -> bool {
    program.period().is_some()
        || program.records().iter().any(|record| {
            record
                .fields
                .iter()
                .any(|(_, ty)| matches!(ty, Type::Duration | Type::Instant))
        })
        || program.functions().iter().any(|function| {
            function
                .parameters
                .iter()
                .chain(std::iter::once(&function.result))
                .any(|ty| matches!(ty, Type::Duration | Type::Instant))
        })
}

fn time_binary(op: Binary, left_ty: &Type, right_ty: &Type, left: &str, right: &str) -> String {
    let compare = match op {
        Binary::Eq => Some("=="),
        Binary::Ne => Some("!="),
        Binary::Lt => Some("<"),
        Binary::Le => Some("<="),
        Binary::Gt => Some(">"),
        Binary::Ge => Some(">="),
        _ => None,
    };
    if let Some(compare) = compare {
        return format!("{left} {compare} {right}");
    }
    let method = match op {
        Binary::Add => "checked_add",
        Binary::Sub => "checked_sub",
        _ => unreachable!("checked time operation"),
    };
    let result = match (left_ty, right_ty, op) {
        (Type::Instant, Type::Instant, Binary::Sub) => "Duration",
        (Type::Instant, _, _) => "Instant",
        _ => "Duration",
    };
    format!("{result}({left}.0.{method}({right}.0).expect(\"Cadlo time overflow\"))")
}

fn tuple(items: Vec<String>) -> String {
    let comma = if items.len() == 1 { "," } else { "" };
    format!("({}{comma})", items.join(", "))
}

fn name(ident: &str) -> String {
    if let Some((file, local)) = ident.split_once(':') {
        let (module, member) = local.split_once('.').unwrap_or(("", local));
        return format!("__cadlo_import_{file}_{}_{module}_{member}", module.len());
    }
    if let Some((module, member)) = ident.split_once('.') {
        // The module length keeps different underscore placements distinct.
        return format!("__cadlo_module_{}_{module}_{member}", module.len());
    }
    if matches!(ident, "self" | "Self" | "super" | "crate" | "_")
        || ident.starts_with("__cadlo_")
        || ident.starts_with("local_")
    {
        format!("__cadlo_{ident}")
    } else {
        format!("r#{ident}")
    }
}

fn internal_name(name: &str) -> bool {
    name.contains(['.', ':'])
}
