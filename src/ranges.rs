//! Interval analysis for port ranges, overflow checks, and fraction-bit suggestions.

use crate::fixed::Format;
use crate::syntax::{Binary, Expr, ExprKind, Stmt, TypeRef, Unary};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
}

impl Interval {
    pub fn point(value: f64) -> Self {
        Self {
            lo: value,
            hi: value,
        }
    }

    pub fn unbounded() -> Self {
        Self {
            lo: f64::NEG_INFINITY,
            hi: f64::INFINITY,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    pub fn known(self) -> bool {
        self.lo.is_finite() && self.hi.is_finite()
    }

    fn add(self, other: Self) -> Self {
        Self {
            lo: self.lo + other.lo,
            hi: self.hi + other.hi,
        }
    }

    fn sub(self, other: Self) -> Self {
        Self {
            lo: self.lo - other.hi,
            hi: self.hi - other.lo,
        }
    }

    fn mul(self, other: Self) -> Self {
        let products = [
            self.lo * other.lo,
            self.lo * other.hi,
            self.hi * other.lo,
            self.hi * other.hi,
        ];
        Self {
            lo: products.iter().copied().fold(f64::INFINITY, f64::min),
            hi: products.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        }
    }

    fn div(self, other: Self) -> Self {
        if other.lo <= 0.0 && other.hi >= 0.0 {
            return Self::unbounded();
        }
        self.mul(Self {
            lo: 1.0 / other.hi,
            hi: 1.0 / other.lo,
        })
    }

    fn neg(self) -> Self {
        Self {
            lo: -self.hi,
            hi: -self.lo,
        }
    }

    fn abs(self) -> Self {
        if self.lo >= 0.0 {
            self
        } else if self.hi <= 0.0 {
            self.neg()
        } else {
            Self {
                lo: 0.0,
                hi: self.lo.abs().max(self.hi.abs()),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Port {
    pub name: String,
    pub ty: TypeRef,
    pub range: Option<(f64, f64)>,
    pub default: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub name: String,
    pub block: Block,
}

#[derive(Clone, Debug)]
pub struct Link {
    pub source_instance: Option<String>,
    pub source_port: String,
    pub dest_instance: Option<String>,
    pub dest_port: String,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub name: String,
    pub path: String,
    pub params: Vec<Port>,
    pub calibrations: Vec<Port>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub vars: Vec<Port>,
    pub body: Vec<Stmt>,
    pub instances: Vec<Instance>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug)]
pub struct Signal {
    pub path: String,
    pub block: String,
    pub ty: TypeRef,
    pub interval: Interval,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub signals: Vec<Signal>,
    pub overflows: Vec<String>,
    pub suggestions: Vec<String>,
    pub proved_no_overflow: bool,
    pub analyzed_fixed: bool,
}

pub fn const_number(expr: &Expr) -> Option<f64> {
    match &expr.kind {
        ExprKind::Unit(inner, _) => const_number(inner),
        ExprKind::I64(value) => Some(*value as f64),
        ExprKind::F32(value) => Some(f64::from(*value)),
        ExprKind::F64(value) => Some(*value),
        ExprKind::Unary(Unary::Neg, inner) => const_number(inner).map(|value| -value),
        ExprKind::Convert(_, inner) => const_number(inner),
        _ => None,
    }
}

pub fn analyze(root: &Block, observed: &BTreeMap<String, Interval>, word: Option<&str>) -> Report {
    let mut signals = Vec::new();
    analyze_block(root, &BTreeMap::new(), observed, &mut signals);
    let mut report = Report {
        signals,
        ..Report::default()
    };
    for signal in &report.signals {
        if let Some(format) = fixed_format(&signal.ty) {
            report.analyzed_fixed = true;
            if !fits(signal.interval, format) {
                report.overflows.push(format!(
                    "possible overflow in {}.{}: range {} does not fit in {}",
                    signal.block,
                    signal.path,
                    display_interval(signal.interval),
                    format.name()
                ));
            }
        }
    }
    report.proved_no_overflow = report.analyzed_fixed && report.overflows.is_empty();
    if let Some(word) = word {
        if let Some(bits) = word_bits(word) {
            for signal in &report.signals {
                if !numeric(&signal.ty) {
                    continue;
                }
                if let Some(frac) = suggest_frac(bits, signal.interval) {
                    report.suggestions.push(format!(
                        "{}: Fixed<{word}, {frac}> for range {}",
                        signal.path,
                        display_interval(signal.interval)
                    ));
                } else {
                    report.suggestions.push(format!(
                        "{}: range unknown; declare `in lo..hi` or supply a trace",
                        signal.path
                    ));
                }
            }
        }
    }
    report
}

fn analyze_block(
    block: &Block,
    incoming: &BTreeMap<String, Interval>,
    observed: &BTreeMap<String, Interval>,
    signals: &mut Vec<Signal>,
) {
    let mut env = BTreeMap::new();
    for port in block
        .params
        .iter()
        .chain(&block.calibrations)
        .chain(&block.inputs)
        .chain(&block.outputs)
        .chain(&block.vars)
    {
        env.insert(
            port.name.clone(),
            port_interval(block, port, incoming, observed),
        );
    }
    if block.instances.is_empty() {
        let mut vars: BTreeMap<String, Interval> = block
            .vars
            .iter()
            .map(|port| {
                (
                    port.name.clone(),
                    port.range
                        .map(|(lo, hi)| Interval { lo, hi })
                        .or_else(|| port.default.map(Interval::point))
                        .unwrap_or_else(Interval::unbounded),
                )
            })
            .collect();
        for _ in 0..8 {
            let mut step_env = env.clone();
            for (name, interval) in &vars {
                step_env.insert(name.clone(), *interval);
            }
            eval_stmts(&block.body, &mut step_env);
            let mut stable = true;
            for port in &block.vars {
                let next = step_env
                    .get(&port.name)
                    .copied()
                    .unwrap_or_else(Interval::unbounded);
                let widened = vars
                    .get(&port.name)
                    .copied()
                    .unwrap_or_else(Interval::unbounded)
                    .union(next);
                if widened.lo < vars[&port.name].lo || widened.hi > vars[&port.name].hi {
                    stable = false;
                }
                vars.insert(port.name.clone(), declared_or(port, widened));
            }
            env = step_env;
            if stable {
                break;
            }
        }
        for port in &block.vars {
            if let Some(interval) = vars.get(&port.name) {
                env.insert(port.name.clone(), *interval);
            }
        }
    } else {
        for instance in &block.instances {
            let mut child_in = BTreeMap::new();
            for link in &block.links {
                if link.dest_instance.as_deref() == Some(instance.name.as_str()) {
                    let source = source_interval(block, incoming, observed, &env, link);
                    child_in.insert(link.dest_port.clone(), source);
                }
            }
            let mut child_signals = Vec::new();
            analyze_block(&instance.block, &child_in, observed, &mut child_signals);
            for port in &instance.block.outputs {
                let path = join(&instance.block.path, &port.name);
                if let Some(signal) = child_signals.iter().find(|signal| signal.path == path) {
                    env.insert(format!("{}.{}", instance.name, port.name), signal.interval);
                    env.insert(format!("{}_{}", instance.name, port.name), signal.interval);
                }
            }
            signals.extend(child_signals);
        }
        for link in &block.links {
            if link.dest_instance.is_none() {
                let source = source_interval(block, incoming, observed, &env, link);
                env.insert(link.dest_port.clone(), source);
            }
        }
    }
    for port in block
        .inputs
        .iter()
        .chain(&block.outputs)
        .chain(&block.vars)
        .chain(&block.params)
        .chain(&block.calibrations)
    {
        let interval = env
            .get(&port.name)
            .copied()
            .unwrap_or_else(|| port_interval(block, port, incoming, observed));
        signals.push(Signal {
            path: join(&block.path, &port.name),
            block: if block.path.is_empty() {
                block.name.clone()
            } else {
                block.path.clone()
            },
            ty: port.ty.clone(),
            interval: declared_or(port, interval),
        });
    }
}

fn source_interval(
    block: &Block,
    incoming: &BTreeMap<String, Interval>,
    observed: &BTreeMap<String, Interval>,
    env: &BTreeMap<String, Interval>,
    link: &Link,
) -> Interval {
    if let Some(instance) = &link.source_instance {
        env.get(&format!("{instance}.{}", link.source_port))
            .or_else(|| env.get(&format!("{instance}_{}", link.source_port)))
            .copied()
            .unwrap_or_else(Interval::unbounded)
    } else if let Some(interval) = incoming.get(&link.source_port) {
        *interval
    } else {
        block
            .inputs
            .iter()
            .find(|port| port.name == link.source_port)
            .map(|port| port_interval(block, port, incoming, observed))
            .unwrap_or_else(Interval::unbounded)
    }
}

fn port_interval(
    block: &Block,
    port: &Port,
    incoming: &BTreeMap<String, Interval>,
    observed: &BTreeMap<String, Interval>,
) -> Interval {
    if let Some((lo, hi)) = port.range {
        return Interval { lo, hi };
    }
    if let Some(interval) = incoming.get(&port.name) {
        return *interval;
    }
    let path = join(&block.path, &port.name);
    if let Some(interval) = observed.get(&path).or_else(|| observed.get(&port.name)) {
        return *interval;
    }
    if let Some(value) = port.default {
        return Interval::point(value);
    }
    Interval::unbounded()
}

fn declared_or(port: &Port, interval: Interval) -> Interval {
    if let Some((lo, hi)) = port.range {
        Interval { lo, hi }
    } else {
        interval
    }
}

fn eval_stmts(statements: &[Stmt], env: &mut BTreeMap<String, Interval>) {
    for statement in statements {
        match statement {
            Stmt::Assign(names, value) => {
                let interval = eval_expr(value, env);
                for name in names {
                    env.insert(name.text.clone(), interval);
                }
            }
            Stmt::If {
                branches,
                otherwise,
            } => {
                let mut merged = env.clone();
                for (_, body) in branches {
                    let mut branch = env.clone();
                    eval_stmts(body, &mut branch);
                    merged = union_env(&merged, &branch);
                }
                let mut otherwise_env = env.clone();
                eval_stmts(otherwise, &mut otherwise_env);
                *env = union_env(&merged, &otherwise_env);
            }
            Stmt::For { body, .. } => eval_stmts(body, env),
            Stmt::Match { arms, .. } => {
                let mut merged = env.clone();
                for arm in arms {
                    let mut branch = env.clone();
                    eval_stmts(&arm.body, &mut branch);
                    merged = union_env(&merged, &branch);
                }
                *env = merged;
            }
            Stmt::Evaluate(_) | Stmt::Return(_) | Stmt::Assert(_) => {}
        }
    }
}

fn union_env(
    left: &BTreeMap<String, Interval>,
    right: &BTreeMap<String, Interval>,
) -> BTreeMap<String, Interval> {
    let mut merged = left.clone();
    for (name, interval) in right {
        merged
            .entry(name.clone())
            .and_modify(|current| *current = current.union(*interval))
            .or_insert(*interval);
    }
    merged
}

fn eval_expr(expr: &Expr, env: &BTreeMap<String, Interval>) -> Interval {
    match &expr.kind {
        ExprKind::Unit(inner, _) | ExprKind::Convert(_, inner) => eval_expr(inner, env),
        ExprKind::Name(name) => env
            .get(&name.text)
            .copied()
            .unwrap_or_else(Interval::unbounded),
        ExprKind::I64(value) => Interval::point(*value as f64),
        ExprKind::F32(value) => Interval::point(f64::from(*value)),
        ExprKind::F64(value) => Interval::point(*value),
        ExprKind::Unary(Unary::Neg, inner) => eval_expr(inner, env).neg(),
        ExprKind::Unary(Unary::Not, _) => Interval::unbounded(),
        ExprKind::Binary(op, left, right) => {
            let left = eval_expr(left, env);
            let right = eval_expr(right, env);
            match op {
                Binary::Add => left.add(right),
                Binary::Sub => left.sub(right),
                Binary::Mul => left.mul(right),
                Binary::Div => left.div(right),
                _ => Interval::unbounded(),
            }
        }
        ExprKind::Call(name, arguments) if name.text == "abs" && arguments.len() == 1 => {
            eval_expr(&arguments[0].1, env).abs()
        }
        ExprKind::Call(_, arguments) => {
            for (_, value) in arguments {
                let _ = eval_expr(value, env);
            }
            Interval::unbounded()
        }
        _ => const_number(expr)
            .map(Interval::point)
            .unwrap_or_else(Interval::unbounded),
    }
}

fn fits(interval: Interval, format: Format) -> bool {
    if !interval.known() {
        return false;
    }
    let max = format.max_raw() as f64 / format.scale();
    let min = format.min_raw() as f64 / format.scale();
    interval.lo >= min && interval.hi <= max
}

fn fixed_format(ty: &TypeRef) -> Option<Format> {
    match ty {
        TypeRef::Fixed { word, frac, .. } => Format::new(&word.text, *frac),
        _ => None,
    }
}

fn numeric(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::Fixed { .. } => true,
        TypeRef::Named(name) => matches!(name.text.as_str(), "F32" | "F64" | "I64"),
        _ => false,
    }
}

fn word_bits(word: &str) -> Option<u8> {
    match word {
        "I16" => Some(16),
        "I32" => Some(32),
        "I64" => Some(64),
        _ => None,
    }
}

fn suggest_frac(bits: u8, interval: Interval) -> Option<u8> {
    if !interval.known() {
        return None;
    }
    let max_abs = interval.lo.abs().max(interval.hi.abs());
    let mag_bits = if max_abs < 1.0 {
        0
    } else {
        max_abs.log2().ceil() as i32
    };
    Some((i32::from(bits) - 1 - mag_bits).clamp(0, i32::from(bits)) as u8)
}

fn display_interval(interval: Interval) -> String {
    if interval.known() {
        format!("{}..{}", interval.lo, interval.hi)
    } else {
        "unknown".into()
    }
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}.{name}")
    }
}
