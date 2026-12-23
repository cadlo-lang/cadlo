use crate::project::Project;
use crate::syntax::{
    Binary, Block, Diagnostic, Expr, ExprKind, Function, Instance, Name, Scope, Span, Stmt,
    TypeRef, Unary,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub fn specialize(project: &mut Project) -> Result<(), Diagnostic> {
    let config = load_config_types(&project.root)?;
    for file in 0..project.sources.len() {
        specialize_scope(project, file, None, &config)?;
        let modules = project.sources[file]
            .ast
            .modules
            .iter()
            .map(|module| module.name.text.clone())
            .collect::<Vec<_>>();
        for module in modules {
            specialize_scope(project, file, Some(module), &config)?;
        }
    }
    specialize_functions(project)?;
    apply_type_maps(project, &config);
    Ok(())
}

fn specialize_scope(
    project: &mut Project,
    file: usize,
    module: Option<String>,
    config: &BTreeMap<String, TypeRef>,
) -> Result<(), Diagnostic> {
    lower_export_usages(project, file, module.as_deref(), config)?;
    // The usages to specialize: those of concrete blocks and tests first, then, as each generic
    // block is instantiated, those of the new copy.
    let mut pending = Vec::new();
    {
        let scope = scope(project, file, module.as_deref());
        for block in scope
            .blocks
            .iter()
            .filter(|block| block.type_params.is_empty())
        {
            for instance in &block.instances {
                pending.push((block.name.text.clone(), instance.clone()));
            }
        }
        for (index, test) in scope.tests.iter().enumerate() {
            for item in &test.items {
                if let crate::syntax::TestItem::Instance(instance) = item {
                    pending.push((format!("__cadlo_test_{index}"), instance.clone()));
                }
            }
        }
    }
    let mut next = 0;
    while next < pending.len() {
        let (owner, instance) = pending[next].clone();
        next += 1;
        let Some(target) = find_block(project, file, module.as_deref(), &instance.ty) else {
            continue;
        };
        if target.type_params.is_empty() {
            if !instance.type_args.is_empty() {
                return Err(Diagnostic::new(
                    "E0222",
                    instance.span,
                    format!("block '{}' takes no type arguments", target.name.text),
                ));
            }
            continue;
        }
        let args = resolve_args(&target, &instance, config)?;
        let name = specialized_name(&target.name.text, &args);
        let exists = scope(project, file, module.as_deref())
            .blocks
            .iter()
            .any(|block| block.name.text == name);
        if !exists {
            let block = instantiate(&target, &args, &name)?;
            for inner in &block.instances {
                pending.push((name.clone(), inner.clone()));
            }
            scope_mut(project, file, module.as_deref())
                .blocks
                .push(block);
        }
        rewrite_instance(
            project,
            file,
            module.as_deref(),
            &owner,
            &instance.name.text,
            &name,
        );
    }
    let scope = scope_mut(project, file, module.as_deref());
    let public_generics = scope
        .blocks
        .iter()
        .filter(|block| {
            !block.type_params.is_empty()
                && scope.public.iter().any(|name| name.text == block.name.text)
        })
        .cloned()
        .collect::<Vec<_>>();
    scope.blocks.retain(|block| block.type_params.is_empty());
    for generic in public_generics {
        if scope
            .blocks
            .iter()
            .any(|existing| existing.name.text == generic.name.text)
        {
            continue;
        }
        let args = generic
            .type_params
            .iter()
            .map(|param| {
                param.default.clone().unwrap_or_else(|| {
                    TypeRef::Named(Name {
                        text: "F64".into(),
                        span: param.name.span,
                    })
                })
            })
            .collect::<Vec<_>>();
        if let Ok(block) = instantiate(&generic, &args, &generic.name.text) {
            scope.blocks.push(block);
        }
    }
    Ok(())
}

/// `export block controller: Controller<F32>(kp = 2.0) every 1 ms` becomes a block named
/// `controller`: a copy of `Controller` with its type parameters bound and the parameter bindings
/// as defaults. Everything after this pass sees the export as a plain concrete block of that name,
/// so the entry point, the controller protocol and the emitted Rust all use the usage name.
fn lower_export_usages(
    project: &mut Project,
    file: usize,
    module: Option<&str>,
    config: &BTreeMap<String, TypeRef>,
) -> Result<(), Diagnostic> {
    let exports = scope(project, file, module).exports.clone();
    let mut lowered = Vec::new();
    for mut export in exports {
        let same_name = export.ty.text == export.name.text;
        let generic_target = scope(project, file, module)
            .blocks
            .iter()
            .any(|block| block.name.text == export.ty.text && !block.type_params.is_empty());
        let plain = same_name
            && export.type_args.is_empty()
            && export.arguments.is_empty()
            && !generic_target;
        if plain {
            lowered.push(export);
            continue;
        }
        let existing = &scope(project, file, module).blocks;
        if !(same_name && generic_target)
            && existing
                .iter()
                .any(|block| block.name.text == export.name.text)
        {
            return Err(Diagnostic::new(
                "E0101",
                export.name.span,
                format!(
                    "'{}' is already a block definition; name the export differently",
                    export.name.text
                ),
            ));
        }
        let Some(target) = existing
            .iter()
            .find(|block| block.name.text == export.ty.text)
            .cloned()
        else {
            return Err(Diagnostic::new(
                "E0101",
                export.ty.span,
                format!(
                    "unknown block definition '{}'; an exported block is defined in the same file or module",
                    export.ty.text
                ),
            ));
        };
        let mut block = if target.type_params.is_empty() {
            if !export.type_args.is_empty() {
                return Err(Diagnostic::new(
                    "E0222",
                    export.span,
                    format!("block '{}' takes no type arguments", target.name.text),
                ));
            }
            let mut block = target.clone();
            block.name = export.name.clone();
            block
        } else {
            let instance = Instance {
                name: export.name.clone(),
                ty: export.ty.clone(),
                type_args: export.type_args.clone(),
                arguments: Vec::new(),
                span: export.span,
            };
            let mut args = resolve_args(&target, &instance, config)?;
            // A type bound outside the source (`[types]` in Cadlo.toml, `compare --types`)
            // replaces the exported usage's argument for the parameter of that name.
            for (param, arg) in target.type_params.iter().zip(&mut args) {
                if let Some(ty) = config.get(&param.name.text) {
                    check_bound(param.bound.text.as_str(), ty, export.span)?;
                    *arg = ty.clone();
                }
            }
            let mut block = instantiate(&target, &args, &export.name.text)?;
            block.name = export.name.clone();
            block
        };
        for (label, value) in &export.arguments {
            let Some(label) = label else {
                return Err(Diagnostic::new(
                    "E0214",
                    value.span,
                    "bind a block parameter by name, such as `kp = 2.0`",
                ));
            };
            let Some(param) = block
                .params
                .iter_mut()
                .find(|param| param.name.text == label.text)
            else {
                return Err(Diagnostic::new(
                    "E0101",
                    label.span,
                    format!(
                        "block '{}' has no parameter '{}'",
                        target.name.text, label.text
                    ),
                ));
            };
            param.default = Some(value.clone());
        }
        let blocks = &mut scope_mut(project, file, module).blocks;
        if same_name && generic_target {
            blocks.retain(|existing| existing.name.text != export.name.text);
        }
        blocks.push(block);
        export.ty = export.name.clone();
        export.type_args.clear();
        export.arguments.clear();
        lowered.push(export);
    }
    scope_mut(project, file, module).exports = lowered;
    Ok(())
}

fn resolve_args(
    target: &Block,
    instance: &Instance,
    maps: &BTreeMap<String, TypeRef>,
) -> Result<Vec<TypeRef>, Diagnostic> {
    let mut args = instance.type_args.clone();
    let given = args.len();
    if given <= target.type_params.len() {
        for param in &target.type_params[given..] {
            let value = param
                .default
                .clone()
                .or_else(|| infer_block_arg(target, instance, &param.name.text))
                .or_else(|| (given == 0).then(|| named("F64", instance.span)));
            match value {
                Some(value) => args.push(value),
                None => break,
            }
        }
    }
    if args.len() != target.type_params.len() {
        return Err(Diagnostic::new(
            "E0222",
            instance.span,
            format!(
                "block '{}' expects {} type argument{}",
                target.name.text,
                target.type_params.len(),
                if target.type_params.len() == 1 {
                    ""
                } else {
                    "s"
                }
            ),
        ));
    }
    let mut resolved = Vec::new();
    for (param, arg) in target.type_params.iter().zip(args) {
        let arg = resolve_map(arg, maps);
        check_bound(param.bound.text.as_str(), &arg, instance.span)?;
        resolved.push(arg);
    }
    Ok(resolved)
}

fn resolve_map(ty: TypeRef, maps: &BTreeMap<String, TypeRef>) -> TypeRef {
    match ty {
        TypeRef::Named(name) => maps
            .get(&name.text)
            .cloned()
            .unwrap_or(TypeRef::Named(name)),
        TypeRef::Apply(name, args) => TypeRef::Apply(
            name,
            args.into_iter().map(|arg| resolve_map(arg, maps)).collect(),
        ),
        TypeRef::Tuple(items) => TypeRef::Tuple(
            items
                .into_iter()
                .map(|item| resolve_map(item, maps))
                .collect(),
        ),
        TypeRef::Vector(item, size) => TypeRef::Vector(Box::new(resolve_map(*item, maps)), size),
        TypeRef::Matrix(item, rows, cols) => {
            TypeRef::Matrix(Box::new(resolve_map(*item, maps)), rows, cols)
        }
        TypeRef::List(item) => TypeRef::List(Box::new(resolve_map(*item, maps))),
        TypeRef::Fixed { word, frac, span } => TypeRef::Fixed { word, frac, span },
    }
}

fn check_bound(bound: &str, arg: &TypeRef, span: Span) -> Result<(), Diagnostic> {
    if bound.is_empty() {
        return match arg {
            TypeRef::Named(name)
                if matches!(
                    name.text.as_str(),
                    "Bool" | "I64" | "F32" | "F64" | "Duration" | "Instant"
                ) =>
            {
                Ok(())
            }
            TypeRef::Fixed { word, frac, span } => {
                if crate::fixed::Format::new(&word.text, *frac).is_some() {
                    Ok(())
                } else {
                    Err(Diagnostic::new(
                        "E0222",
                        *span,
                        format!("invalid fixed-point type Fixed<{}, {frac}>", word.text),
                    ))
                }
            }
            TypeRef::Named(name) => Err(Diagnostic::new(
                "E0222",
                name.span,
                format!(
                    "type '{}' cannot be used as a block type argument",
                    name.text
                ),
            )),
            _ => Err(Diagnostic::new(
                "E0222",
                span,
                "a type argument must be a scalar type",
            )),
        };
    }
    if bound != "Real" {
        return Err(Diagnostic::new(
            "E0222",
            span,
            format!("unknown type bound '{bound}'"),
        ));
    }
    match arg {
        TypeRef::Named(name) if matches!(name.text.as_str(), "F32" | "F64" | "I64") => Ok(()),
        TypeRef::Fixed { word, frac, span } => {
            if crate::fixed::Format::new(&word.text, *frac).is_some() {
                Ok(())
            } else {
                Err(Diagnostic::new(
                    "E0222",
                    *span,
                    format!("invalid fixed-point type Fixed<{}, {frac}>", word.text),
                ))
            }
        }
        TypeRef::Named(name) => Err(Diagnostic::new(
            "E0222",
            name.span,
            format!("type '{}' does not implement Real", name.text),
        )),
        _ => Err(Diagnostic::new(
            "E0222",
            span,
            "a Real type argument must be F32, F64, I64, or Fixed",
        )),
    }
}

fn instantiate(block: &Block, args: &[TypeRef], name: &str) -> Result<Block, Diagnostic> {
    let mut map = BTreeMap::new();
    for (param, arg) in block.type_params.iter().zip(args) {
        map.insert(param.name.text.clone(), arg.clone());
    }
    let mut block = block.clone();
    block.name.text = name.into();
    block.type_bindings = block
        .type_params
        .iter()
        .zip(args)
        .map(|(param, arg)| (param.name.text.clone(), arg.text()))
        .collect();
    block.type_params.clear();
    subst_block(&mut block, &map);
    Ok(block)
}

fn specialized_name(base: &str, args: &[TypeRef]) -> String {
    let mut name = base.to_owned();
    for arg in args {
        name.push('_');
        name.push_str(&type_label(arg));
    }
    name
}

fn type_label(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Fixed { word, frac, .. } => format!("Fixed_{}_{frac}", word.text),
        TypeRef::Named(name) => name.text.replace('.', "_"),
        TypeRef::Apply(name, args) => {
            let mut text = name.text.replace('.', "_");
            for arg in args {
                text.push('_');
                text.push_str(&type_label(arg));
            }
            text
        }
        TypeRef::Tuple(_) | TypeRef::Vector(_, _) | TypeRef::Matrix(_, _, _) | TypeRef::List(_) => {
            "T".into()
        }
    }
}

fn subst_block(block: &mut Block, map: &BTreeMap<String, TypeRef>) {
    for port in block
        .params
        .iter_mut()
        .chain(&mut block.calibrations)
        .chain(&mut block.inputs)
        .chain(&mut block.outputs)
        .chain(&mut block.vars)
    {
        subst_type(&mut port.ty, map);
        if let Some((low, high)) = &mut port.range {
            subst_expr(low, map);
            subst_expr(high, map);
        }
        if let Some(default) = &mut port.default {
            subst_expr(default, map);
        }
    }
    for instance in &mut block.instances {
        for ty in &mut instance.type_args {
            subst_type(ty, map);
        }
        for (_, value) in &mut instance.arguments {
            subst_expr(value, map);
        }
    }
    if let Some(init) = &mut block.init {
        subst_stmts(init, map);
    }
    if let Some(step) = &mut block.step {
        subst_stmts(step, map);
    }
    for state in &mut block.states {
        for body in [&mut state.entry, &mut state.during, &mut state.exit]
            .into_iter()
            .flatten()
        {
            subst_stmts(body, map);
        }
        for chain in &mut state.transitions {
            for arm in &mut chain.arms {
                subst_expr(&mut arm.guard, map);
                subst_stmts(&mut arm.action, map);
            }
        }
    }
    for chain in &mut block.any_transitions {
        for arm in &mut chain.arms {
            subst_expr(&mut arm.guard, map);
            subst_stmts(&mut arm.action, map);
        }
    }
}

fn subst_type(ty: &mut TypeRef, map: &BTreeMap<String, TypeRef>) {
    match ty {
        TypeRef::Named(name) => {
            if let Some(found) = map.get(&name.text) {
                *ty = found.clone();
            }
        }
        TypeRef::Apply(_, args) | TypeRef::Tuple(args) => {
            for arg in args {
                subst_type(arg, map);
            }
        }
        TypeRef::Vector(item, _) | TypeRef::Matrix(item, _, _) | TypeRef::List(item) => {
            subst_type(item, map)
        }
        TypeRef::Fixed { .. } => {}
    }
}

fn subst_stmts(statements: &mut [Stmt], map: &BTreeMap<String, TypeRef>) {
    for statement in statements {
        match statement {
            Stmt::Assign(_, value)
            | Stmt::Evaluate(value)
            | Stmt::Return(value)
            | Stmt::Assert(value) => subst_expr(value, map),
            Stmt::For {
                first, last, body, ..
            } => {
                subst_expr(first, map);
                subst_expr(last, map);
                subst_stmts(body, map);
            }
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    subst_expr(condition, map);
                    subst_stmts(body, map);
                }
                subst_stmts(otherwise, map);
            }
            Stmt::Match { value, arms } => {
                subst_expr(value, map);
                for arm in arms {
                    subst_stmts(&mut arm.body, map);
                }
            }
        }
    }
}

fn subst_expr(expr: &mut Expr, map: &BTreeMap<String, TypeRef>) {
    match &mut expr.kind {
        ExprKind::Call(name, arguments) => {
            if let Some(TypeRef::Named(ty)) = map.get(&name.text) {
                name.text = ty.text.clone();
            }
            for (_, value) in arguments {
                subst_expr(value, map);
            }
        }
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            subst_expr(inner, map)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            subst_expr(base, map);
            subst_expr(index, map);
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            for item in items {
                subst_expr(item, map);
            }
        }
        ExprKind::Matrix(rows) => {
            for item in rows.iter_mut().flatten() {
                subst_expr(item, map);
            }
        }
        ExprKind::After(inner) => subst_expr(inner, map),
        ExprKind::If(condition, then, otherwise) => {
            subst_expr(condition, map);
            subst_expr(then, map);
            subst_expr(otherwise, map);
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            subst_expr(left, map);
            subst_expr(right, map);
            subst_expr(tolerance, map);
        }
        ExprKind::Convert(ty, inner) => {
            subst_type(ty, map);
            subst_expr(inner, map);
        }
        _ => {}
    }
}

fn specialize_functions(project: &mut Project) -> Result<(), Diagnostic> {
    let mut generics = Vec::new();
    for (file, source) in project.sources.iter().enumerate() {
        for function in &source.ast.root.functions {
            if !function.type_params.is_empty() {
                generics.push((file, None::<String>, function.clone()));
            }
        }
        for module in &source.ast.modules {
            for function in &module.scope.functions {
                if !function.type_params.is_empty() {
                    generics.push((file, Some(module.name.text.clone()), function.clone()));
                }
            }
        }
    }
    if generics.is_empty() {
        return Ok(());
    }
    let mut created = Vec::new();
    let mut added = 0;
    loop {
        for file in 0..project.sources.len() {
            collect_function_instances(project, file, None, &generics, &mut created)?;
            let modules = project.sources[file]
                .ast
                .modules
                .iter()
                .map(|module| module.name.text.clone())
                .collect::<Vec<_>>();
            for module in modules {
                collect_function_instances(project, file, Some(module), &generics, &mut created)?;
            }
        }
        if created.len() == added {
            break;
        }
        for (file, module, function) in &created[added..] {
            let scope = scope_mut(project, *file, module.as_deref());
            if !scope
                .functions
                .iter()
                .any(|existing| existing.name.text == function.name.text)
            {
                scope.functions.push(function.clone());
            }
        }
        added = created.len();
    }
    for (file, source) in project.sources.iter_mut().enumerate() {
        publish_specialized_functions(&mut source.ast.root, file, None, &created);
        source
            .ast
            .root
            .functions
            .retain(|function| function.type_params.is_empty());
        for module in &mut source.ast.modules {
            let module_name = module.name.text.clone();
            publish_specialized_functions(
                &mut module.scope,
                file,
                Some(module_name.as_str()),
                &created,
            );
            module
                .scope
                .functions
                .retain(|function| function.type_params.is_empty());
        }
    }
    Ok(())
}

fn publish_specialized_functions(
    scope: &mut Scope,
    file: usize,
    module: Option<&str>,
    created: &[(usize, Option<String>, Function)],
) {
    let generics = scope
        .functions
        .iter()
        .filter(|function| !function.type_params.is_empty())
        .map(|function| function.name.text.clone())
        .collect::<Vec<_>>();
    if generics.is_empty() {
        return;
    }
    let mut published = Vec::new();
    for name in &scope.public {
        if !generics.iter().any(|generic| generic == &name.text) {
            continue;
        }
        for (created_file, created_module, function) in created {
            if *created_file == file
                && created_module.as_deref() == module
                && function.name.text.starts_with(&format!("{}_", name.text))
            {
                published.push(Name {
                    text: function.name.text.clone(),
                    span: name.span,
                });
            }
        }
    }
    scope
        .public
        .retain(|name| !generics.iter().any(|generic| generic == &name.text));
    scope.public.extend(published);
}

fn collect_function_instances(
    project: &mut Project,
    file: usize,
    module: Option<String>,
    generics: &[(usize, Option<String>, Function)],
    created: &mut Vec<(usize, Option<String>, Function)>,
) -> Result<(), Diagnostic> {
    let mut env = BTreeMap::new();
    let known = function_results(project);
    let functions = scope(project, file, module.as_deref()).functions.clone();
    for function in &functions {
        if !function.type_params.is_empty() {
            continue;
        }
        env.clear();
        for (name, ty) in &function.parameters {
            env.insert(name.text.clone(), ty.clone());
        }
        rewrite_function_calls(
            project,
            file,
            module.as_deref(),
            function,
            &mut RewriteCtx {
                generics,
                created,
                known: &known,
            },
            &mut env,
        )?;
    }
    let blocks = scope(project, file, module.as_deref()).blocks.clone();
    for block in blocks {
        env.clear();
        for port in block
            .params
            .iter()
            .chain(&block.calibrations)
            .chain(&block.inputs)
            .chain(&block.outputs)
            .chain(&block.vars)
        {
            env.insert(port.name.text.clone(), port.ty.clone());
        }
        env.insert("dt".into(), block_real_type(&block));
        if let Some(init) = &block.init {
            let init = rewrite_stmts(
                &mut RewriteCtx {
                    generics,
                    created,
                    known: &known,
                },
                init,
                &mut env,
                None,
            )?;
            if let Some(target) = scope_mut(project, file, module.as_deref())
                .blocks
                .iter_mut()
                .find(|item| item.name.text == block.name.text)
            {
                target.init = Some(init);
            }
        }
        if let Some(step) = &block.step {
            let step = rewrite_stmts(
                &mut RewriteCtx {
                    generics,
                    created,
                    known: &known,
                },
                step,
                &mut env,
                None,
            )?;
            if let Some(target) = scope_mut(project, file, module.as_deref())
                .blocks
                .iter_mut()
                .find(|item| item.name.text == block.name.text)
            {
                target.step = Some(step);
            }
        }
    }
    let tests = scope(project, file, module.as_deref()).tests.clone();
    for (index, test) in tests.into_iter().enumerate() {
        env.clear();
        let mut statements = Vec::new();
        for item in &test.items {
            if let crate::syntax::TestItem::Statement(statement) = item {
                statements.push(statement.clone());
            }
        }
        if statements.is_empty() {
            continue;
        }
        let rewritten = rewrite_stmts(
            &mut RewriteCtx {
                generics,
                created,
                known: &known,
            },
            &statements,
            &mut env,
            None,
        )?;
        if let Some(target) = scope_mut(project, file, module.as_deref())
            .tests
            .get_mut(index)
        {
            let mut next = rewritten.into_iter();
            for item in &mut target.items {
                if let crate::syntax::TestItem::Statement(statement) = item {
                    *statement = next.next().expect("rewritten test statement");
                }
            }
        }
    }
    Ok(())
}

fn rewrite_function_calls(
    project: &mut Project,
    file: usize,
    module: Option<&str>,
    function: &Function,
    ctx: &mut RewriteCtx<'_>,
    env: &mut BTreeMap<String, TypeRef>,
) -> Result<(), Diagnostic> {
    let body = rewrite_stmts(ctx, &function.body, env, Some(&function.result))?;
    if let Some(existing) = scope_mut(project, file, module)
        .functions
        .iter_mut()
        .find(|item| item.name.text == function.name.text)
    {
        existing.body = body;
    }
    Ok(())
}

struct RewriteCtx<'a> {
    generics: &'a [(usize, Option<String>, Function)],
    created: &'a mut Vec<(usize, Option<String>, Function)>,
    /// The result types of the project's functions that are not generic, by name.
    known: &'a BTreeMap<String, TypeRef>,
}

impl RewriteCtx<'_> {
    fn calls(&self) -> Calls<'_> {
        Calls {
            known: self.known,
            created: self.created,
        }
    }
}

/// What the result type of a call to a function of the project is: the declared result of a
/// function that is not generic, or of a specialization already made. The name of a call is
/// matched by its last segment, as `Math.clamp_F64` is `clamp_F64`.
struct Calls<'a> {
    known: &'a BTreeMap<String, TypeRef>,
    created: &'a [(usize, Option<String>, Function)],
}

impl Calls<'_> {
    fn none() -> Calls<'static> {
        static EMPTY: BTreeMap<String, TypeRef> = BTreeMap::new();
        Calls {
            known: &EMPTY,
            created: &[],
        }
    }

    fn result(&self, name: &str) -> Option<TypeRef> {
        let member = name.rsplit('.').next().unwrap_or(name);
        self.created
            .iter()
            .find(|(_, _, function)| function.name.text == member)
            .map(|(_, _, function)| function.result.clone())
            .or_else(|| self.known.get(member).cloned())
    }
}

/// The declared result types of the functions that are not generic. A name declared twice with
/// different results is left out rather than guessed.
fn function_results(project: &Project) -> BTreeMap<String, TypeRef> {
    let mut results: BTreeMap<String, Option<TypeRef>> = BTreeMap::new();
    for source in &project.sources {
        let scopes = std::iter::once(&source.ast.root)
            .chain(source.ast.modules.iter().map(|module| &module.scope));
        for scope in scopes {
            for function in scope.functions.iter().filter(|f| f.type_params.is_empty()) {
                let entry = results.entry(function.name.text.clone());
                entry
                    .and_modify(|known| {
                        if known.as_ref().map(TypeRef::text) != Some(function.result.text()) {
                            *known = None;
                        }
                    })
                    .or_insert_with(|| Some(function.result.clone()));
            }
        }
    }
    results
        .into_iter()
        .filter_map(|(name, result)| result.map(|result| (name, result)))
        .collect()
}

fn rewrite_stmts(
    ctx: &mut RewriteCtx<'_>,
    statements: &[Stmt],
    env: &mut BTreeMap<String, TypeRef>,
    result: Option<&TypeRef>,
) -> Result<Vec<Stmt>, Diagnostic> {
    let mut rewritten = Vec::new();
    for statement in statements {
        rewritten.push(rewrite_stmt(ctx, statement, env, result)?);
    }
    Ok(rewritten)
}

fn rewrite_stmt(
    ctx: &mut RewriteCtx<'_>,
    statement: &Stmt,
    env: &mut BTreeMap<String, TypeRef>,
    result: Option<&TypeRef>,
) -> Result<Stmt, Diagnostic> {
    Ok(match statement {
        Stmt::Assign(names, value) => {
            let expected = names.first().and_then(|name| env.get(&name.text)).cloned();
            let value = rewrite_expr(ctx, value, env, expected.as_ref())?;
            if let [name] = names.as_slice() {
                if let Some(ty) = infer_expr(&value, env, &ctx.calls()) {
                    env.insert(name.text.clone(), ty);
                }
            }
            Stmt::Assign(names.clone(), value)
        }
        Stmt::Evaluate(value) => Stmt::Evaluate(rewrite_expr(ctx, value, env, None)?),
        Stmt::Return(value) => Stmt::Return(rewrite_expr(ctx, value, env, result)?),
        Stmt::Assert(value) => Stmt::Assert(rewrite_expr(ctx, value, env, None)?),
        Stmt::For {
            index,
            first,
            last,
            body,
        } => Stmt::For {
            index: index.clone(),
            first: rewrite_expr(ctx, first, env, None)?,
            last: rewrite_expr(ctx, last, env, None)?,
            body: rewrite_stmts(ctx, body, env, result)?,
        },
        Stmt::If {
            branches,
            otherwise,
        } => {
            let mut rewritten = Vec::new();
            for (condition, body) in branches {
                rewritten.push((
                    rewrite_expr(ctx, condition, env, None)?,
                    rewrite_stmts(ctx, body, env, result)?,
                ));
            }
            Stmt::If {
                branches: rewritten,
                otherwise: rewrite_stmts(ctx, otherwise, env, result)?,
            }
        }
        Stmt::Match { value, arms } => {
            let mut rewritten = Vec::new();
            for arm in arms {
                let mut arm = arm.clone();
                arm.body = rewrite_stmts(ctx, &arm.body, env, result)?;
                rewritten.push(arm);
            }
            Stmt::Match {
                value: rewrite_expr(ctx, value, env, None)?,
                arms: rewritten,
            }
        }
    })
}

fn rewrite_expr(
    ctx: &mut RewriteCtx<'_>,
    expr: &Expr,
    env: &BTreeMap<String, TypeRef>,
    expected: Option<&TypeRef>,
) -> Result<Expr, Diagnostic> {
    let mut expr = expr.clone();
    match &mut expr.kind {
        ExprKind::Call(name, arguments) => {
            for (_, value) in arguments.iter_mut() {
                *value = rewrite_expr(ctx, value, env, None)?;
            }
            if let Some((generic_file, generic_module, generic)) =
                ctx.generics.iter().find(|(_, _, function)| {
                    function.name.text == name.text
                        || name
                            .text
                            .rsplit_once('.')
                            .is_some_and(|(_, member)| member == function.name.text)
                })
            {
                let args =
                    infer_type_args(generic, arguments, env, expected, name.span, &ctx.calls())?;
                let specialized = specialized_name(&generic.name.text, &args);
                instantiate_function(
                    generic,
                    &args,
                    &specialized,
                    ctx.created,
                    *generic_file,
                    generic_module.clone(),
                )?;
                if let Some((_, member)) = name.text.rsplit_once('.') {
                    let prefix = name.text.trim_end_matches(member);
                    name.text = format!("{prefix}{specialized}");
                } else {
                    name.text = specialized;
                }
            }
        }
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            **inner = rewrite_expr(ctx, inner, env, expected)?;
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            **base = rewrite_expr(ctx, base, env, None)?;
            **index = rewrite_expr(ctx, index, env, None)?;
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            for item in items {
                *item = rewrite_expr(ctx, item, env, None)?;
            }
        }
        ExprKind::Matrix(rows) => {
            for item in rows.iter_mut().flatten() {
                *item = rewrite_expr(ctx, item, env, None)?;
            }
        }
        ExprKind::After(inner) => {
            **inner = rewrite_expr(ctx, inner, env, None)?;
        }
        ExprKind::If(condition, then, otherwise) => {
            **condition = rewrite_expr(ctx, condition, env, None)?;
            **then = rewrite_expr(ctx, then, env, expected)?;
            **otherwise = rewrite_expr(ctx, otherwise, env, expected)?;
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            **left = rewrite_expr(ctx, left, env, None)?;
            **right = rewrite_expr(ctx, right, env, None)?;
            **tolerance = rewrite_expr(ctx, tolerance, env, None)?;
        }
        ExprKind::Convert(_, inner) => {
            **inner = rewrite_expr(ctx, inner, env, None)?;
        }
        _ => {}
    }
    Ok(expr)
}

fn instantiate_function(
    generic: &Function,
    args: &[TypeRef],
    name: &str,
    created: &mut Vec<(usize, Option<String>, Function)>,
    file: usize,
    module: Option<String>,
) -> Result<(), Diagnostic> {
    if created
        .iter()
        .any(|(_, _, function)| function.name.text == name)
    {
        return Ok(());
    }
    let mut map = BTreeMap::new();
    for (param, arg) in generic.type_params.iter().zip(args) {
        check_bound(param.bound.text.as_str(), arg, generic.name.span)?;
        map.insert(param.name.text.clone(), arg.clone());
    }
    let mut function = generic.clone();
    function.name.text = name.into();
    function.type_params.clear();
    for (_, ty) in &mut function.parameters {
        subst_type(ty, &map);
    }
    subst_type(&mut function.result, &map);
    subst_stmts(&mut function.body, &map);
    created.push((file, module, function));
    Ok(())
}

fn infer_type_args(
    generic: &Function,
    arguments: &[(Option<Name>, Expr)],
    env: &BTreeMap<String, TypeRef>,
    expected: Option<&TypeRef>,
    span: Span,
    calls: &Calls<'_>,
) -> Result<Vec<TypeRef>, Diagnostic> {
    let mut inferred = BTreeMap::new();
    for ((_, argument), (_, ty)) in arguments.iter().zip(&generic.parameters) {
        if is_numeric_literal(argument) {
            continue;
        }
        if let Some(actual) = infer_expr(argument, env, calls) {
            unify(ty, &actual, generic, &mut inferred);
        }
    }
    if let Some(expected) = expected {
        unify(&generic.result, expected, generic, &mut inferred);
    }
    for ((_, argument), (_, ty)) in arguments.iter().zip(&generic.parameters) {
        if !is_numeric_literal(argument) {
            continue;
        }
        if let Some(actual) = infer_expr(argument, env, calls) {
            unify(ty, &actual, generic, &mut inferred);
        }
    }
    let mut args = Vec::new();
    for param in &generic.type_params {
        let Some(ty) = inferred.get(&param.name.text) else {
            return Err(Diagnostic::new(
                "E0222",
                span,
                format!(
                    "cannot infer type argument '{}' for '{}'",
                    param.name.text, generic.name.text
                ),
            ));
        };
        args.push(ty.clone());
    }
    Ok(args)
}

fn unify(
    pattern: &TypeRef,
    actual: &TypeRef,
    generic: &Function,
    inferred: &mut BTreeMap<String, TypeRef>,
) {
    match pattern {
        TypeRef::Named(name)
            if generic
                .type_params
                .iter()
                .any(|item| item.name.text == name.text) =>
        {
            inferred
                .entry(name.text.clone())
                .or_insert_with(|| actual.clone());
        }
        TypeRef::Apply(_, params) => {
            if let TypeRef::Apply(_, args) = actual {
                for (param, arg) in params.iter().zip(args) {
                    unify(param, arg, generic, inferred);
                }
            }
        }
        TypeRef::Tuple(params) => {
            if let TypeRef::Tuple(args) = actual {
                for (param, arg) in params.iter().zip(args) {
                    unify(param, arg, generic, inferred);
                }
            }
        }
        TypeRef::Vector(param, _) => {
            if let TypeRef::Vector(arg, _) = actual {
                unify(param, arg, generic, inferred);
            }
        }
        TypeRef::Matrix(param, _, _) => {
            if let TypeRef::Matrix(arg, _, _) = actual {
                unify(param, arg, generic, inferred);
            }
        }
        TypeRef::List(param) => {
            if let TypeRef::List(arg) = actual {
                unify(param, arg, generic, inferred);
            }
        }
        _ => {}
    }
}

fn is_numeric_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::I64(_) | ExprKind::F32(_) | ExprKind::F64(_) => true,
        ExprKind::Unary(Unary::Neg, inner) => is_numeric_literal(inner),
        _ => false,
    }
}

fn infer_block_arg(target: &Block, instance: &Instance, param: &str) -> Option<TypeRef> {
    for port in target
        .params
        .iter()
        .chain(&target.calibrations)
        .chain(&target.inputs)
    {
        let TypeRef::Named(name) = &port.ty else {
            continue;
        };
        if name.text != param {
            continue;
        }
        if let Some((_, value)) = instance.arguments.iter().find(|(label, _)| {
            label
                .as_ref()
                .is_some_and(|label| label.text == port.name.text)
        }) {
            if let Some(ty) = infer_expr(value, &BTreeMap::new(), &Calls::none()) {
                return Some(ty);
            }
        }
    }
    None
}

fn infer_expr(expr: &Expr, env: &BTreeMap<String, TypeRef>, calls: &Calls<'_>) -> Option<TypeRef> {
    match &expr.kind {
        ExprKind::Name(name) => env.get(&name.text).cloned(),
        ExprKind::I64(_) => Some(named("I64", expr.span)),
        ExprKind::F32(_) => Some(named("F32", expr.span)),
        ExprKind::F64(_) => Some(named("F64", expr.span)),
        ExprKind::Bool(_) => Some(named("Bool", expr.span)),
        ExprKind::Duration(_) => Some(named("Duration", expr.span)),
        ExprKind::Unit(inner, _) => infer_expr(inner, env, calls),
        ExprKind::Unary(Unary::Neg, inner) => infer_expr(inner, env, calls),
        ExprKind::If(_, then, otherwise) => {
            infer_expr(then, env, calls).or_else(|| infer_expr(otherwise, env, calls))
        }
        ExprKind::Binary(Binary::Add | Binary::Sub | Binary::Mul | Binary::Div, left, right) => {
            infer_expr(left, env, calls).or_else(|| infer_expr(right, env, calls))
        }
        ExprKind::Call(name, _) if matches!(name.text.as_str(), "F32" | "F64" | "I64") => {
            Some(named(&name.text, expr.span))
        }
        // The compiler's own math primitives return the type of their arguments.
        ExprKind::Call(name, arguments)
            if matches!(
                name.text.as_str(),
                "min" | "max" | "abs" | "sqrt" | "sin" | "cos" | "floor" | "atan2"
            ) =>
        {
            arguments
                .iter()
                .find_map(|(_, argument)| infer_expr(argument, env, calls))
        }
        // Any other call has the result its function declares, after specialization.
        ExprKind::Call(name, _) => calls.result(&name.text),
        ExprKind::Convert(ty, _) => Some(ty.clone()),
        _ => None,
    }
}

fn block_real_type(block: &Block) -> TypeRef {
    let mut found = Vec::new();
    for port in block
        .params
        .iter()
        .chain(&block.calibrations)
        .chain(&block.inputs)
        .chain(&block.outputs)
        .chain(&block.vars)
    {
        match &port.ty {
            TypeRef::Named(name) if matches!(name.text.as_str(), "F32" | "F64") => {
                found.push(port.ty.clone());
            }
            TypeRef::Fixed { .. } => found.push(port.ty.clone()),
            _ => {}
        }
    }
    if found.len() == 1 {
        found.pop().unwrap()
    } else {
        named("F64", block.name.span)
    }
}

fn rewrite_instance(
    project: &mut Project,
    file: usize,
    module: Option<&str>,
    owner: &str,
    instance: &str,
    specialized: &str,
) {
    let scope = scope_mut(project, file, module);
    if let Some(block) = scope
        .blocks
        .iter_mut()
        .find(|block| block.name.text == owner)
    {
        if let Some(item) = block
            .instances
            .iter_mut()
            .find(|item| item.name.text == instance)
        {
            item.ty.text = specialized.into();
            item.type_args.clear();
        }
    }
    if let Some(index) = owner.strip_prefix("__cadlo_test_") {
        if let Ok(index) = index.parse::<usize>() {
            if let Some(test) = scope.tests.get_mut(index) {
                for item in &mut test.items {
                    if let crate::syntax::TestItem::Instance(item) = item {
                        if item.name.text == instance {
                            item.ty.text = specialized.into();
                            item.type_args.clear();
                        }
                    }
                }
            }
        }
    }
}

fn find_block(project: &Project, file: usize, module: Option<&str>, name: &Name) -> Option<Block> {
    if let Some((prefix, member)) = name.text.split_once('.') {
        let source = &project.sources[file];
        let imported = source
            .ast
            .imports
            .iter()
            .zip(&source.imports)
            .find(|(import, _)| import.module.text == prefix)
            .map(|(_, file)| *file)?;
        return project.sources[imported]
            .ast
            .modules
            .iter()
            .find(|module| module.name.text == prefix)
            .and_then(|module| {
                module
                    .scope
                    .blocks
                    .iter()
                    .find(|block| block.name.text == member)
                    .cloned()
            })
            .or_else(|| {
                project.sources[imported]
                    .ast
                    .root
                    .blocks
                    .iter()
                    .find(|block| block.name.text == member)
                    .cloned()
            });
    }
    scope(project, file, module)
        .blocks
        .iter()
        .find(|block| block.name.text == name.text)
        .cloned()
}

fn load_config_types(root: &Path) -> Result<BTreeMap<String, TypeRef>, Diagnostic> {
    let mut types = BTreeMap::new();
    if root.as_os_str().is_empty() {
        return Ok(types);
    }
    let mut candidates = Vec::new();
    if let Some(directory) = root.parent() {
        candidates.push(directory.join("Cadlo.toml"));
    }
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|error| {
            Diagnostic::new(
                "E0110",
                Span { start: 0, end: 0 },
                format!("{}: {error}", path.display()),
            )
        })?;
        let table = text.parse::<toml::Table>().map_err(|error| {
            Diagnostic::new(
                "E0110",
                Span { start: 0, end: 0 },
                format!("{}: {error}", path.display()),
            )
        })?;
        if let Some(entries) = table.get("types").and_then(toml::Value::as_table) {
            for (name, value) in entries {
                let Some(text) = value.as_str() else {
                    return Err(Diagnostic::new(
                        "E0222",
                        Span { start: 0, end: 0 },
                        format!("{}: type '{name}' needs a type name", path.display()),
                    ));
                };
                types.insert(name.clone(), parse_config_type(text));
            }
        }
    }
    Ok(types)
}

fn scope<'a>(project: &'a Project, file: usize, module: Option<&str>) -> &'a Scope {
    match module {
        Some(module) => {
            &project.sources[file]
                .ast
                .modules
                .iter()
                .find(|item| item.name.text == module)
                .expect("module")
                .scope
        }
        None => &project.sources[file].ast.root,
    }
}

fn scope_mut<'a>(project: &'a mut Project, file: usize, module: Option<&str>) -> &'a mut Scope {
    match module {
        Some(module) => {
            &mut project.sources[file]
                .ast
                .modules
                .iter_mut()
                .find(|item| item.name.text == module)
                .expect("module")
                .scope
        }
        None => &mut project.sources[file].ast.root,
    }
}

fn apply_type_maps(project: &mut Project, config: &BTreeMap<String, TypeRef>) {
    for file in 0..project.sources.len() {
        apply_scope_maps(project, file, None, config);
        let modules = project.sources[file]
            .ast
            .modules
            .iter()
            .map(|module| module.name.text.clone())
            .collect::<Vec<_>>();
        for module in modules {
            apply_scope_maps(project, file, Some(module), config);
        }
    }
}

fn apply_scope_maps(
    project: &mut Project,
    file: usize,
    module: Option<String>,
    config: &BTreeMap<String, TypeRef>,
) {
    let scope = scope_mut(project, file, module.as_deref());
    for block in &mut scope.blocks {
        let maps = config.clone();
        subst_block(block, &maps);
        for instance in &mut block.instances {
            instance.type_args = instance
                .type_args
                .drain(..)
                .map(|arg| resolve_map(arg, &maps))
                .collect();
        }
    }
    for function in &mut scope.functions {
        let maps = config.clone();
        for (_, ty) in &mut function.parameters {
            subst_type(ty, &maps);
        }
        subst_type(&mut function.result, &maps);
        subst_stmts(&mut function.body, &maps);
    }
    for test in &mut scope.tests {
        let maps = config.clone();
        for item in &mut test.items {
            match item {
                crate::syntax::TestItem::Statement(statement) => {
                    subst_stmts(std::slice::from_mut(statement), &maps);
                }
                crate::syntax::TestItem::Assert(assertion) => {
                    subst_expr(&mut assertion.predicate, &maps);
                    match &mut assertion.form {
                        crate::syntax::AssertForm::Eventually { by } => subst_expr(by, &maps),
                        crate::syntax::AssertForm::AfterAlways { after } => {
                            subst_expr(after, &maps)
                        }
                        crate::syntax::AssertForm::At { time } => subst_expr(time, &maps),
                        _ => {}
                    }
                }
                crate::syntax::TestItem::Run {
                    period, duration, ..
                } => {
                    subst_expr(period, &maps);
                    subst_expr(duration, &maps);
                }
                _ => {}
            }
        }
    }
}

fn parse_config_type(text: &str) -> TypeRef {
    let span = Span { start: 0, end: 0 };
    let trimmed = text.trim();
    if let Some(inner) = trimmed
        .strip_prefix("Fixed<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        if let Some((word, frac)) = inner.split_once(',') {
            if let Ok(frac) = frac.trim().parse::<u32>() {
                return TypeRef::Fixed {
                    word: Name {
                        text: word.trim().into(),
                        span,
                    },
                    frac,
                    span,
                };
            }
        }
    }
    TypeRef::Named(Name {
        text: trimmed.into(),
        span,
    })
}

fn named(text: &str, span: Span) -> TypeRef {
    TypeRef::Named(Name {
        text: text.into(),
        span,
    })
}
