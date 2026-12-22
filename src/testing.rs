use crate::eval::Value;
use crate::ir::{Program, Type};
use crate::project::Project;
use crate::syntax::{
    self, AssertForm, Binary, Block, ExportBlock, Expr, ExprKind, Function, Name, Span, Stmt, Test,
    TestItem, TypeRef, Unary,
};
use std::collections::BTreeMap;
use std::path::Path;

/// One recorded tick of a block test.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub tick: i64,
    pub time_ns: i64,
    pub signals: BTreeMap<String, Recorded>,
}

/// A signal value captured for assertion reports.
#[derive(Clone, Debug)]
pub enum Recorded {
    Bool(bool),
    I64(i64),
    F32(f32),
    F64(f64),
    Duration(i64),
    Instant(i64),
    Enum(String),
    Other(String),
}

impl Recorded {
    pub fn display(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::I64(value) => value.to_string(),
            Self::F32(value) => format!("{value}"),
            Self::F64(value) => format_f64(*value),
            Self::Duration(value) => format!("{value} ns"),
            Self::Instant(value) => format!("{value} ns"),
            Self::Enum(value) | Self::Other(value) => value.clone(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::I64(value) => Some(*value as f64),
            Self::F32(value) => Some(f64::from(*value)),
            Self::F64(value) => Some(*value),
            Self::Duration(value) | Self::Instant(value) => Some(*value as f64),
            Self::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
}

/// Outcome of one Cadlo `test` declaration.
#[derive(Clone, Debug)]
pub struct TestOutcome {
    pub name: String,
    pub failure: Option<TestFailure>,
    pub trace: Vec<Snapshot>,
}

#[derive(Clone, Debug)]
pub struct TestFailure {
    pub assertion: String,
    pub tick: Option<i64>,
    pub time_ns: Option<i64>,
    pub signals: Vec<(String, String)>,
    pub closest: Option<String>,
    pub message: String,
}

/// The selected tick and failure message returned by a Cadlo test.
pub type TestVerdict = (Option<i64>, Option<String>);

impl Program {
    /// Evaluate the checked Cadlo test in the interpreter.
    pub fn evaluate_test(&self) -> Result<TestVerdict, String> {
        Err("expected a `test` declaration".into())
    }

    /// Emit the checked program and an adapter that returns its test verdict.
    pub fn emit_test_rust(&self) -> Result<String, String> {
        Err("expected a `test` declaration".into())
    }
}

/// Type-check every `test` in the source and its local imports.
pub fn check_file(path: &Path) -> Result<(), String> {
    let tests = collect_tests(path)?;
    for test in &tests {
        check_one(path, test)?;
    }
    Ok(())
}

/// Run every `test` in the source and its local imports.
pub fn run_file(path: &Path, calibration: &[(String, String)]) -> Result<Vec<TestOutcome>, String> {
    let tests = collect_tests(path)?;
    if tests.is_empty() {
        return Err(format!("{}: no `test` declarations found", path.display()));
    }
    let mut outcomes = Vec::new();
    for test in tests {
        outcomes.push(run_one(path, &test, calibration)?);
    }
    Ok(outcomes)
}

pub fn collect_tests(path: &Path) -> Result<Vec<LocatedTest>, String> {
    let project = Project::load(path)?;
    Ok(project_tests(&project))
}

fn project_tests(project: &Project) -> Vec<LocatedTest> {
    let mut tests = Vec::new();
    for source in &project.sources {
        if source.is_bundled {
            continue;
        }
        for test in &source.ast.root.tests {
            tests.push(LocatedTest {
                file: source.label.clone(),
                test: test.clone(),
            });
        }
        for module in &source.ast.modules {
            for test in &module.scope.tests {
                tests.push(LocatedTest {
                    file: source.label.clone(),
                    test: test.clone(),
                });
            }
        }
    }
    tests
}

/// Draw the checked composition used by a named block test.
pub fn diagram_test(path: &Path, text: Option<&str>, name: &str) -> Result<crate::Diagram, String> {
    let mut project = Project::load_with_text(path, text)?;
    let mut tests = project_tests(&project)
        .into_iter()
        .filter(|located| located.test.name == name);
    let located = tests
        .next()
        .ok_or_else(|| format!("unknown test '{name}'"))?;
    if tests.next().is_some() {
        return Err(format!("more than one test is named '{name}'"));
    }
    let TestKind::Block { period, .. } = test_kind(&located.test)? else {
        return Err(format!("test '{name}' does not wire blocks"));
    };
    let root = inject_block_test(&mut project, &located.test, period)?;
    crate::generics::specialize(&mut project).map_err(|error| project.render(error))?;
    let tree = crate::blocks::check_tree(&mut project, Some(&root))
        .map_err(|error| project.render(error))?;
    crate::diagram::build_named(&project, &tree, &path.display().to_string(), Some(name))
}

#[derive(Clone, Debug)]
pub struct LocatedTest {
    pub file: String,
    pub test: Test,
}

fn check_one(path: &Path, located: &LocatedTest) -> Result<(), String> {
    let kind = test_kind(&located.test).map_err(|error| format!("{}: {error}", located.file))?;
    match kind {
        TestKind::Function => {
            let mut project = Project::load(path)?;
            inject_function_test(&mut project, &located.test)?;
            drop_ambiguous_root_exports(&mut project);
            crate::generics::specialize(&mut project).map_err(|error| project.render(error))?;
            crate::ir::check(&mut project, false, None).map_err(|error| project.render(error))?;
            Ok(())
        }
        TestKind::Block { period, .. } => {
            let mut project = Project::load(path)?;
            let name = inject_block_test(&mut project, &located.test, period)?;
            crate::ir::check(&mut project, false, Some(&name))
                .map_err(|error| project.render(error))?;
            Ok(())
        }
    }
}

fn run_one(
    path: &Path,
    located: &LocatedTest,
    calibration: &[(String, String)],
) -> Result<TestOutcome, String> {
    match test_kind(&located.test).map_err(|error| format!("{}: {error}", located.file))? {
        TestKind::Function => run_function_test(path, located, calibration),
        TestKind::Block { period, duration } => {
            run_block_test(path, located, period, duration, calibration)
        }
    }
}

enum TestKind {
    Function,
    Block { period: i64, duration: i64 },
}

fn test_kind(test: &Test) -> Result<TestKind, String> {
    let mut blockish = false;
    let mut run = None;
    for item in &test.items {
        match item {
            TestItem::Instance(_) | TestItem::Connect(_) | TestItem::Run { .. } => blockish = true,
            TestItem::Assert(assertion) if !matches!(assertion.form, AssertForm::Once) => {
                blockish = true
            }
            _ => {}
        }
        if let TestItem::Run {
            period, duration, ..
        } = item
        {
            if run.is_some() {
                return Err(format!("test \"{}\" declares run once", test.name));
            }
            run = Some((period, duration));
        }
    }
    if blockish {
        let Some((period, duration)) = run else {
            return Err(format!(
                "test \"{}\" needs `run every <period> for <duration>`",
                test.name
            ));
        };
        let period = duration_ns(period)?;
        let duration = duration_ns(duration)?;
        if period <= 0 || duration <= 0 || duration % period != 0 {
            return Err(format!(
                "test \"{}\": run times must be positive and the duration a whole number of periods",
                test.name
            ));
        }
        Ok(TestKind::Block { period, duration })
    } else {
        if test.items.iter().any(|item| {
            matches!(
                item,
                TestItem::Instance(_) | TestItem::Connect(_) | TestItem::Run { .. }
            )
        }) {
            return Err(format!(
                "test \"{}\" mixes function statements with a block run",
                test.name
            ));
        }
        Ok(TestKind::Function)
    }
}

/// A function test can call the `init` and `step` that the file's one exported block lowers to. When
/// the file exports several blocks there is no one of them to lower: checking the test with those
/// exports in place would ask for a block to serve (and would ignore `--block`, which selects the
/// block for `check` and `host`, not for a test), so the test is checked without them.
fn drop_ambiguous_root_exports(project: &mut Project) {
    let source = &mut project.sources[0].ast;
    let count = source.root.exports.len()
        + source
            .modules
            .iter()
            .map(|module| module.scope.exports.len())
            .sum::<usize>();
    if count > 1 {
        source.root.exports.clear();
        for module in &mut source.modules {
            module.scope.exports.clear();
        }
    }
}

fn inject_function_test(project: &mut Project, test: &Test) -> Result<(), String> {
    let mut body = Vec::new();
    for item in &test.items {
        match item {
            TestItem::Statement(statement) => body.push(statement.clone()),
            TestItem::Assert(assertion) if matches!(assertion.form, AssertForm::Once) => {
                body.push(Stmt::Assert(assertion.predicate.clone()));
            }
            TestItem::Assert(_) => {
                return Err(format!(
                    "test \"{}\": a function test uses `assert p`, not a run form",
                    test.name
                ))
            }
            _ => {
                return Err(format!(
                    "test \"{}\": a function test cannot declare blocks, connect or run",
                    test.name
                ))
            }
        }
    }
    body.push(Stmt::Return(Expr {
        kind: ExprKind::Bool(true),
        span: test.span,
    }));
    project.sources[0].ast.root.functions.push(Function {
        name: ident("cadlo_function_test", test.span),
        exported: true,
        type_params: Vec::new(),
        parameters: Vec::new(),
        result: TypeRef::Named(ident("Bool", test.span)),
        body,
    });
    Ok(())
}

fn inject_block_test(project: &mut Project, test: &Test, period: i64) -> Result<String, String> {
    let name = "__CadloTest".to_string();
    let mut block = Block {
        name: ident(&name, test.span),
        type_params: Vec::new(),
        types: Vec::new(),
        params: Vec::new(),
        calibrations: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        vars: Vec::new(),
        instances: Vec::new(),
        connections: Vec::new(),
        init: None,
        step: None,
        states: Vec::new(),
        any_transitions: Vec::new(),
        span: test.span,
    };
    for item in &test.items {
        match item {
            TestItem::Instance(instance) => block.instances.push(instance.clone()),
            TestItem::Connect(connect) => block.connections.push(connect.clone()),
            TestItem::Statement(_) => {
                return Err(format!(
                    "test \"{}\": a block test wires blocks, runs, and asserts",
                    test.name
                ))
            }
            _ => {}
        }
    }
    if block.instances.is_empty() {
        return Err(format!(
            "test \"{}\": a block test instantiates the block under test",
            test.name
        ));
    }
    project.sources[0].ast.root.blocks.push(block);
    let period_span = test
        .items
        .iter()
        .find_map(|item| match item {
            TestItem::Run { period, .. } => Some(period.span),
            _ => None,
        })
        .unwrap_or(test.span);
    project.sources[0].ast.root.exports.push(ExportBlock {
        name: ident(&name, test.span),
        ty: ident(&name, test.span),
        type_args: Vec::new(),
        arguments: Vec::new(),
        period: Expr {
            kind: ExprKind::Duration(period),
            span: period_span,
        },
        span: test.span,
    });
    Ok(name)
}

fn run_function_test(
    path: &Path,
    located: &LocatedTest,
    calibration: &[(String, String)],
) -> Result<TestOutcome, String> {
    let mut project = Project::load(path)?;
    inject_function_test(&mut project, &located.test)?;
    drop_ambiguous_root_exports(&mut project);
    let mut program =
        crate::ir::check(&mut project, false, None).map_err(|error| project.render(error))?;
    if !calibration.is_empty() {
        program.attach_calibration();
        program.set_calibration(calibration)?;
    }
    let entry = program
        .function_index("cadlo_function_test")
        .or_else(|| {
            program
                .functions()
                .iter()
                .position(|function| function.name.ends_with("cadlo_function_test"))
        })
        .ok_or("function test was not checked")?;
    match program.evaluate(entry, vec![]) {
        Ok(_) => Ok(TestOutcome {
            name: located.test.name.clone(),
            failure: None,
            trace: Vec::new(),
        }),
        Err(error) => Ok(TestOutcome {
            name: located.test.name.clone(),
            failure: Some(TestFailure {
                assertion: first_assert_text(&located.test),
                tick: None,
                time_ns: None,
                signals: Vec::new(),
                closest: None,
                message: error,
            }),
            trace: Vec::new(),
        }),
    }
}

fn run_block_test(
    path: &Path,
    located: &LocatedTest,
    period: i64,
    duration: i64,
    calibration: &[(String, String)],
) -> Result<TestOutcome, String> {
    let mut project = Project::load(path)?;
    let bench = inject_block_test(&mut project, &located.test, period)?;
    let mut program = crate::ir::check(&mut project, false, Some(&bench))
        .map_err(|error| project.render(error))?;
    program.attach_calibration();
    if !calibration.is_empty() {
        program.set_calibration(calibration)?;
    }
    let snapshots = match record_interpreter(&program, period, duration) {
        Ok(snapshots) => snapshots,
        Err(failure) => {
            return Ok(TestOutcome {
                name: located.test.name.clone(),
                failure: Some(*failure),
                trace: Vec::new(),
            })
        }
    };
    let failure = judge(&located.test, &snapshots, period)?;
    Ok(TestOutcome {
        name: located.test.name.clone(),
        failure,
        trace: snapshots,
    })
}

pub fn record_interpreter(
    program: &Program,
    period: i64,
    duration: i64,
) -> Result<Vec<Snapshot>, Box<TestFailure>> {
    let init = program
        .entrypoint("init")
        .or_else(|| program.function_index("init"))
        .ok_or_else(|| Box::new(invariant_failure("block test needs init", None, None)))?;
    let step = program
        .entrypoint("step")
        .or_else(|| program.function_index("step"))
        .ok_or_else(|| Box::new(invariant_failure("block test needs step", None, None)))?;
    let mut state = program
        .evaluate(init, vec![])
        .map_err(|error| Box::new(invariant_failure(&error, Some(0), Some(0))))?;
    let ticks = duration / period;
    let mut snapshots = Vec::new();
    for tick in 0..ticks {
        let time_ns = tick * period;
        let input = empty_input(program, step)?;
        let mut arguments = vec![state, input];
        if program.functions()[step].parameters.len() == 3 {
            arguments.push(
                program.clock(tick, 1).map_err(|error| {
                    Box::new(invariant_failure(&error, Some(tick), Some(time_ns)))
                })?,
            );
        }
        let result = program
            .evaluate(step, arguments)
            .map_err(|error| Box::new(invariant_failure(&error, Some(tick), Some(time_ns))))?;
        let Value::Tuple(items) = result else {
            return Err(Box::new(invariant_failure(
                "step must return (State, Output)",
                Some(tick),
                Some(time_ns),
            )));
        };
        state = items[0].clone();
        snapshots.push(snapshot_state(program, tick, time_ns, &state, items.get(1)));
    }
    Ok(snapshots)
}

fn empty_input(program: &Program, step: usize) -> Result<Value, Box<TestFailure>> {
    let Type::Record(index) = program.functions()[step].parameters[1] else {
        return Err(Box::new(invariant_failure(
            "step input must be a record",
            None,
            None,
        )));
    };
    let fields = program.records()[index]
        .fields
        .iter()
        .map(|(_, ty)| zero_value(ty))
        .collect();
    Ok(Value::Record(fields))
}

fn snapshot_state(
    program: &Program,
    tick: i64,
    time_ns: i64,
    state: &Value,
    output: Option<&Value>,
) -> Snapshot {
    let mut signals = BTreeMap::new();
    if let Some(init) = program
        .entrypoint("init")
        .or_else(|| program.function_index("init"))
    {
        if let (Type::Record(index), Value::Record(fields)) =
            (&program.functions()[init].result, state)
        {
            let record = &program.records()[*index];
            for path in program.trace_names() {
                let field = path.replace('.', "_");
                if let Some(((_, ty), value)) = record
                    .fields
                    .iter()
                    .zip(fields)
                    .find(|((name, _), _)| *name == field)
                {
                    signals.insert(path.clone(), recorded(program, ty, value));
                }
            }
        }
    }
    let _ = output;
    Snapshot {
        tick,
        time_ns,
        signals,
    }
}

fn recorded(program: &Program, ty: &Type, value: &Value) -> Recorded {
    match (ty, value) {
        (_, Value::Bool(value)) => Recorded::Bool(*value),
        (_, Value::I64(value)) => Recorded::I64(*value),
        (_, Value::F32(value)) => Recorded::F32(*value),
        (_, Value::F64(value)) => Recorded::F64(*value),
        (_, Value::Duration(value)) => Recorded::Duration(*value),
        (_, Value::Instant(value)) => Recorded::Instant(*value),
        (Type::Enum(index), Value::Variant(_, variant, _)) => {
            Recorded::Enum(program.enums()[*index].variants[*variant].clone())
        }
        (_, value) => Recorded::Other(format!("{value:?}")),
    }
}

fn judge(test: &Test, snapshots: &[Snapshot], period: i64) -> Result<Option<TestFailure>, String> {
    for item in &test.items {
        let TestItem::Assert(assertion) = item else {
            continue;
        };
        if let Some(failure) = judge_assert(assertion, snapshots, period)? {
            return Ok(Some(failure));
        }
    }
    Ok(None)
}

fn judge_assert(
    assertion: &syntax::Assertion,
    snapshots: &[Snapshot],
    period: i64,
) -> Result<Option<TestFailure>, String> {
    let text = assertion_text(assertion);
    match &assertion.form {
        AssertForm::Once | AssertForm::Always => {
            for snapshot in snapshots {
                if !eval_pred(&assertion.predicate, snapshot)? {
                    return Ok(Some(fail_at(assertion, snapshot, &text, None)));
                }
            }
        }
        AssertForm::Never => {
            for snapshot in snapshots {
                if eval_pred(&assertion.predicate, snapshot)? {
                    return Ok(Some(fail_at(assertion, snapshot, &text, None)));
                }
            }
        }
        AssertForm::Eventually { by } => {
            let limit = duration_ns(by)?;
            if limit % period != 0 {
                return Err("assertion times must be whole numbers of the base period".into());
            }
            let mut passed = false;
            let mut closest: Option<(f64, &Snapshot)> = None;
            for snapshot in snapshots.iter().filter(|item| item.time_ns <= limit) {
                if eval_pred(&assertion.predicate, snapshot)? {
                    passed = true;
                    break;
                }
                if let Some(distance) = pred_distance(&assertion.predicate, snapshot) {
                    if closest.is_none_or(|(best, _)| distance < best) {
                        closest = Some((distance, snapshot));
                    }
                }
            }
            if !passed {
                let snapshot = closest
                    .map(|(_, snapshot)| snapshot)
                    .or_else(|| snapshots.iter().rev().find(|item| item.time_ns <= limit))
                    .or_else(|| snapshots.last())
                    .ok_or("block test recorded no ticks")?;
                let closest_text = primary_signal(&assertion.predicate, snapshot);
                return Ok(Some(fail_at(assertion, snapshot, &text, closest_text)));
            }
        }
        AssertForm::AfterAlways { after } => {
            let start = duration_ns(after)?;
            if start % period != 0 {
                return Err("assertion times must be whole numbers of the base period".into());
            }
            for snapshot in snapshots.iter().filter(|item| item.time_ns >= start) {
                if !eval_pred(&assertion.predicate, snapshot)? {
                    return Ok(Some(fail_at(assertion, snapshot, &text, None)));
                }
            }
        }
        AssertForm::At { time } => {
            let at = duration_ns(time)?;
            if at % period != 0 {
                return Err("assertion times must be whole numbers of the base period".into());
            }
            let snapshot = snapshots
                .iter()
                .find(|item| item.time_ns == at)
                .ok_or_else(|| format!("no tick at {}", format_time(at)))?;
            if !eval_pred(&assertion.predicate, snapshot)? {
                return Ok(Some(fail_at(assertion, snapshot, &text, None)));
            }
        }
    }
    Ok(None)
}

fn fail_at(
    assertion: &syntax::Assertion,
    snapshot: &Snapshot,
    text: &str,
    closest: Option<String>,
) -> TestFailure {
    let mut signals = Vec::new();
    for path in signal_paths(&assertion.predicate) {
        if let Some(value) = snapshot.signals.get(&path) {
            signals.push((path, value.display()));
        }
    }
    TestFailure {
        assertion: text.to_owned(),
        tick: Some(snapshot.tick),
        time_ns: Some(snapshot.time_ns),
        signals,
        closest,
        message: format!("assertion failed: {text}"),
    }
}

fn eval_pred(expr: &Expr, snapshot: &Snapshot) -> Result<bool, String> {
    match eval_expr(expr, snapshot)? {
        PredValue::Bool(value) => Ok(value),
        other => Err(format!("assertion is not Bool, got {}", other.display())),
    }
}

#[derive(Clone, Debug)]
enum PredValue {
    Bool(bool),
    I64(i64),
    F64(f64),
    Duration(i64),
    Enum(String),
}

impl PredValue {
    fn display(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::I64(value) => value.to_string(),
            Self::F64(value) => format_f64(*value),
            Self::Duration(value) => format_time(*value),
            Self::Enum(value) => value.clone(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::I64(value) => Some(*value as f64),
            Self::F64(value) => Some(*value),
            Self::Duration(value) => Some(*value as f64),
            Self::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
            Self::Enum(_) => None,
        }
    }
}

fn eval_expr(expr: &Expr, snapshot: &Snapshot) -> Result<PredValue, String> {
    match &expr.kind {
        ExprKind::Bool(value) => Ok(PredValue::Bool(*value)),
        ExprKind::I64(value) => Ok(PredValue::I64(*value)),
        ExprKind::F32(value) => Ok(PredValue::F64(f64::from(*value))),
        ExprKind::F64(value) => Ok(PredValue::F64(*value)),
        ExprKind::Duration(value) => Ok(PredValue::Duration(*value)),
        ExprKind::Unit(inner, _) => eval_expr(inner, snapshot),
        ExprKind::Name(name) => {
            lookup(snapshot, &name.text).or_else(|_| Ok(PredValue::Enum(name.text.clone())))
        }
        ExprKind::Field(base, field) => {
            if let Some(path) = expr.path() {
                if let Ok(value) = lookup(snapshot, &path.text) {
                    return Ok(value);
                }
            }
            if matches!(base.kind, ExprKind::Name(_)) {
                return Ok(PredValue::Enum(field.text.clone()));
            }
            Err(format!("unknown signal '{}'", field.text))
        }
        ExprKind::Unary(Unary::Not, inner) => match eval_expr(inner, snapshot)? {
            PredValue::Bool(value) => Ok(PredValue::Bool(!value)),
            other => Err(format!("`not` needs Bool, got {}", other.display())),
        },
        ExprKind::Unary(Unary::Neg, inner) => match eval_expr(inner, snapshot)? {
            PredValue::I64(value) => Ok(PredValue::I64(-value)),
            PredValue::F64(value) => Ok(PredValue::F64(-value)),
            PredValue::Duration(value) => Ok(PredValue::Duration(-value)),
            other => Err(format!("cannot negate {}", other.display())),
        },
        ExprKind::Call(name, arguments) if name.text == "abs" && arguments.len() == 1 => {
            match eval_expr(&arguments[0].1, snapshot)? {
                PredValue::I64(value) => Ok(PredValue::I64(value.abs())),
                PredValue::F64(value) => Ok(PredValue::F64(value.abs())),
                other => Err(format!("abs needs a number, got {}", other.display())),
            }
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            let left = eval_expr(left, snapshot)?
                .number()
                .ok_or("`~=` needs numbers")?;
            let right = eval_expr(right, snapshot)?
                .number()
                .ok_or("`~=` needs numbers")?;
            let tolerance = eval_expr(tolerance, snapshot)?
                .number()
                .ok_or("`~=` needs a numeric tolerance")?;
            Ok(PredValue::Bool(
                tolerance >= 0.0 && (left - right).abs() <= tolerance,
            ))
        }
        ExprKind::Binary(op, left, right) => {
            let left = eval_expr(left, snapshot)?;
            let right = eval_expr(right, snapshot)?;
            eval_binary(*op, left, right)
        }
        _ => Err("this assertion expression is not supported".into()),
    }
}

fn eval_binary(op: Binary, left: PredValue, right: PredValue) -> Result<PredValue, String> {
    match op {
        Binary::And => Ok(PredValue::Bool(as_bool(&left)? && as_bool(&right)?)),
        Binary::Or => Ok(PredValue::Bool(as_bool(&left)? || as_bool(&right)?)),
        Binary::Eq => Ok(PredValue::Bool(pred_eq(&left, &right))),
        Binary::Ne => Ok(PredValue::Bool(!pred_eq(&left, &right))),
        Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge => {
            let left = left.number().ok_or("comparison needs numbers")?;
            let right = right.number().ok_or("comparison needs numbers")?;
            Ok(PredValue::Bool(match op {
                Binary::Lt => left < right,
                Binary::Le => left <= right,
                Binary::Gt => left > right,
                _ => left >= right,
            }))
        }
        Binary::ElMul | Binary::ElDiv => {
            Err("`.*` and `./` work on vectors and matrices, which signals are not".into())
        }
        Binary::Add | Binary::Sub | Binary::Mul | Binary::Div => {
            let left_n = left.number().ok_or("arithmetic needs numbers")?;
            let right_n = right.number().ok_or("arithmetic needs numbers")?;
            Ok(PredValue::F64(match op {
                Binary::Add => left_n + right_n,
                Binary::Sub => left_n - right_n,
                Binary::Mul => left_n * right_n,
                _ => left_n / right_n,
            }))
        }
    }
}

fn pred_eq(left: &PredValue, right: &PredValue) -> bool {
    match (left, right) {
        (PredValue::Enum(left), PredValue::Enum(right)) => left == right,
        _ => match (left.number(), right.number()) {
            (Some(left), Some(right)) => left == right,
            _ => left.display() == right.display(),
        },
    }
}

fn as_bool(value: &PredValue) -> Result<bool, String> {
    match value {
        PredValue::Bool(value) => Ok(*value),
        other => Err(format!("expected Bool, got {}", other.display())),
    }
}

fn lookup(snapshot: &Snapshot, path: &str) -> Result<PredValue, String> {
    let Some(value) = snapshot.signals.get(path) else {
        return Err(format!("unknown signal '{path}'"));
    };
    Ok(match value {
        Recorded::Bool(value) => PredValue::Bool(*value),
        Recorded::I64(value) => PredValue::I64(*value),
        Recorded::F32(value) => PredValue::F64(f64::from(*value)),
        Recorded::F64(value) => PredValue::F64(*value),
        Recorded::Duration(value) | Recorded::Instant(value) => PredValue::Duration(*value),
        Recorded::Enum(value) | Recorded::Other(value) => PredValue::Enum(value.clone()),
    })
}

fn signal_paths(expr: &Expr) -> Vec<String> {
    let mut paths = Vec::new();
    collect_paths(expr, &mut paths);
    paths.sort();
    paths.dedup();
    paths
}

fn collect_paths(expr: &Expr, paths: &mut Vec<String>) {
    if let Some(path) = expr.path() {
        paths.push(path.text);
        return;
    }
    match &expr.kind {
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            collect_paths(inner, paths)
        }
        ExprKind::Binary(_, left, right) | ExprKind::Index(left, right) => {
            collect_paths(left, paths);
            collect_paths(right, paths);
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            collect_paths(left, paths);
            collect_paths(right, paths);
            collect_paths(tolerance, paths);
        }
        ExprKind::Call(_, arguments) => {
            for (_, value) in arguments {
                collect_paths(value, paths);
            }
        }
        _ => {}
    }
}

fn primary_signal(expr: &Expr, snapshot: &Snapshot) -> Option<String> {
    signal_paths(expr).into_iter().find_map(|path| {
        snapshot
            .signals
            .get(&path)
            .map(|value| format!("{path} = {}", value.display()))
    })
}

fn pred_distance(expr: &Expr, snapshot: &Snapshot) -> Option<f64> {
    match &expr.kind {
        ExprKind::Binary(
            Binary::Ge | Binary::Gt | Binary::Le | Binary::Lt | Binary::Eq,
            left,
            right,
        ) => {
            let left = eval_expr(left, snapshot).ok()?.number()?;
            let right = eval_expr(right, snapshot).ok()?.number()?;
            Some((left - right).abs())
        }
        ExprKind::Approx { left, right, .. } => {
            let left = eval_expr(left, snapshot).ok()?.number()?;
            let right = eval_expr(right, snapshot).ok()?.number()?;
            Some((left - right).abs())
        }
        ExprKind::Unary(Unary::Not, inner) => pred_distance(inner, snapshot),
        _ => None,
    }
}

pub fn format_failure(source: &str, outcome: &TestOutcome) -> String {
    let Some(failure) = &outcome.failure else {
        return format!("PASS {source} \"{}\"", outcome.name);
    };
    let mut lines = vec![format!("FAIL {source} \"{}\"", outcome.name)];
    lines.push(format!("  {}", failure.assertion));
    if let (Some(tick), Some(time)) = (failure.tick, failure.time_ns) {
        lines.push(format!(
            "  first failing tick {tick} at {}",
            format_time(time)
        ));
    }
    for (name, value) in &failure.signals {
        lines.push(format!("  {name} = {value}"));
    }
    if let Some(closest) = &failure.closest {
        lines.push(format!("  closest value reached: {closest}"));
    }
    if failure.signals.is_empty() && failure.tick.is_none() {
        lines.push(format!("  {}", failure.message));
    }
    lines.join("\n")
}

pub fn write_trace(path: &Path, snapshots: &[Snapshot]) -> Result<(), String> {
    if snapshots.is_empty() {
        return Ok(());
    }
    let mut names: Vec<_> = snapshots[0].signals.keys().cloned().collect();
    names.retain(|name| snapshots[0].signals[name].number().is_some());
    let mut csv = String::from("tick,time_ns");
    for name in &names {
        csv.push(',');
        csv.push_str(name);
    }
    csv.push('\n');
    for snapshot in snapshots {
        csv.push_str(&format!("{},{}", snapshot.tick, snapshot.time_ns));
        for name in &names {
            csv.push(',');
            if let Some(value) = snapshot.signals.get(name).and_then(Recorded::number) {
                csv.push_str(&format_f64(value));
            }
        }
        csv.push('\n');
    }
    std::fs::write(path, csv).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn first_assert_text(test: &Test) -> String {
    test.items
        .iter()
        .find_map(|item| match item {
            TestItem::Assert(assertion) => Some(assertion_text(assertion)),
            _ => None,
        })
        .unwrap_or_else(|| format!("test \"{}\"", test.name))
}

fn assertion_text(assertion: &syntax::Assertion) -> String {
    assertion.text.clone()
}

fn duration_ns(expr: &Expr) -> Result<i64, String> {
    match &expr.kind {
        ExprKind::Duration(value) => Ok(*value),
        ExprKind::Unit(inner, _) => duration_ns(inner),
        _ => Err("expected a duration literal".into()),
    }
}

fn ident(text: &str, span: Span) -> Name {
    Name {
        text: text.into(),
        span,
    }
}

fn zero_value(ty: &Type) -> Value {
    match ty {
        Type::Bool => Value::Bool(false),
        Type::I64 => Value::I64(0),
        Type::F32 => Value::F32(0.0),
        Type::F64 => Value::F64(0.0),
        Type::Duration => Value::Duration(0),
        Type::Instant => Value::Instant(0),
        Type::Fixed(format) => Value::Fixed {
            raw: 0,
            bits: format.bits,
            frac: format.frac,
        },
        _ => Value::Bool(false),
    }
}

fn invariant_failure(message: &str, tick: Option<i64>, time_ns: Option<i64>) -> TestFailure {
    TestFailure {
        assertion: "block invariant".into(),
        tick,
        time_ns,
        signals: Vec::new(),
        closest: None,
        message: message.into(),
    }
}

fn format_f64(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

pub fn format_time(ns: i64) -> String {
    if ns % 1_000_000_000 == 0 {
        format!("{} s", ns / 1_000_000_000)
    } else if ns % 1_000_000 == 0 {
        format!("{} ms", ns / 1_000_000)
    } else {
        format!("{ns} ns")
    }
}

/// Emit generated Rust for one test, plus a runner entry that reports the verdict.
pub fn emit_native(
    path: &Path,
    located: &LocatedTest,
    calibration: &[(String, String)],
) -> Result<String, String> {
    match test_kind(&located.test).map_err(|error| format!("{}: {error}", located.file))? {
        TestKind::Function => {
            let mut project = Project::load(path)?;
            inject_function_test(&mut project, &located.test)?;
            drop_ambiguous_root_exports(&mut project);
            let mut program = crate::ir::check(&mut project, false, None)
                .map_err(|error| project.render(error))?;
            program.attach_calibration();
            if !calibration.is_empty() {
                program.set_calibration(calibration)?;
            }
            let entry = program
                .functions()
                .iter()
                .position(|function| function.name.ends_with("cadlo_function_test"))
                .ok_or("function test was not checked")?;
            Ok(crate::rust_emit::emit_function_test(&program, entry))
        }
        TestKind::Block { period, duration } => {
            let mut project = Project::load(path)?;
            let bench = inject_block_test(&mut project, &located.test, period)?;
            let mut program = crate::ir::check(&mut project, false, Some(&bench))
                .map_err(|error| project.render(error))?;
            program.attach_calibration();
            if !calibration.is_empty() {
                program.set_calibration(calibration)?;
            }
            Ok(crate::rust_emit::emit_block_test(
                &program, period, duration,
            ))
        }
    }
}

pub fn block_period(test: &Test) -> Result<i64, String> {
    match test_kind(test)? {
        TestKind::Block { period, .. } => Ok(period),
        TestKind::Function => Err("expected a block test".into()),
    }
}

pub fn block_duration(test: &Test) -> Result<i64, String> {
    match test_kind(test)? {
        TestKind::Block { duration, .. } => Ok(duration),
        TestKind::Function => Err("expected a block test".into()),
    }
}

pub fn parse_recorded(value: &str) -> Recorded {
    parse_recorded_value(value)
}

pub fn judge_snapshots(
    test: &Test,
    snapshots: &[Snapshot],
    period: i64,
) -> Result<Option<TestFailure>, String> {
    judge(test, snapshots, period)
}

pub fn parse_snapshot_line(program_signals: &[String], line: &str) -> Result<Snapshot, String> {
    let mut parts = line.split_whitespace();
    let tick = parts
        .next()
        .ok_or("native snapshot missing tick")?
        .parse()
        .map_err(|_| "native snapshot tick is not an integer")?;
    let time_ns = parts
        .next()
        .ok_or("native snapshot missing time")?
        .parse()
        .map_err(|_| "native snapshot time is not an integer")?;
    let mut signals = BTreeMap::new();
    for (name, part) in program_signals.iter().zip(parts) {
        let (_, value) = part
            .split_once('=')
            .ok_or_else(|| format!("native snapshot field '{part}'"))?;
        signals.insert(name.clone(), parse_recorded_value(value));
    }
    Ok(Snapshot {
        tick,
        time_ns,
        signals,
    })
}

fn parse_recorded_value(value: &str) -> Recorded {
    if value == "true" {
        Recorded::Bool(true)
    } else if value == "false" {
        Recorded::Bool(false)
    } else if let Ok(number) = value.parse::<i64>() {
        Recorded::I64(number)
    } else if let Ok(number) = value.parse::<f64>() {
        Recorded::F64(number)
    } else {
        Recorded::Enum(value.to_owned())
    }
}
