use crate::syntax::{
    Binary, Block, Diagnostic, Expr, ExprKind, MatchArm, Name, Span, Stmt, Transition,
    TransitionChain, TypeRef, Unary,
};
use std::collections::{BTreeMap, BTreeSet};

pub fn check_block(block: &Block, warnings: &mut Vec<Diagnostic>) -> Result<(), Diagnostic> {
    if block.states.is_empty() {
        if !block.any_transitions.is_empty() {
            return Err(Diagnostic::new(
                "E0221",
                block.any_transitions[0].span,
                "`from any` needs a block with states",
            ));
        }
        return Ok(());
    }
    if block.step.is_some() {
        return Err(Diagnostic::new(
            "E0221",
            block.name.span,
            "a block with states has no step",
        ));
    }
    if !block.instances.is_empty() {
        return Err(Diagnostic::new(
            "E0221",
            block.name.span,
            "a block with states has no inner blocks",
        ));
    }
    let mut names = BTreeSet::new();
    let mut initial = None;
    for state in &block.states {
        if !names.insert(state.name.text.clone()) {
            return Err(Diagnostic::new(
                "E0102",
                state.name.span,
                format!("duplicate state '{}'", state.name.text),
            ));
        }
        if state.initial {
            if initial.is_some() {
                return Err(Diagnostic::new(
                    "E0221",
                    state.name.span,
                    "a block has one initial state",
                ));
            }
            initial = Some(state.name.text.clone());
        }
        if state.terminal && !state.transitions.is_empty() {
            return Err(Diagnostic::new(
                "E0221",
                state.span,
                format!(
                    "terminal state '{}' has no outgoing transition",
                    state.name.text
                ),
            ));
        }
        if !state.terminal && state.transitions.is_empty() && block.states.len() > 1 {
            return Err(Diagnostic::new(
                "E0221",
                state.span,
                format!(
                    "state '{}' has no outgoing transition and is not marked terminal",
                    state.name.text
                ),
            ));
        }
        check_targets(block, &state.transitions)?;
        check_after_guards(&state.transitions)?;
        check_chain_overlap(&state.transitions, warnings)?;
    }
    let Some(initial) = initial else {
        return Err(Diagnostic::new(
            "E0221",
            block.name.span,
            "a block with states needs an initial state",
        ));
    };
    check_targets(block, &block.any_transitions)?;
    check_after_guards(&block.any_transitions)?;
    check_chain_overlap(&block.any_transitions, warnings)?;
    check_reachable(block, &initial)?;
    Ok(())
}

pub fn check_after_period(block: &Block, period_ns: i64) -> Result<(), Diagnostic> {
    for chain in block
        .states
        .iter()
        .flat_map(|state| state.transitions.iter())
        .chain(&block.any_transitions)
    {
        for arm in &chain.arms {
            check_after_expr(&arm.guard, period_ns)?;
        }
    }
    Ok(())
}

pub fn rewrite_after(statements: &mut [Stmt], span: Span) {
    for statement in statements {
        match statement {
            Stmt::Assign(_, value)
            | Stmt::Evaluate(value)
            | Stmt::Return(value)
            | Stmt::Assert(value) => rewrite_after_expr(value, span),
            Stmt::For {
                first, last, body, ..
            } => {
                rewrite_after_expr(first, span);
                rewrite_after_expr(last, span);
                rewrite_after(body, span);
            }
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    rewrite_after_expr(condition, span);
                    rewrite_after(body, span);
                }
                rewrite_after(otherwise, span);
            }
            Stmt::Match { value, arms } => {
                rewrite_after_expr(value, span);
                for arm in arms {
                    rewrite_after(&mut arm.body, span);
                }
            }
        }
    }
}

pub fn rewrite_after_expr(expr: &mut Expr, span: Span) {
    match &mut expr.kind {
        ExprKind::After(duration) => {
            rewrite_after_expr(duration, span);
            let duration = duration.as_ref().clone();
            *expr = Expr {
                kind: ExprKind::Binary(
                    Binary::Ge,
                    Box::new(name_expr("time_in_state", span)),
                    Box::new(duration),
                ),
                span: expr.span,
            };
        }
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            rewrite_after_expr(inner, span)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            rewrite_after_expr(base, span);
            rewrite_after_expr(index, span);
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            for item in items {
                rewrite_after_expr(item, span);
            }
        }
        ExprKind::Matrix(rows) => {
            for item in rows.iter_mut().flatten() {
                rewrite_after_expr(item, span);
            }
        }
        ExprKind::Call(_, arguments) => {
            for (_, value) in arguments {
                rewrite_after_expr(value, span);
            }
        }
        _ => {}
    }
}

pub fn extra_outputs(block: &Block, span: Span) -> Vec<(String, TypeRef)> {
    if block.states.is_empty() {
        Vec::new()
    } else {
        vec![("active".into(), named("Active", span))]
    }
}

pub fn extra_vars(block: &Block, span: Span) -> Vec<(String, TypeRef)> {
    if block.states.is_empty() {
        return Vec::new();
    }
    let mut vars = vec![
        ("time_in_state".into(), named("Duration", span)),
        ("fired".into(), named("Fired", span)),
        ("fired_tick".into(), named("I64", span)),
    ];
    for (id, _) in transitions(block) {
        vars.push((guard_name(&id), named("Bool", span)));
    }
    vars
}

pub fn reserved_name(name: &str) -> bool {
    matches!(
        name,
        "active" | "fired" | "fired_tick" | "time_in_state" | "taken"
    ) || name.starts_with("guard_")
}

pub fn enums(block: &Block, span: Span) -> Vec<crate::syntax::Enum> {
    if block.states.is_empty() {
        return Vec::new();
    }
    let mut fired = vec![(ident("None", span), Vec::new())];
    for (id, _) in transitions(block) {
        fired.push((ident(&id, span), Vec::new()));
    }
    vec![
        crate::syntax::Enum {
            name: ident("Active", span),
            variants: block
                .states
                .iter()
                .map(|state| (state.name.clone(), Vec::new()))
                .collect(),
        },
        crate::syntax::Enum {
            name: ident("Fired", span),
            variants: fired,
        },
    ]
}

pub fn leaf_init(block: &Block, mut body: Vec<Stmt>, span: Span) -> Vec<Stmt> {
    let initial = block
        .states
        .iter()
        .find(|state| state.initial)
        .expect("checked initial state");
    body.push(assign(
        "active",
        variant("Active", &initial.name.text, span),
        span,
    ));
    body.push(assign(
        "time_in_state",
        Expr {
            kind: ExprKind::Duration(0),
            span,
        },
        span,
    ));
    body.push(assign("fired", variant("Fired", "None", span), span));
    body.push(assign(
        "fired_tick",
        Expr {
            kind: ExprKind::I64(-1),
            span,
        },
        span,
    ));
    for (id, _) in transitions(block) {
        body.push(assign(
            &guard_name(&id),
            Expr {
                kind: ExprKind::Bool(false),
                span,
            },
            span,
        ));
    }
    if let Some(entry) = &initial.entry {
        let mut entry = entry.clone();
        rewrite_after(&mut entry, span);
        body.extend(entry);
    }
    body
}

pub fn leaf_step(block: &Block, span: Span) -> Vec<Stmt> {
    let mut body = vec![assign("fired", variant("Fired", "None", span), span)];
    body.push(assign(
        "fired_tick",
        Expr {
            kind: ExprKind::I64(-1),
            span,
        },
        span,
    ));
    for (id, _) in transitions(block) {
        body.push(assign(
            &guard_name(&id),
            Expr {
                kind: ExprKind::Bool(false),
                span,
            },
            span,
        ));
    }
    body.push(assign(
        "taken",
        Expr {
            kind: ExprKind::Bool(false),
            span,
        },
        span,
    ));
    for chain in &block.any_transitions {
        body.extend(try_chain(block, chain, true, span));
    }
    let mut arms = Vec::new();
    for state in &block.states {
        let mut arm = Vec::new();
        for chain in &state.transitions {
            arm.extend(try_chain(block, chain, false, span));
        }
        arm.push(Stmt::If {
            branches: vec![(unary_not(name_expr("taken", span), span), stay(state, span))],
            otherwise: Vec::new(),
        });
        arms.push(MatchArm {
            ty: ident("Active", span),
            variant: state.name.clone(),
            bindings: Vec::new(),
            body: arm,
        });
    }
    body.push(Stmt::If {
        branches: vec![(
            unary_not(name_expr("taken", span), span),
            vec![Stmt::Match {
                value: name_expr("active", span),
                arms,
            }],
        )],
        otherwise: Vec::new(),
    });
    body
}

fn stay(state: &crate::syntax::State, span: Span) -> Vec<Stmt> {
    let mut body = Vec::new();
    if let Some(during) = &state.during {
        let mut during = during.clone();
        rewrite_after(&mut during, span);
        body.extend(during);
    }
    body.push(assign(
        "time_in_state",
        Expr {
            kind: ExprKind::Binary(
                Binary::Add,
                Box::new(name_expr("time_in_state", span)),
                Box::new(name_expr("PERIOD", span)),
            ),
            span,
        },
        span,
    ));
    body
}

fn try_chain(block: &Block, chain: &TransitionChain, from_any: bool, span: Span) -> Vec<Stmt> {
    let mut statements = Vec::new();
    for arm in &chain.arms {
        let mut guard = arm.guard.clone();
        rewrite_after_expr(&mut guard, span);
        statements.push(assign(
            &guard_name(&transition_id(block, arm, from_any)),
            guard,
            span,
        ));
    }
    let mut branches = Vec::new();
    for arm in &chain.arms {
        let mut condition = name_expr(&guard_name(&transition_id(block, arm, from_any)), span);
        if from_any {
            condition = Expr {
                kind: ExprKind::Binary(
                    Binary::And,
                    Box::new(condition),
                    Box::new(Expr {
                        kind: ExprKind::Binary(
                            Binary::Ne,
                            Box::new(name_expr("active", span)),
                            Box::new(variant("Active", &arm.target.text, span)),
                        ),
                        span,
                    }),
                ),
                span,
            };
        }
        condition = Expr {
            kind: ExprKind::Binary(
                Binary::And,
                Box::new(unary_not(name_expr("taken", span), span)),
                Box::new(condition),
            ),
            span,
        };
        branches.push((condition, fire(block, arm, from_any, span)));
    }
    statements.push(Stmt::If {
        branches,
        otherwise: Vec::new(),
    });
    statements
}

fn fire(block: &Block, arm: &Transition, from_any: bool, span: Span) -> Vec<Stmt> {
    let mut body = vec![assign(
        "taken",
        Expr {
            kind: ExprKind::Bool(true),
            span,
        },
        span,
    )];
    let id = transition_id(block, arm, from_any);
    body.push(assign("fired", variant("Fired", &id, span), span));
    body.push(assign(
        "fired_tick",
        Expr {
            kind: ExprKind::Field(Box::new(name_expr("clock", span)), ident("tick", span)),
            span,
        },
        span,
    ));
    body.push(Stmt::Match {
        value: name_expr("active", span),
        arms: block
            .states
            .iter()
            .map(|state| MatchArm {
                ty: ident("Active", span),
                variant: state.name.clone(),
                bindings: Vec::new(),
                body: {
                    let mut exit = state.exit.clone().unwrap_or_default();
                    rewrite_after(&mut exit, span);
                    exit
                },
            })
            .collect(),
    });
    let mut action = arm.action.clone();
    rewrite_after(&mut action, span);
    body.extend(action);
    body.push(assign(
        "active",
        variant("Active", &arm.target.text, span),
        span,
    ));
    body.push(assign(
        "time_in_state",
        Expr {
            kind: ExprKind::Duration(0),
            span,
        },
        span,
    ));
    if let Some(target) = block
        .states
        .iter()
        .find(|state| state.name.text == arm.target.text)
    {
        if let Some(entry) = &target.entry {
            let mut entry = entry.clone();
            rewrite_after(&mut entry, span);
            body.extend(entry);
        }
    }
    body
}

fn transitions(block: &Block) -> Vec<(String, &Transition)> {
    let mut items = Vec::new();
    for (index, chain) in block.any_transitions.iter().enumerate() {
        for (arm, transition) in chain.arms.iter().enumerate() {
            items.push((format!("Any_{index}_{arm}"), transition));
        }
    }
    for state in &block.states {
        for (index, chain) in state.transitions.iter().enumerate() {
            for (arm, transition) in chain.arms.iter().enumerate() {
                items.push((format!("{}_{index}_{arm}", state.name.text), transition));
            }
        }
    }
    items
}

fn transition_id(block: &Block, arm: &Transition, from_any: bool) -> String {
    transitions(block)
        .into_iter()
        .find(|(_, transition)| std::ptr::eq(*transition, arm))
        .map(|(id, _)| id)
        .unwrap_or_else(|| {
            if from_any {
                "Any_0_0".into()
            } else {
                "State_0_0".into()
            }
        })
}

fn check_targets(block: &Block, chains: &[TransitionChain]) -> Result<(), Diagnostic> {
    let names: BTreeSet<_> = block
        .states
        .iter()
        .map(|state| state.name.text.as_str())
        .collect();
    for chain in chains {
        for arm in &chain.arms {
            if !names.contains(arm.target.text.as_str()) {
                return Err(Diagnostic::new(
                    "E0101",
                    arm.target.span,
                    format!("unknown state '{}'", arm.target.text),
                ));
            }
        }
    }
    Ok(())
}

fn check_reachable(block: &Block, initial: &str) -> Result<(), Diagnostic> {
    let mut seen = BTreeSet::from([initial.to_owned()]);
    let mut pending = vec![initial.to_owned()];
    while let Some(name) = pending.pop() {
        let mut targets = Vec::new();
        if let Some(state) = block.states.iter().find(|state| state.name.text == name) {
            for chain in &state.transitions {
                targets.extend(chain.arms.iter().map(|arm| arm.target.text.clone()));
            }
        }
        for chain in &block.any_transitions {
            for arm in &chain.arms {
                if arm.target.text != name {
                    targets.push(arm.target.text.clone());
                }
            }
        }
        for target in targets {
            if seen.insert(target.clone()) {
                pending.push(target);
            }
        }
    }
    for state in &block.states {
        if !seen.contains(&state.name.text) {
            return Err(Diagnostic::new(
                "E0221",
                state.name.span,
                format!(
                    "state '{}' cannot be reached from the initial state",
                    state.name.text
                ),
            ));
        }
    }
    Ok(())
}

fn check_after_guards(chains: &[TransitionChain]) -> Result<(), Diagnostic> {
    for chain in chains {
        for arm in &chain.arms {
            check_after_shape(&arm.guard)?;
        }
    }
    Ok(())
}

fn check_after_shape(expr: &Expr) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExprKind::After(duration) => match strip(duration) {
            ExprKind::Duration(ns) if *ns > 0 => Ok(()),
            _ => Err(Diagnostic::new(
                "E0221",
                expr.span,
                "`after` needs a positive duration, such as `after 90 s`",
            )),
        },
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            check_after_shape(inner)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            check_after_shape(base)?;
            check_after_shape(index)
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            items.iter().try_for_each(check_after_shape)
        }
        ExprKind::Matrix(rows) => rows.iter().flatten().try_for_each(check_after_shape),
        ExprKind::Call(_, arguments) => arguments
            .iter()
            .try_for_each(|(_, value)| check_after_shape(value)),
        _ => Ok(()),
    }
}

fn check_after_expr(expr: &Expr, period_ns: i64) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExprKind::After(duration) => {
            let ExprKind::Duration(ns) = strip(duration) else {
                return Err(Diagnostic::new(
                    "E0221",
                    expr.span,
                    "`after` needs a positive duration, such as `after 90 s`",
                ));
            };
            if period_ns <= 0 || ns % period_ns != 0 {
                return Err(Diagnostic::new(
                    "E0221",
                    expr.span,
                    "an `after` duration must be a whole number of periods",
                ));
            }
            Ok(())
        }
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            check_after_expr(inner, period_ns)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            check_after_expr(base, period_ns)?;
            check_after_expr(index, period_ns)
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => items
            .iter()
            .try_for_each(|item| check_after_expr(item, period_ns)),
        ExprKind::Matrix(rows) => rows
            .iter()
            .flatten()
            .try_for_each(|item| check_after_expr(item, period_ns)),
        ExprKind::Call(_, arguments) => arguments
            .iter()
            .try_for_each(|(_, value)| check_after_expr(value, period_ns)),
        _ => Ok(()),
    }
}

fn check_chain_overlap(
    chains: &[TransitionChain],
    warnings: &mut Vec<Diagnostic>,
) -> Result<(), Diagnostic> {
    for chain in chains {
        check_chain_reachability(chain, warnings)?;
    }
    let mut items = Vec::new();
    for (chain_index, chain) in chains.iter().enumerate() {
        for arm in &chain.arms {
            items.push((chain_index, arm));
        }
    }
    for (i, (left_chain, left)) in items.iter().enumerate() {
        for (right_chain, right) in items.iter().skip(i + 1) {
            if left_chain == right_chain {
                continue;
            }
            match overlap(&left.guard, &right.guard) {
                Overlap::Yes(example) => {
                    return Err(Diagnostic::new(
                        "E0221",
                        right.span,
                        format!(
                            "transitions to '{}' and '{}' can both be true{example}",
                            left.target.text, right.target.text
                        ),
                    ));
                }
                Overlap::Unknown => warnings.push(Diagnostic::warning(
                    "W0221",
                    right.span,
                    format!(
                        "cannot decide whether transitions to '{}' and '{}' overlap; join them with `else`",
                        left.target.text, right.target.text
                    ),
                )),
                Overlap::No => {}
            }
        }
    }
    Ok(())
}

fn check_chain_reachability(
    chain: &TransitionChain,
    warnings: &mut Vec<Diagnostic>,
) -> Result<(), Diagnostic> {
    let mut previous: Vec<&Expr> = Vec::new();
    for arm in &chain.arms {
        match always(&arm.guard) {
            Truth::False => warnings.push(Diagnostic::warning(
                "W0221",
                arm.span,
                "this guard is always false; the transition never fires",
            )),
            Truth::Unknown | Truth::True => {}
        }
        if !previous.is_empty() {
            match reachable_after(&previous, &arm.guard) {
                Truth::False => warnings.push(Diagnostic::warning(
                    "W0221",
                    arm.span,
                    "this `else` branch can never be reached",
                )),
                Truth::Unknown | Truth::True => {}
            }
        }
        previous.push(&arm.guard);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Truth {
    True,
    False,
    Unknown,
}

enum Overlap {
    Yes(String),
    No,
    Unknown,
}

fn always(expr: &Expr) -> Truth {
    match sample_space(expr) {
        None => Truth::Unknown,
        Some(space) => {
            let mut saw_true = false;
            let mut saw_false = false;
            for assignment in space {
                match eval_guard(expr, &assignment) {
                    Some(true) => saw_true = true,
                    Some(false) => saw_false = true,
                    None => return Truth::Unknown,
                }
            }
            match (saw_true, saw_false) {
                (true, false) => Truth::True,
                (false, true) => Truth::False,
                _ => Truth::Unknown,
            }
        }
    }
}

fn reachable_after(previous: &[&Expr], guard: &Expr) -> Truth {
    let mut exprs = previous.to_vec();
    exprs.push(guard);
    let Some(space) = sample_space_many(&exprs) else {
        return Truth::Unknown;
    };
    for assignment in space {
        let blocked = previous
            .iter()
            .any(|expr| eval_guard(expr, &assignment) == Some(true));
        if !blocked {
            match eval_guard(guard, &assignment) {
                Some(true) => return Truth::True,
                Some(false) => {}
                None => return Truth::Unknown,
            }
        }
    }
    Truth::False
}

fn overlap(left: &Expr, right: &Expr) -> Overlap {
    let Some(space) = sample_space_many(&[left, right]) else {
        return Overlap::Unknown;
    };
    for assignment in space {
        match (
            eval_guard(left, &assignment),
            eval_guard(right, &assignment),
        ) {
            (Some(true), Some(true)) => {
                return Overlap::Yes(format!(" when {}", format_assignment(&assignment)));
            }
            (Some(_), Some(_)) => {}
            _ => return Overlap::Unknown,
        }
    }
    Overlap::No
}

#[derive(Clone, Debug)]
enum Value {
    Bool(bool),
    I64(i64),
    F64(f64),
    Duration(i64),
    Enum(String),
}

fn sample_space(expr: &Expr) -> Option<Vec<BTreeMap<String, Value>>> {
    sample_space_many(&[expr])
}

fn sample_space_many(exprs: &[&Expr]) -> Option<Vec<BTreeMap<String, Value>>> {
    let mut vars = BTreeMap::<String, VarKind>::new();
    for expr in exprs {
        collect_vars(expr, &mut vars)?;
    }
    let mut space = vec![BTreeMap::new()];
    for (name, kind) in vars {
        let values = kind.values();
        if space.len().saturating_mul(values.len()) > 4096 {
            return None;
        }
        let mut next = Vec::new();
        for assignment in &space {
            for value in &values {
                let mut copy = assignment.clone();
                copy.insert(name.clone(), value.clone());
                next.push(copy);
            }
        }
        space = next;
    }
    Some(space)
}

enum VarKind {
    Bool,
    Enum(Vec<String>),
    Number(Vec<f64>),
    After(Vec<i64>),
}

impl VarKind {
    fn values(&self) -> Vec<Value> {
        match self {
            Self::Bool => vec![Value::Bool(false), Value::Bool(true)],
            Self::Enum(variants) => {
                let mut values: Vec<_> = variants.iter().cloned().map(Value::Enum).collect();
                values.push(Value::Enum("__other__".into()));
                values
            }
            Self::Number(points) => number_samples(points).into_iter().map(Value::F64).collect(),
            Self::After(points) => after_samples(points)
                .into_iter()
                .map(Value::Duration)
                .collect(),
        }
    }
}

fn collect_vars(expr: &Expr, vars: &mut BTreeMap<String, VarKind>) -> Option<()> {
    match &expr.kind {
        ExprKind::Bool(_) | ExprKind::Duration(_) | ExprKind::I64(_) | ExprKind::F64(_) => Some(()),
        ExprKind::Name(name) => {
            vars.entry(name.text.clone()).or_insert(VarKind::Bool);
            Some(())
        }
        ExprKind::After(duration) => {
            let ExprKind::Duration(ns) = strip(duration) else {
                return None;
            };
            match vars
                .entry("after".into())
                .or_insert(VarKind::After(vec![0]))
            {
                VarKind::After(points) => {
                    points.push(*ns);
                    points.sort();
                    points.dedup();
                }
                _ => return None,
            }
            Some(())
        }
        ExprKind::Unary(Unary::Not, inner) => collect_vars(inner, vars),
        ExprKind::Binary(Binary::And | Binary::Or, left, right) => {
            collect_vars(left, vars)?;
            collect_vars(right, vars)
        }
        ExprKind::Binary(
            Binary::Eq | Binary::Ne | Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge,
            left,
            right,
        ) => collect_compare(left, right, vars),
        ExprKind::Unit(inner, _) => collect_vars(inner, vars),
        _ => None,
    }
}

fn collect_compare(left: &Expr, right: &Expr, vars: &mut BTreeMap<String, VarKind>) -> Option<()> {
    if let (Some(name), Some(variant)) = (path_name(left), enum_variant(right)) {
        insert_enum(vars, name, variant);
        return Some(());
    }
    if let (Some(variant), Some(name)) = (enum_variant(left), path_name(right)) {
        insert_enum(vars, name, variant);
        return Some(());
    }
    if let (Some(name), Some(number)) = (path_name(left), number(right)) {
        insert_number(vars, name, number);
        return Some(());
    }
    if let (Some(number), Some(name)) = (number(left), path_name(right)) {
        insert_number(vars, name, number);
        return Some(());
    }
    if matches!(strip(left), ExprKind::Bool(_)) && path_name(right).is_some()
        || matches!(strip(right), ExprKind::Bool(_)) && path_name(left).is_some()
    {
        if let Some(name) = path_name(left).or_else(|| path_name(right)) {
            vars.entry(name).or_insert(VarKind::Bool);
            return Some(());
        }
    }
    None
}

fn insert_enum(vars: &mut BTreeMap<String, VarKind>, name: String, variant: String) {
    match vars.entry(name).or_insert(VarKind::Enum(Vec::new())) {
        VarKind::Enum(variants) => {
            if !variants.contains(&variant) {
                variants.push(variant);
            }
        }
        slot => *slot = VarKind::Enum(vec![variant]),
    }
}

fn insert_number(vars: &mut BTreeMap<String, VarKind>, name: String, number: f64) {
    match vars.entry(name).or_insert(VarKind::Number(Vec::new())) {
        VarKind::Number(points) => {
            points.push(number);
            points.sort_by(|a, b| a.partial_cmp(b).unwrap());
            points.dedup();
        }
        slot => *slot = VarKind::Number(vec![number]),
    }
}

fn eval_guard(expr: &Expr, assignment: &BTreeMap<String, Value>) -> Option<bool> {
    match &expr.kind {
        ExprKind::Bool(value) => Some(*value),
        ExprKind::Name(name) => match assignment.get(&name.text) {
            Some(Value::Bool(value)) => Some(*value),
            _ => None,
        },
        ExprKind::After(duration) => {
            let ExprKind::Duration(need) = strip(duration) else {
                return None;
            };
            match assignment.get("after") {
                Some(Value::Duration(have)) => Some(*have >= *need),
                _ => None,
            }
        }
        ExprKind::Unary(Unary::Not, inner) => eval_guard(inner, assignment).map(|value| !value),
        ExprKind::Binary(Binary::And, left, right) => {
            Some(eval_guard(left, assignment)? && eval_guard(right, assignment)?)
        }
        ExprKind::Binary(Binary::Or, left, right) => {
            Some(eval_guard(left, assignment)? || eval_guard(right, assignment)?)
        }
        ExprKind::Binary(op, left, right) => eval_compare(*op, left, right, assignment),
        ExprKind::Unit(inner, _) => eval_guard(inner, assignment),
        _ => None,
    }
}

fn eval_compare(
    op: Binary,
    left: &Expr,
    right: &Expr,
    assignment: &BTreeMap<String, Value>,
) -> Option<bool> {
    let left = eval_value(left, assignment)?;
    let right = eval_value(right, assignment)?;
    match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => match op {
            Binary::Eq => Some(a == b),
            Binary::Ne => Some(a != b),
            _ => None,
        },
        (Value::Enum(a), Value::Enum(b)) => match op {
            Binary::Eq => Some(a == b),
            Binary::Ne => Some(a != b),
            _ => None,
        },
        (Value::F64(a), Value::F64(b)) => compare_num(op, a, b),
        (Value::I64(a), Value::F64(b)) => compare_num(op, a as f64, b),
        (Value::F64(a), Value::I64(b)) => compare_num(op, a, b as f64),
        (Value::I64(a), Value::I64(b)) => compare_num(op, a as f64, b as f64),
        (Value::Duration(a), Value::Duration(b)) => compare_num(op, a as f64, b as f64),
        _ => None,
    }
}

fn compare_num(op: Binary, left: f64, right: f64) -> Option<bool> {
    Some(match op {
        Binary::Eq => left == right,
        Binary::Ne => left != right,
        Binary::Lt => left < right,
        Binary::Le => left <= right,
        Binary::Gt => left > right,
        Binary::Ge => left >= right,
        _ => return None,
    })
}

fn eval_value(expr: &Expr, assignment: &BTreeMap<String, Value>) -> Option<Value> {
    match strip(expr) {
        ExprKind::Bool(value) => Some(Value::Bool(*value)),
        ExprKind::I64(value) => Some(Value::I64(*value)),
        ExprKind::F64(value) => Some(Value::F64(*value)),
        ExprKind::Duration(value) => Some(Value::Duration(*value)),
        ExprKind::Name(name) => assignment.get(&name.text).cloned(),
        ExprKind::Field(_, _) => path_name(expr).and_then(|name| assignment.get(&name).cloned()),
        _ => enum_variant(expr).map(Value::Enum),
    }
}

fn format_assignment(assignment: &BTreeMap<String, Value>) -> String {
    assignment
        .iter()
        .map(|(name, value)| match value {
            Value::Bool(value) => format!("{name} = {value}"),
            Value::I64(value) => format!("{name} = {value}"),
            Value::F64(value) => format!("{name} = {value}"),
            Value::Duration(value) => format!("{name} = {value} ns"),
            Value::Enum(value) => format!("{name} = {value}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn path_name(expr: &Expr) -> Option<String> {
    expr.path().map(|name| name.text)
}

fn enum_variant(expr: &Expr) -> Option<String> {
    path_name(expr).filter(|name| name.contains('.'))
}

fn number(expr: &Expr) -> Option<f64> {
    match strip(expr) {
        ExprKind::I64(value) => Some(*value as f64),
        ExprKind::F64(value) => Some(*value),
        ExprKind::Duration(value) => Some(*value as f64),
        ExprKind::Unary(Unary::Neg, inner) => number(inner).map(|value| -value),
        _ => None,
    }
}

fn strip(expr: &Expr) -> &ExprKind {
    match &expr.kind {
        ExprKind::Unit(inner, _) => strip(inner),
        kind => kind,
    }
}

fn number_samples(points: &[f64]) -> Vec<f64> {
    if points.is_empty() {
        return vec![0.0];
    }
    let mut samples = Vec::new();
    samples.push(points[0] - 1.0);
    for window in points.windows(2) {
        samples.push(window[0]);
        samples.push((window[0] + window[1]) / 2.0);
    }
    samples.push(*points.last().unwrap());
    samples.push(points.last().unwrap() + 1.0);
    samples
}

fn after_samples(points: &[i64]) -> Vec<i64> {
    let mut samples = vec![0];
    for point in points {
        if *point > 0 {
            samples.push(point - 1);
        }
        samples.push(*point);
        samples.push(point + 1);
    }
    samples.sort();
    samples.dedup();
    samples
}

fn guard_name(id: &str) -> String {
    format!("guard_{id}")
}

fn ident(text: &str, span: Span) -> Name {
    Name {
        text: text.into(),
        span,
    }
}

fn named(text: &str, span: Span) -> TypeRef {
    TypeRef::Named(ident(text, span))
}

fn name_expr(text: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Name(ident(text, span)),
        span,
    }
}

fn variant(ty: &str, variant: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Call(ident(&format!("{ty}.{variant}"), span), Vec::new()),
        span,
    }
}

fn assign(name: &str, value: Expr, span: Span) -> Stmt {
    Stmt::Assign(vec![ident(name, span)], value)
}

fn unary_not(expr: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Unary(Unary::Not, Box::new(expr)),
        span,
    }
}
