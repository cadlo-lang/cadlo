use crate::project::Project;
use crate::syntax::{
    self, Binary, Block, Diagnostic, Expr, ExprKind, Function, Name, Port, Record, Span, Stmt,
    TypeRef, Unary,
};
use crate::units::Unit;
use std::collections::{BTreeMap, BTreeSet};

pub struct Lowered {
    pub trace_names: Vec<String>,
    pub ranges: Option<crate::ranges::Block>,
    pub signature: Option<crate::ir::PortSignature>,
}

#[derive(Clone)]
pub(crate) struct Def {
    pub(crate) file: usize,
    pub(crate) module: Option<String>,
    pub(crate) block: Block,
}

#[derive(Clone)]
pub(crate) struct PortInfo {
    pub(crate) name: String,
    pub(crate) ty: TypeRef,
    pub(crate) unit: Option<Unit>,
    pub(crate) range: Option<(f64, f64)>,
    pub(crate) default: Option<Expr>,
    pub(crate) span: Span,
}

#[derive(Clone)]
pub(crate) struct Checked {
    pub(crate) def: Def,
    pub(crate) params: Vec<PortInfo>,
    pub(crate) calibrations: Vec<PortInfo>,
    pub(crate) inputs: Vec<PortInfo>,
    pub(crate) outputs: Vec<PortInfo>,
    pub(crate) vars: Vec<PortInfo>,
    pub(crate) feedthrough: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone)]
struct CalField {
    name: String,
    ty: TypeRef,
    default: Expr,
}

impl Checked {
    fn feedthrough_from(&self, input: &str) -> bool {
        self.feedthrough
            .values()
            .any(|inputs| inputs.contains(input))
    }

    pub(crate) fn has_feedthrough(&self) -> bool {
        self.feedthrough.values().any(|inputs| !inputs.is_empty())
    }
}

pub(crate) struct Bound {
    pub(crate) name: String,
    pub(crate) key: String,
    pub(crate) params: BTreeMap<String, Expr>,
    pub(crate) calibrations: BTreeMap<String, Expr>,
    pub(crate) span: Span,
}

#[derive(Clone)]
pub(crate) struct Endpoint {
    pub(crate) instance: Option<String>,
    pub(crate) port: String,
}

pub(crate) struct Tree {
    pub(crate) checked: BTreeMap<String, Checked>,
    pub(crate) root_key: Option<String>,
    pub(crate) period_text: Option<String>,
}

pub fn lower(project: &mut Project, selected: Option<&str>) -> Result<Lowered, Diagnostic> {
    if !has_blocks(project) {
        return Ok(Lowered {
            trace_names: Vec::new(),
            ranges: None,
            signature: None,
        });
    }
    let tree = check_tree(project, selected)?;
    let chosen = tree
        .root_key
        .as_ref()
        .and_then(|key| tree.checked.get(key))
        .map(|item| item.def.block.name.text.clone());
    let mut trace_names = Vec::new();
    let mut ranges = None;
    let mut signature = None;
    for (file, module, export) in all_exports(project) {
        if file == 0 && chosen.as_deref() != Some(export.name.text.as_str()) {
            continue;
        }
        let key = def_key(file, module.as_deref(), &export.name.text);
        let item = tree.checked.get(&key).ok_or_else(|| {
            Diagnostic::new(
                "E0101",
                export.name.span,
                format!("unknown block '{}'", export.name.text),
            )
        })?;
        let period = duration_ns(&export.period)?;
        check_nested_after(project, &tree.checked, item, period)?;
        if file == 0 {
            signature = Some(port_signature(item));
            trace_names = paths(project, &tree.checked, item, "")?;
            ranges = Some(range_block(
                project,
                &tree.checked,
                item,
                "",
                &BTreeMap::new(),
                &BTreeMap::new(),
                period,
            )?);
        }
        emit(
            project,
            &tree.checked,
            item,
            period,
            file,
            module.as_deref(),
        )?;
    }
    Ok(Lowered {
        trace_names,
        ranges,
        signature,
    })
}

/// The ports of the exported block as a host sees them: names and units.
fn port_signature(item: &Checked) -> crate::ir::PortSignature {
    let ports = |ports: &[PortInfo]| {
        ports
            .iter()
            .map(|port| crate::ir::PortUnit {
                name: port.name.clone(),
                unit: port.unit.as_ref().map(|unit| unit.factors().clone()),
            })
            .collect()
    };
    crate::ir::PortSignature {
        block: item.def.block.name.text.clone(),
        inputs: ports(&item.inputs),
        outputs: ports(&item.outputs),
        calibrations: ports(&item.calibrations),
        types: item.def.block.type_bindings.clone(),
    }
}

pub(crate) fn check_tree(
    project: &mut Project,
    selected: Option<&str>,
) -> Result<Tree, Diagnostic> {
    if !has_blocks(project) {
        return Ok(Tree {
            checked: BTreeMap::new(),
            root_key: None,
            period_text: None,
        });
    }
    project
        .ensure_std_time()
        .map_err(|message| Diagnostic::new("E0110", Span { start: 0, end: 0 }, message))?;
    let defs = collect_defs(project)?;
    let mut checked = BTreeMap::new();
    for (key, def) in &defs {
        let mut warnings = Vec::new();
        let item = check_def(project, def, &mut warnings)?;
        project.warnings.extend(warnings);
        checked.insert(key.clone(), item);
    }
    fill_composite_feedthrough(project, &mut checked);
    for item in checked.values() {
        analyze_composite(project, &checked, item)?;
    }

    let root = root_exports(project);
    let chosen = choose_export(&root, selected)?;
    let mut root_key = None;
    let mut period_text = None;
    if let Some(name) = chosen {
        let export = root
            .iter()
            .find(|export| export.name.text == name)
            .expect("chosen export");
        let key = root_export_key(project, export)?;
        let item = checked.get(&key).ok_or_else(|| {
            Diagnostic::new(
                "E0101",
                export.name.span,
                format!("unknown block '{}'", export.name.text),
            )
        })?;
        let period = duration_ns(&export.period)?;
        check_nested_after(project, &checked, item, period)?;
        root_key = Some(key);
        period_text = Some(project.slice(export.period.span));
    }
    Ok(Tree {
        checked,
        root_key,
        period_text,
    })
}

fn root_export_key(project: &Project, export: &syntax::ExportBlock) -> Result<String, Diagnostic> {
    if project.sources[0]
        .ast
        .root
        .exports
        .iter()
        .any(|item| item.name.text == export.name.text)
    {
        return Ok(def_key(0, None, &export.name.text));
    }
    for module in &project.sources[0].ast.modules {
        if module
            .scope
            .exports
            .iter()
            .any(|item| item.name.text == export.name.text)
        {
            return Ok(def_key(0, Some(&module.name.text), &export.name.text));
        }
    }
    Err(Diagnostic::new(
        "E0101",
        export.name.span,
        format!("unknown block '{}'", export.name.text),
    ))
}

pub(crate) fn execution_order(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    links: &[(Endpoint, Endpoint, Span)],
) -> Result<Vec<String>, Diagnostic> {
    let order = schedule(item, checked, bound, links)?;
    let delayed: Vec<_> = order
        .iter()
        .filter(|name| {
            let instance = bound.iter().find(|item| item.name == **name).unwrap();
            runs_after_producers(&checked[&instance.key])
        })
        .cloned()
        .collect();
    let direct: Vec<_> = order
        .iter()
        .filter(|name| !delayed.contains(name))
        .cloned()
        .collect();
    Ok(direct.into_iter().chain(delayed).collect())
}

fn runs_after_producers(item: &Checked) -> bool {
    !item.inputs.is_empty() && !item.has_feedthrough()
}

fn has_blocks(project: &Project) -> bool {
    project.sources.iter().any(|source| {
        !source.ast.root.blocks.is_empty()
            || source
                .ast
                .modules
                .iter()
                .any(|module| !module.scope.blocks.is_empty())
    })
}

fn collect_defs(project: &Project) -> Result<BTreeMap<String, Def>, Diagnostic> {
    let mut defs = BTreeMap::new();
    for (file, source) in project.sources.iter().enumerate() {
        for block in &source.ast.root.blocks {
            insert_def(
                &mut defs,
                Def {
                    file,
                    module: None,
                    block: block.clone(),
                },
            )?;
        }
        for module in &source.ast.modules {
            for block in &module.scope.blocks {
                insert_def(
                    &mut defs,
                    Def {
                        file,
                        module: Some(module.name.text.clone()),
                        block: block.clone(),
                    },
                )?;
            }
        }
    }
    Ok(defs)
}

fn insert_def(defs: &mut BTreeMap<String, Def>, def: Def) -> Result<(), Diagnostic> {
    let key = def_key(def.file, def.module.as_deref(), &def.block.name.text);
    if defs.insert(key, def.clone()).is_some() {
        return Err(Diagnostic::new(
            "E0102",
            def.block.name.span,
            format!("duplicate declaration '{}'", def.block.name.text),
        ));
    }
    Ok(())
}

fn def_key(file: usize, module: Option<&str>, name: &str) -> String {
    match module {
        Some(module) => format!("{file}:{module}.{name}"),
        None => format!("{file}:{name}"),
    }
}

fn check_def(
    project: &Project,
    def: &Def,
    warnings: &mut Vec<Diagnostic>,
) -> Result<Checked, Diagnostic> {
    let block = &def.block;
    if block.step.is_some() && !block.instances.is_empty() {
        return Err(Diagnostic::new(
            "E0221",
            block.name.span,
            "a composite block has connections, not a step",
        ));
    }
    crate::states::check_block(block, warnings)?;
    if block.step.is_none() && block.instances.is_empty() && block.states.is_empty() {
        return Err(Diagnostic::new(
            "E0221",
            block.name.span,
            "a block needs a step, states, or inner blocks",
        ));
    }
    let params = read_ports(project, def, &block.params, true)?;
    let calibrations = read_calibrations(project, def, &block.calibrations)?;
    let inputs = read_ports(project, def, &block.inputs, false)?;
    let mut outputs = read_ports(project, def, &block.outputs, true)?;
    let mut vars = read_ports(project, def, &block.vars, true)?;
    unique_ports(&params, &calibrations, &inputs, &outputs, &vars)?;
    for (name, ty) in crate::states::extra_outputs(block, block.name.span) {
        if outputs.iter().chain(&vars).any(|port| port.name == name) {
            return Err(Diagnostic::new(
                "E0102",
                block.name.span,
                format!("'{name}' is reserved for the active state"),
            ));
        }
        outputs.push(PortInfo {
            name,
            ty,
            unit: None,
            range: None,
            default: None,
            span: block.name.span,
        });
    }
    for (name, ty) in crate::states::extra_vars(block, block.name.span) {
        if outputs
            .iter()
            .chain(&vars)
            .chain(&inputs)
            .chain(&params)
            .chain(&calibrations)
            .any(|port| port.name == name)
        {
            return Err(Diagnostic::new(
                "E0102",
                block.name.span,
                format!("'{name}' is reserved for state traces"),
            ));
        }
        vars.push(PortInfo {
            name,
            ty,
            unit: None,
            range: None,
            default: None,
            span: block.name.span,
        });
    }
    for var in &vars {
        if var.default.is_none() && block.init.is_none() && block.states.is_empty() {
            return Err(Diagnostic::new(
                "E0221",
                var.span,
                format!("variable '{}' needs an initial value", var.name),
            ));
        }
    }
    if !block.states.is_empty() {
        for output in &outputs {
            let initial_entry_assigns = block
                .states
                .iter()
                .find(|state| state.initial)
                .and_then(|state| state.entry.as_ref())
                .is_some_and(|entry| assigned_every_path(entry, &output.name));
            if output.name != "active"
                && output.default.is_none()
                && block
                    .init
                    .as_ref()
                    .is_none_or(|init| !assigned_every_path(init, &output.name))
                && !initial_entry_assigns
            {
                return Err(Diagnostic::new(
                    "E0221",
                    output.span,
                    format!(
                        "output '{}' is read before any action assigns it and has no initial value",
                        output.name
                    ),
                ));
            }
        }
        for state in &block.states {
            for body in [&state.entry, &state.during, &state.exit]
                .into_iter()
                .flatten()
            {
                reject_writes(body, &params, "parameter")?;
                reject_writes(body, &calibrations, "calibration")?;
                reject_writes(body, &inputs, "input")?;
                reject_reserved(body)?;
                reject_state_reserved(body)?;
                check_units(body, &params, &calibrations, &inputs, &outputs, &vars)?;
            }
            for chain in &state.transitions {
                for arm in &chain.arms {
                    reject_writes(&arm.action, &params, "parameter")?;
                    reject_writes(&arm.action, &calibrations, "calibration")?;
                    reject_writes(&arm.action, &inputs, "input")?;
                    reject_reserved(&arm.action)?;
                    reject_state_reserved(&arm.action)?;
                    check_units(
                        &arm.action,
                        &params,
                        &calibrations,
                        &inputs,
                        &outputs,
                        &vars,
                    )?;
                }
            }
        }
        for chain in &block.any_transitions {
            for arm in &chain.arms {
                reject_writes(&arm.action, &params, "parameter")?;
                reject_writes(&arm.action, &calibrations, "calibration")?;
                reject_writes(&arm.action, &inputs, "input")?;
                reject_reserved(&arm.action)?;
                reject_state_reserved(&arm.action)?;
                check_units(
                    &arm.action,
                    &params,
                    &calibrations,
                    &inputs,
                    &outputs,
                    &vars,
                )?;
            }
        }
    }
    if let Some(init) = &block.init {
        reject_writes(init, &calibrations, "calibration")?;
        check_units(init, &params, &calibrations, &inputs, &outputs, &vars)?;
    }
    if let Some(step) = &block.step {
        reject_writes(step, &params, "parameter")?;
        reject_writes(step, &calibrations, "calibration")?;
        reject_writes(step, &inputs, "input")?;
        reject_reserved(step)?;
        for output in &outputs {
            if output.default.is_none() && !assigned_every_path(step, &output.name) {
                return Err(Diagnostic::new(
                    "E0221",
                    output.span,
                    format!(
                        "output '{}' needs an initial value unless step assigns it on every path",
                        output.name
                    ),
                ));
            }
        }
        check_units(step, &params, &calibrations, &inputs, &outputs, &vars)?;
    }
    let feedthrough = if let Some(step) = &block.step {
        feedthrough_of(step, &inputs, &outputs, &vars)
    } else if !block.states.is_empty() {
        let mut body = Vec::new();
        for state in &block.states {
            body.extend(state.entry.clone().unwrap_or_default());
            body.extend(state.during.clone().unwrap_or_default());
            body.extend(state.exit.clone().unwrap_or_default());
            for chain in &state.transitions {
                for arm in &chain.arms {
                    body.extend(arm.action.clone());
                }
            }
        }
        for chain in &block.any_transitions {
            for arm in &chain.arms {
                body.extend(arm.action.clone());
            }
        }
        feedthrough_of(&body, &inputs, &outputs, &vars)
    } else {
        BTreeMap::new()
    };
    Ok(Checked {
        def: def.clone(),
        params,
        calibrations,
        inputs,
        outputs,
        vars,
        feedthrough,
    })
}

fn read_calibrations(
    project: &Project,
    def: &Def,
    ports: &[Port],
) -> Result<Vec<PortInfo>, Diagnostic> {
    let calibrations = read_ports(project, def, ports, true)?;
    for port in &calibrations {
        if port.default.is_none() {
            return Err(Diagnostic::new(
                "E0221",
                port.span,
                format!("calibration '{}' needs a default", port.name),
            ));
        }
        if port.name == "calibration" {
            return Err(Diagnostic::new(
                "E0102",
                port.span,
                "'calibration' is reserved for the calibration record",
            ));
        }
    }
    Ok(calibrations)
}

fn unique_ports(
    params: &[PortInfo],
    calibrations: &[PortInfo],
    inputs: &[PortInfo],
    outputs: &[PortInfo],
    vars: &[PortInfo],
) -> Result<(), Diagnostic> {
    let mut seen = BTreeSet::new();
    for port in params
        .iter()
        .chain(calibrations)
        .chain(inputs)
        .chain(outputs)
        .chain(vars)
    {
        if !seen.insert(port.name.clone()) {
            return Err(Diagnostic::new(
                "E0102",
                port.span,
                format!("duplicate declaration '{}'", port.name),
            ));
        }
        if port.name == "calibration" {
            return Err(Diagnostic::new(
                "E0102",
                port.span,
                "'calibration' is reserved for the calibration record",
            ));
        }
    }
    Ok(())
}

fn read_ports(
    project: &Project,
    def: &Def,
    ports: &[Port],
    allow_default: bool,
) -> Result<Vec<PortInfo>, Diagnostic> {
    let mut seen = BTreeSet::new();
    ports
        .iter()
        .map(|port| {
            if !seen.insert(port.name.text.clone()) {
                return Err(Diagnostic::new(
                    "E0102",
                    port.name.span,
                    format!("duplicate declaration '{}'", port.name.text),
                ));
            }
            resolve_type(project, def, &port.ty)?;
            if !allow_default && port.default.is_some() {
                return Err(Diagnostic::new(
                    "E0221",
                    port.name.span,
                    "an input cannot have a default",
                ));
            }
            Ok(PortInfo {
                name: port.name.text.clone(),
                ty: port.ty.clone(),
                unit: port.unit.as_ref().map(Unit::parse).transpose()?,
                range: port
                    .range
                    .as_ref()
                    .map(|(low, high)| read_range(low, high, port.name.span))
                    .transpose()?,
                default: port.default.clone(),
                span: port.name.span,
            })
        })
        .collect()
}

fn resolve_type(project: &Project, def: &Def, ty: &TypeRef) -> Result<(), Diagnostic> {
    match ty {
        TypeRef::Named(name)
            if matches!(
                name.text.as_str(),
                "Bool" | "I64" | "F32" | "F64" | "Duration" | "Instant"
            ) =>
        {
            Ok(())
        }
        TypeRef::Named(name) if lookup_type(project, def, name) => Ok(()),
        TypeRef::Named(name) => Err(Diagnostic::new(
            "E0101",
            name.span,
            format!("unknown type '{}'", name.text),
        )),
        TypeRef::Tuple(items) => items
            .iter()
            .try_for_each(|item| resolve_type(project, def, item)),
        TypeRef::Vector(item, _) | TypeRef::Matrix(item, _, _) | TypeRef::List(item) => {
            resolve_type(project, def, item)
        }
        TypeRef::Apply(name, _) => Err(Diagnostic::new(
            "E0101",
            name.span,
            format!("unknown type '{}'", name.text),
        )),
        TypeRef::Fixed { word, frac, span } => {
            if crate::fixed::Format::new(&word.text, *frac).is_some() {
                Ok(())
            } else {
                Err(Diagnostic::new(
                    "E0101",
                    *span,
                    format!("invalid fixed-point type Fixed<{}, {frac}>", word.text),
                ))
            }
        }
    }
}

fn lookup_type(project: &Project, def: &Def, name: &Name) -> bool {
    let source = &project.sources[def.file];
    let local = |scope: &syntax::Scope, text: &str| {
        scope.records.iter().any(|record| record.name.text == text)
            || scope.enums.iter().any(|item| item.name.text == text)
    };
    if let Some((module, member)) = name.text.split_once('.') {
        if source
            .ast
            .modules
            .iter()
            .any(|item| item.name.text == module && local(&item.scope, member))
        {
            return true;
        }
        return source
            .ast
            .imports
            .iter()
            .zip(&source.imports)
            .any(|(import, &file)| {
                import.module.text == module
                    && project.sources[file]
                        .ast
                        .modules
                        .iter()
                        .any(|item| item.name.text == module && local(&item.scope, member))
            });
    }
    if let Some(module) = &def.module {
        if source
            .ast
            .modules
            .iter()
            .any(|item| item.name.text == *module && local(&item.scope, &name.text))
        {
            return true;
        }
    }
    local(&source.ast.root, &name.text)
}

fn analyze_composite(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
) -> Result<(), Diagnostic> {
    if item.def.block.instances.is_empty() {
        return Ok(());
    }
    let bound = bind_instances(project, checked, item)?;
    let connections = connections(item, checked, &bound)?;
    require_connected(item, checked, &bound, &connections)?;
    check_links(item, checked, &bound, &connections)?;
    schedule(item, checked, &bound, &connections)?;
    Ok(())
}

pub(crate) fn bind_instances(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
) -> Result<Vec<Bound>, Diagnostic> {
    let mut names = BTreeSet::new();
    let mut bound = Vec::new();
    for instance in &item.def.block.instances {
        if !names.insert(instance.name.text.clone()) {
            return Err(Diagnostic::new(
                "E0102",
                instance.name.span,
                format!("duplicate declaration '{}'", instance.name.text),
            ));
        }
        let key = resolve_block(project, &item.def, &instance.ty)?;
        let target = checked.get(&key).ok_or_else(|| {
            Diagnostic::new(
                "E0101",
                instance.ty.span,
                format!("unknown block '{}'", instance.ty.text),
            )
        })?;
        let bound_args = bind_instance(target, instance)?;
        bound.push(Bound {
            name: instance.name.text.clone(),
            key,
            params: bound_args.params,
            calibrations: bound_args.calibrations,
            span: instance.span,
        });
    }
    Ok(bound)
}

fn resolve_block(project: &Project, def: &Def, name: &Name) -> Result<String, Diagnostic> {
    if let Some((module, member)) = name.text.split_once('.') {
        let source = &project.sources[def.file];
        if let Some((_, &file)) = source
            .ast
            .imports
            .iter()
            .zip(&source.imports)
            .find(|(import, _)| import.module.text == module)
        {
            return Ok(def_key(file, Some(module), member));
        }
        if source
            .ast
            .modules
            .iter()
            .any(|item| item.name.text == module)
        {
            return Ok(def_key(def.file, Some(module), member));
        }
        return Err(Diagnostic::new(
            "E0101",
            name.span,
            format!("unknown block '{}'", name.text),
        ));
    }
    if let Some(module) = &def.module {
        if project.sources[def.file].ast.modules.iter().any(|item| {
            item.name.text == *module
                && item
                    .scope
                    .blocks
                    .iter()
                    .any(|block| block.name.text == name.text)
        }) {
            return Ok(def_key(def.file, Some(module), &name.text));
        }
    }
    Ok(def_key(def.file, None, &name.text))
}

struct InstanceArgs {
    params: BTreeMap<String, Expr>,
    calibrations: BTreeMap<String, Expr>,
}

fn bind_instance(
    target: &Checked,
    instance: &syntax::Instance,
) -> Result<InstanceArgs, Diagnostic> {
    let mut params = BTreeMap::new();
    let mut calibrations = BTreeMap::new();
    for (label, value) in &instance.arguments {
        let Some(label) = label else {
            return Err(Diagnostic::new(
                "E0214",
                instance.span,
                "block parameters use names, such as `PI(kp = 2.0)`",
            ));
        };
        if params.contains_key(&label.text) || calibrations.contains_key(&label.text) {
            return Err(Diagnostic::new(
                "E0102",
                label.span,
                format!("duplicate parameter '{}'", label.text),
            ));
        }
        if target.params.iter().any(|param| param.name == label.text) {
            params.insert(label.text.clone(), strip_unit(value));
        } else if target
            .calibrations
            .iter()
            .any(|port| port.name == label.text)
        {
            calibrations.insert(label.text.clone(), strip_unit(value));
        } else {
            return Err(Diagnostic::new(
                "E0101",
                label.span,
                format!(
                    "block '{}' has no parameter '{}'",
                    target.def.block.name.text, label.text
                ),
            ));
        }
    }
    for param in &target.params {
        if !params.contains_key(&param.name) {
            let Some(default) = &param.default else {
                return Err(Diagnostic::new(
                    "E0221",
                    instance.span,
                    format!(
                        "instance '{}' is missing parameter '{}'",
                        instance.name.text, param.name
                    ),
                ));
            };
            params.insert(param.name.clone(), strip_unit(default));
        }
    }
    for port in &target.calibrations {
        if !calibrations.contains_key(&port.name) {
            let default = port.default.as_ref().expect("calibration default");
            calibrations.insert(port.name.clone(), strip_unit(default));
        }
    }
    Ok(InstanceArgs {
        params,
        calibrations,
    })
}

pub(crate) fn connections(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
) -> Result<Vec<(Endpoint, Endpoint, Span)>, Diagnostic> {
    let mut incoming = BTreeMap::new();
    let mut links = Vec::new();
    for connect in &item.def.block.connections {
        let source = endpoint(item, checked, bound, &connect.source, true)?;
        let destination = endpoint(item, checked, bound, &connect.destination, false)?;
        let key = endpoint_name(&destination);
        if incoming.insert(key, connect.span).is_some() {
            return Err(Diagnostic::new(
                "E0222",
                connect.span,
                format!("two sources drive '{}'", connect.destination.text),
            ));
        }
        links.push((source, destination, connect.span));
    }
    Ok(links)
}

fn endpoint(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    name: &Name,
    source: bool,
) -> Result<Endpoint, Diagnostic> {
    if let Some((instance, port)) = name.text.split_once('.') {
        let Some(found) = bound.iter().find(|item| item.name == instance) else {
            return Err(Diagnostic::new(
                "E0101",
                name.span,
                format!("unknown instance '{instance}'"),
            ));
        };
        let target = &checked[&found.key];
        let ports = if source {
            &target.outputs
        } else {
            &target.inputs
        };
        if !ports.iter().any(|item| item.name == port) {
            return Err(Diagnostic::new(
                "E0101",
                name.span,
                format!(
                    "'{instance}' has no {} '{port}'",
                    if source { "output" } else { "input" }
                ),
            ));
        }
        return Ok(Endpoint {
            instance: Some(instance.into()),
            port: port.into(),
        });
    }
    let ports = if source { &item.inputs } else { &item.outputs };
    if ports.iter().any(|port| port.name == name.text) {
        return Ok(Endpoint {
            instance: None,
            port: name.text.clone(),
        });
    }
    Err(Diagnostic::new(
        "E0222",
        name.span,
        format!(
            "'{}' is not a valid connection {}",
            name.text,
            if source { "source" } else { "destination" }
        ),
    ))
}

fn endpoint_name(endpoint: &Endpoint) -> String {
    match &endpoint.instance {
        Some(instance) => format!("{instance}.{}", endpoint.port),
        None => endpoint.port.clone(),
    }
}

fn require_connected(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    links: &[(Endpoint, Endpoint, Span)],
) -> Result<(), Diagnostic> {
    let driven: BTreeSet<_> = links
        .iter()
        .map(|(_, destination, _)| endpoint_name(destination))
        .collect();
    for instance in bound {
        for input in &checked[&instance.key].inputs {
            let name = format!("{}.{}", instance.name, input.name);
            if !driven.contains(&name) {
                return Err(Diagnostic::new(
                    "E0222",
                    instance.span,
                    format!("input '{name}' is unconnected"),
                ));
            }
        }
    }
    for output in &item.outputs {
        if !driven.contains(&output.name) {
            return Err(Diagnostic::new(
                "E0222",
                output.span,
                format!("output '{}' is unconnected", output.name),
            ));
        }
    }
    Ok(())
}

fn port_of<'a>(
    item: &'a Checked,
    checked: &'a BTreeMap<String, Checked>,
    bound: &'a [Bound],
    endpoint: &Endpoint,
    source: bool,
) -> &'a PortInfo {
    match &endpoint.instance {
        Some(instance) => {
            let found = bound.iter().find(|item| item.name == *instance).unwrap();
            let target = &checked[&found.key];
            let ports = if source {
                &target.outputs
            } else {
                &target.inputs
            };
            ports
                .iter()
                .find(|port| port.name == endpoint.port)
                .unwrap()
        }
        None => {
            let ports = if source { &item.inputs } else { &item.outputs };
            ports
                .iter()
                .find(|port| port.name == endpoint.port)
                .unwrap()
        }
    }
}

fn check_links(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    links: &[(Endpoint, Endpoint, Span)],
) -> Result<(), Diagnostic> {
    for (source, destination, span) in links {
        let from = port_of(item, checked, bound, source, true);
        let to = port_of(item, checked, bound, destination, false);
        if type_key(&from.ty) != type_key(&to.ty) {
            return Err(Diagnostic::new(
                "E0222",
                *span,
                format!(
                    "cannot connect '{}' to '{}': types differ",
                    endpoint_name(source),
                    endpoint_name(destination)
                ),
            ));
        }
        match (&from.unit, &to.unit) {
            (Some(left), Some(right)) if left != right => {
                return Err(Diagnostic::new(
                    "E0222",
                    *span,
                    format!(
                        "cannot connect '{}' [{}] to '{}' [{}]",
                        endpoint_name(source),
                        left.display(),
                        endpoint_name(destination),
                        right.display()
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn type_key(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Named(name) => name.text.clone(),
        TypeRef::Tuple(items) => format!(
            "({})",
            items.iter().map(type_key).collect::<Vec<_>>().join(",")
        ),
        TypeRef::Vector(item, size) => format!("Vec<{},{size}>", type_key(item)),
        TypeRef::Matrix(item, rows, cols) => format!("Mat<{},{rows},{cols}>", type_key(item)),
        TypeRef::List(item) => format!("List<{}>", type_key(item)),
        TypeRef::Apply(name, args) => format!(
            "{}<{}>",
            name.text,
            args.iter().map(type_key).collect::<Vec<_>>().join(",")
        ),
        TypeRef::Fixed { word, frac, .. } => format!("Fixed<{},{frac}>", word.text),
    }
}

fn schedule(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    links: &[(Endpoint, Endpoint, Span)],
) -> Result<Vec<String>, Diagnostic> {
    let mut edges: BTreeMap<String, BTreeSet<String>> = bound
        .iter()
        .map(|instance| (instance.name.clone(), BTreeSet::new()))
        .collect();
    for (source, destination, _) in links {
        let (Some(from), Some(to)) = (&source.instance, &destination.instance) else {
            continue;
        };
        let target = bound.iter().find(|instance| instance.name == *to).unwrap();
        if checked[&target.key].feedthrough_from(&destination.port) {
            edges.get_mut(to).unwrap().insert(from.clone());
        }
    }
    let mut order = Vec::new();
    let mut remaining: Vec<_> = bound.iter().map(|instance| instance.name.clone()).collect();
    while !remaining.is_empty() {
        let next = remaining.iter().position(|name| {
            edges[name]
                .iter()
                .all(|pred| order.contains(pred) || !remaining.contains(pred))
        });
        let Some(index) = next else {
            return Err(Diagnostic::new(
                "E0224",
                item.def.block.name.span,
                format!("algebraic loop through {}", remaining.join(", ")),
            ));
        };
        order.push(remaining.remove(index));
    }
    Ok(order)
}

fn root_exports(project: &Project) -> Vec<syntax::ExportBlock> {
    let mut exports = project.sources[0].ast.root.exports.clone();
    for module in &project.sources[0].ast.modules {
        exports.extend(module.scope.exports.clone());
    }
    exports
}

fn all_exports(project: &Project) -> Vec<(usize, Option<String>, syntax::ExportBlock)> {
    let mut exports = Vec::new();
    for (file, source) in project.sources.iter().enumerate() {
        for export in &source.ast.root.exports {
            exports.push((file, None, export.clone()));
        }
        for module in &source.ast.modules {
            for export in &module.scope.exports {
                exports.push((file, Some(module.name.text.clone()), export.clone()));
            }
        }
    }
    exports
}

fn choose_export(
    exports: &[syntax::ExportBlock],
    selected: Option<&str>,
) -> Result<Option<String>, Diagnostic> {
    if exports.is_empty() {
        return Ok(None);
    }
    if let Some(selected) = selected {
        if exports.iter().any(|export| export.name.text == selected) {
            return Ok(Some(selected.to_owned()));
        }
        return Err(Diagnostic::new(
            "E0101",
            exports[0].span,
            format!("unknown exported block '{selected}'"),
        ));
    }
    if exports.len() > 1 {
        return Err(Diagnostic::new(
            "E0223",
            exports[0].span,
            "this source exports several blocks; pick one with --block",
        ));
    }
    Ok(Some(exports[0].name.text.clone()))
}

fn duration_ns(expr: &Expr) -> Result<i64, Diagnostic> {
    match &expr.kind {
        ExprKind::Duration(ns) if *ns > 0 => Ok(*ns),
        ExprKind::Unit(inner, _) => duration_ns(inner),
        _ => Err(Diagnostic::new(
            "E0211",
            expr.span,
            "export requires a positive duration, such as `every 50 ms`",
        )),
    }
}

fn paths(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
) -> Result<Vec<String>, Diagnostic> {
    let mut names = Vec::new();
    for port in item.inputs.iter().chain(&item.outputs).chain(&item.vars) {
        names.push(join(prefix, &port.name));
    }
    for instance in &item.def.block.instances {
        let key = resolve_block(project, &item.def, &instance.ty)?;
        names.extend(paths(
            project,
            checked,
            &checked[&key],
            &join(prefix, &instance.name.text),
        )?);
    }
    Ok(names)
}

fn range_block(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
    params: &BTreeMap<String, Expr>,
    calibrations: &BTreeMap<String, Expr>,
    period_ns: i64,
) -> Result<crate::ranges::Block, Diagnostic> {
    let mut instances = Vec::new();
    let mut links = Vec::new();
    if !item.def.block.instances.is_empty() {
        let bound = bind_instances(project, checked, item)?;
        for instance in &bound {
            instances.push(crate::ranges::Instance {
                name: instance.name.clone(),
                block: range_block(
                    project,
                    checked,
                    &checked[&instance.key],
                    &join(prefix, &instance.name),
                    &instance.params,
                    &instance.calibrations,
                    period_ns,
                )?,
            });
        }
        for (source, destination, _) in connections(item, checked, &bound)? {
            links.push(crate::ranges::Link {
                source_instance: source.instance,
                source_port: source.port,
                dest_instance: destination.instance,
                dest_port: destination.port,
            });
        }
    }
    let mut body = item.def.block.step.clone().unwrap_or_default();
    if let Some(init) = &item.def.block.init {
        body.extend(init.clone());
    }
    for state in &item.def.block.states {
        for action in [&state.entry, &state.during, &state.exit]
            .into_iter()
            .flatten()
        {
            body.extend(action.clone());
        }
        for chain in &state.transitions {
            for arm in &chain.arms {
                body.extend(arm.action.clone());
            }
        }
    }
    for chain in &item.def.block.any_transitions {
        for arm in &chain.arms {
            body.extend(arm.action.clone());
        }
    }
    strip_units_in_stmts(&mut body);
    let dt = if period_ns == 0 {
        0.0
    } else {
        period_ns as f64 / 1_000_000_000.0
    };
    Ok(crate::ranges::Block {
        name: item.def.block.name.text.clone(),
        path: prefix.to_owned(),
        params: range_ports(&item.params, params),
        calibrations: range_ports(&item.calibrations, calibrations),
        inputs: range_ports(&item.inputs, &BTreeMap::new()),
        outputs: range_ports(&item.outputs, &BTreeMap::new()),
        vars: range_ports(&item.vars, &BTreeMap::new()),
        body: {
            let mut body = body;
            body.insert(
                0,
                Stmt::Assign(
                    vec![ident("dt", item.def.block.name.span)],
                    Expr {
                        kind: ExprKind::F64(dt),
                        span: item.def.block.name.span,
                    },
                ),
            );
            body
        },
        instances,
        links,
    })
}

fn range_ports(ports: &[PortInfo], values: &BTreeMap<String, Expr>) -> Vec<crate::ranges::Port> {
    ports
        .iter()
        .map(|port| crate::ranges::Port {
            name: port.name.clone(),
            ty: port.ty.clone(),
            range: port.range,
            default: values
                .get(&port.name)
                .and_then(crate::ranges::const_number)
                .or_else(|| port.default.as_ref().and_then(crate::ranges::const_number)),
        })
        .collect()
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}.{name}")
    }
}

fn check_nested_after(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    period_ns: i64,
) -> Result<(), Diagnostic> {
    crate::states::check_after_period(&item.def.block, period_ns)?;
    for instance in &item.def.block.instances {
        let key = resolve_block(project, &item.def, &instance.ty)?;
        check_nested_after(project, checked, &checked[&key], period_ns)?;
    }
    Ok(())
}

fn emit(
    project: &mut Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    period_ns: i64,
    file: usize,
    module: Option<&str>,
) -> Result<(), Diagnostic> {
    let span = item.def.block.name.span;
    check_nested_after(project, checked, item, period_ns)?;
    let mut helpers = Vec::new();
    let mut seen = BTreeSet::new();
    emit_state_enums(project, checked, item, file, module, true)?;
    collect_helpers(project, checked, item, &mut helpers, &mut seen)?;
    let calibrations = calibration_fields(project, checked, item, "", &BTreeMap::new())?;
    let state_fields = state_fields(project, checked, item, "")?;
    if state_fields.iter().any(|(name, _)| name == "calibration") {
        return Err(Diagnostic::new(
            "E0102",
            span,
            "'calibration' is reserved for the calibration record",
        ));
    }
    let input_fields = item
        .inputs
        .iter()
        .map(|port| (port.name.clone(), port.ty.clone()))
        .collect::<Vec<_>>();
    let output_ty = if item.outputs.len() == 1 {
        item.outputs[0].ty.clone()
    } else {
        named("Output", span)
    };
    let init = composite_init(project, checked, item, &state_fields, &calibrations, span)?;
    let step = composite_step(
        project,
        checked,
        item,
        &state_fields,
        &output_ty,
        period_ns,
        span,
    )?;
    let scope = scope_mut(project, file, module);
    let reserved_record =
        |name: &str| name == "State" || (!calibrations.is_empty() && name == "Calibration");
    let reserved_function = |name: &str| {
        matches!(name, "init" | "step")
            || (!calibrations.is_empty() && name == "default_calibration")
    };
    if scope
        .records
        .iter()
        .any(|record| reserved_record(&record.name.text))
        || scope
            .functions
            .iter()
            .any(|function| reserved_function(&function.name.text))
    {
        return Err(Diagnostic::new(
            "E0102",
            span,
            if calibrations.is_empty() {
                "lowering a block needs free names State, Input, init and step"
            } else {
                "lowering a block needs free names State, Input, Calibration, init, step and default_calibration"
            },
        ));
    }
    if !calibrations.is_empty() {
        scope.records.push(Record {
            name: ident("Calibration", span),
            fields: calibrations
                .iter()
                .map(|field| (ident(&field.name, span), field.ty.clone()))
                .collect(),
        });
        scope
            .functions
            .push(default_calibration(&calibrations, span));
    }
    let mut record_fields = Vec::new();
    if !calibrations.is_empty() {
        record_fields.push((ident("calibration", span), named("Calibration", span)));
    }
    record_fields.extend(
        state_fields
            .iter()
            .map(|(name, ty)| (ident(name, span), ty.clone())),
    );
    scope.records.push(Record {
        name: ident("State", span),
        fields: record_fields,
    });
    scope.records.push(Record {
        name: ident("Input", span),
        fields: input_fields
            .iter()
            .map(|(name, ty)| (ident(name, span), ty.clone()))
            .collect(),
    });
    if item.outputs.len() != 1 {
        scope.records.push(Record {
            name: ident("Output", span),
            fields: item
                .outputs
                .iter()
                .map(|port| (ident(&port.name, span), port.ty.clone()))
                .collect(),
        });
    }
    scope.functions.extend(helpers);
    scope.functions.push(init);
    scope.functions.push(step);
    if module.is_some() {
        let mut names = vec!["State", "Input", "init", "step"];
        if !calibrations.is_empty() {
            names.extend(["Calibration", "default_calibration"]);
        }
        if !item.def.block.states.is_empty() {
            names.extend(["Active", "Fired"]);
        }
        for name in names {
            if !scope.public.iter().any(|entry| entry.text == name) {
                scope.public.push(ident(name, span));
            }
        }
        if item.outputs.len() != 1 && !scope.public.iter().any(|entry| entry.text == "Output") {
            scope.public.push(ident("Output", span));
        }
    }
    scope.period = Some(syntax::Period {
        span,
        value: Expr {
            kind: ExprKind::Duration(period_ns),
            span,
        },
    });
    Ok(())
}

fn state_fields(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
) -> Result<Vec<(String, TypeRef)>, Diagnostic> {
    let mut fields = Vec::new();
    for port in item.vars.iter().chain(&item.outputs) {
        fields.push((field_name(&join(prefix, &port.name)), port.ty.clone()));
    }
    for instance in &item.def.block.instances {
        let key = resolve_block(project, &item.def, &instance.ty)?;
        fields.extend(state_fields(
            project,
            checked,
            &checked[&key],
            &join(prefix, &instance.name.text),
        )?);
    }
    Ok(fields)
}

fn emit_state_enums(
    project: &mut Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    file: usize,
    module: Option<&str>,
    root: bool,
) -> Result<(), Diagnostic> {
    let span = item.def.block.name.span;
    {
        let scope = scope_mut(project, file, module);
        for item_enum in crate::states::enums(&item.def.block, span) {
            if scope
                .enums
                .iter()
                .any(|existing| existing.name.text == item_enum.name.text)
            {
                if root {
                    return Err(Diagnostic::new(
                        "E0102",
                        span,
                        format!("lowering a block needs a free name {}", item_enum.name.text),
                    ));
                }
                continue;
            }
            scope.enums.push(item_enum);
        }
    }
    for instance in &item.def.block.instances {
        let key = resolve_block(project, &item.def, &instance.ty)?;
        emit_state_enums(project, checked, &checked[&key], file, module, false)?;
    }
    Ok(())
}

fn collect_helpers(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    helpers: &mut Vec<Function>,
    seen: &mut BTreeSet<String>,
) -> Result<(), Diagnostic> {
    if (item.def.block.step.is_some() || !item.def.block.states.is_empty())
        && seen.insert(helper_name(&item.def, "step"))
    {
        helpers.push(leaf_init(project, item)?);
        helpers.push(leaf_step(item));
    }
    for instance in &item.def.block.instances {
        let key = resolve_block(project, &item.def, &instance.ty)?;
        collect_helpers(project, checked, &checked[&key], helpers, seen)?;
    }
    Ok(())
}

fn leaf_step(item: &Checked) -> Function {
    let span = item.def.block.name.span;
    let mut parameters = Vec::new();
    for port in item
        .params
        .iter()
        .chain(&item.calibrations)
        .chain(&item.inputs)
        .chain(&item.vars)
        .chain(&item.outputs)
    {
        parameters.push((ident(&port.name, span), port.ty.clone()));
    }
    parameters.push((ident("dt", span), real_type(item, span)));
    parameters.push((ident("clock", span), time_clock(span)));
    let mut body = if item.def.block.states.is_empty() {
        item.def.block.step.clone().unwrap_or_default()
    } else {
        crate::states::leaf_step(&item.def.block, span)
    };
    strip_units_in_stmts(&mut body);
    body.push(Stmt::Return(pack_values(item, span)));
    Function {
        name: ident(&helper_name(&item.def, "step"), span),
        exported: false,
        type_params: Vec::new(),
        parameters,
        result: packed_type(item),
        body,
    }
}

fn leaf_init(project: &Project, item: &Checked) -> Result<Function, Diagnostic> {
    let span = item.def.block.name.span;
    let parameters = item
        .params
        .iter()
        .chain(&item.calibrations)
        .map(|port| (ident(&port.name, span), port.ty.clone()))
        .collect();
    let mut body = Vec::new();
    for port in item.vars.iter().chain(&item.outputs) {
        body.push(Stmt::Assign(
            vec![ident(&port.name, span)],
            match &port.default {
                Some(default) => convert_default(strip_unit(default), &port.ty),
                None => zero_value(project, item, &port.ty, span)?,
            },
        ));
    }
    if let Some(init) = &item.def.block.init {
        let mut init = init.clone();
        strip_units_in_stmts(&mut init);
        body.extend(init);
    }
    if !item.def.block.states.is_empty() {
        body = crate::states::leaf_init(&item.def.block, body, span);
    }
    body.push(Stmt::Return(pack_values(item, span)));
    Ok(Function {
        name: ident(&helper_name(&item.def, "init"), span),
        exported: false,
        type_params: Vec::new(),
        parameters,
        result: packed_type(item),
        body,
    })
}

fn pack_values(item: &Checked, span: Span) -> Expr {
    let values = item
        .vars
        .iter()
        .chain(&item.outputs)
        .map(|port| expr_name(&port.name, span))
        .collect::<Vec<_>>();
    match values.as_slice() {
        [] => Expr {
            kind: ExprKind::Tuple(Vec::new()),
            span,
        },
        [value] => value.clone(),
        _ => Expr {
            kind: ExprKind::Tuple(values),
            span,
        },
    }
}

fn packed_type(item: &Checked) -> TypeRef {
    let types = item
        .vars
        .iter()
        .chain(&item.outputs)
        .map(|port| port.ty.clone())
        .collect::<Vec<_>>();
    match types.as_slice() {
        [] => TypeRef::Tuple(Vec::new()),
        [ty] => ty.clone(),
        _ => TypeRef::Tuple(types),
    }
}

fn helper_name(def: &Def, kind: &str) -> String {
    format!("__b{}_{}_{kind}", def.file, def.block.name.text)
}

fn default_calibration(fields: &[CalField], span: Span) -> Function {
    Function {
        name: ident("default_calibration", span),
        exported: true,
        type_params: Vec::new(),
        parameters: Vec::new(),
        result: named("Calibration", span),
        body: vec![Stmt::Return(Expr {
            kind: ExprKind::Call(
                ident("Calibration", span),
                fields
                    .iter()
                    .map(|field| {
                        (
                            Some(ident(&field.name, span)),
                            convert_default(field.default.clone(), &field.ty),
                        )
                    })
                    .collect(),
            ),
            span,
        })],
    }
}

fn calibration_fields(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
    overrides: &BTreeMap<String, Expr>,
) -> Result<Vec<CalField>, Diagnostic> {
    let mut fields = Vec::new();
    for port in &item.calibrations {
        let default = overrides
            .get(&port.name)
            .cloned()
            .or_else(|| port.default.clone())
            .expect("calibration default");
        fields.push(CalField {
            name: calibration_field(prefix, &port.name),
            ty: port.ty.clone(),
            default: strip_unit(&default),
        });
    }
    if item.def.block.instances.is_empty() {
        return Ok(fields);
    }
    let bound = bind_instances(project, checked, item)?;
    for instance in bound {
        let target = &checked[&instance.key];
        fields.extend(calibration_fields(
            project,
            checked,
            target,
            &join(prefix, &instance.name),
            &instance.calibrations,
        )?);
    }
    Ok(fields)
}

fn calibration_field(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        field_name(&join(prefix, name))
    }
}

fn load_calibration(body: &mut Vec<Stmt>, fields: &[CalField], source: &str, span: Span) {
    if fields.is_empty() {
        return;
    }
    body.push(Stmt::Assign(
        vec![ident("calibration", span)],
        if source == "default_calibration" {
            Expr {
                kind: ExprKind::Call(ident("default_calibration", span), Vec::new()),
                span,
            }
        } else {
            field_expr(source, "calibration", span)
        },
    ));
    for field in fields {
        body.push(Stmt::Assign(
            vec![ident(&field.name, span)],
            field_expr("calibration", &field.name, span),
        ));
    }
}

fn state_record(fields: &[(String, TypeRef)], calibrations: &[CalField], span: Span) -> Expr {
    let mut arguments = Vec::new();
    if !calibrations.is_empty() {
        arguments.push((
            Some(ident("calibration", span)),
            expr_name("calibration", span),
        ));
    }
    arguments.extend(
        fields
            .iter()
            .map(|(field, _)| (Some(ident(field, span)), expr_name(field, span))),
    );
    Expr {
        kind: ExprKind::Call(ident("State", span), arguments),
        span,
    }
}

fn composite_init(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    state_fields: &[(String, TypeRef)],
    calibrations: &[CalField],
    span: Span,
) -> Result<Function, Diagnostic> {
    let mut body = Vec::new();
    load_calibration(&mut body, calibrations, "default_calibration", span);
    for (name, ty) in state_fields {
        body.push(Stmt::Assign(
            vec![ident(name, span)],
            zero_value(project, item, ty, span)?,
        ));
    }
    if item.def.block.instances.is_empty() {
        call_leaf_init(project, &mut body, item, "", span)?;
        unpack_state(&mut body, state_fields, "started", span);
    } else {
        init_instances(project, checked, item, "", &mut body, span)?;
    }
    body.push(Stmt::Return(state_record(state_fields, calibrations, span)));
    Ok(Function {
        name: ident("init", span),
        exported: true,
        type_params: Vec::new(),
        parameters: Vec::new(),
        result: named("State", span),
        body,
    })
}

fn init_instances(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
    body: &mut Vec<Stmt>,
    span: Span,
) -> Result<(), Diagnostic> {
    let bound = bind_instances(project, checked, item)?;
    for instance in bound {
        let target = &checked[&instance.key];
        let path = join(prefix, &instance.name);
        if target.def.block.instances.is_empty() {
            call_leaf_init_with(body, target, &path, &instance.params, span);
            let fields = state_fields(project, checked, target, &path)?;
            unpack_state(
                body,
                &fields,
                &format!("{}_started", field_name(&path)),
                span,
            );
        } else {
            init_instances(project, checked, target, &path, body, span)?;
        }
    }
    Ok(())
}

fn call_leaf_init(
    project: &Project,
    body: &mut Vec<Stmt>,
    item: &Checked,
    path: &str,
    span: Span,
) -> Result<(), Diagnostic> {
    let mut params = BTreeMap::new();
    for param in &item.params {
        let value = match &param.default {
            Some(default) => strip_unit(default),
            None => zero_value(project, item, &param.ty, span)?,
        };
        params.insert(param.name.clone(), value);
    }
    call_leaf_init_with(body, item, path, &params, span);
    Ok(())
}

fn call_leaf_init_with(
    body: &mut Vec<Stmt>,
    item: &Checked,
    path: &str,
    params: &BTreeMap<String, Expr>,
    span: Span,
) {
    let started = if path.is_empty() {
        "started".into()
    } else {
        format!("{}_started", field_name(path))
    };
    let mut arguments = item
        .params
        .iter()
        .map(|param| (None, params[&param.name].clone()))
        .collect::<Vec<_>>();
    for port in &item.calibrations {
        arguments.push((None, expr_name(&calibration_field(path, &port.name), span)));
    }
    body.push(Stmt::Assign(
        vec![ident(&started, span)],
        Expr {
            kind: ExprKind::Call(ident(&helper_name(&item.def, "init"), span), arguments),
            span,
        },
    ));
}

fn composite_step(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    state_fields: &[(String, TypeRef)],
    output_ty: &TypeRef,
    period_ns: i64,
    span: Span,
) -> Result<Function, Diagnostic> {
    let calibrations = calibration_fields(project, checked, item, "", &BTreeMap::new())?;
    let mut body = Vec::new();
    load_calibration(&mut body, &calibrations, "previous", span);
    for (name, _) in state_fields {
        body.push(Stmt::Assign(
            vec![ident(name, span)],
            field_expr("previous", name, span),
        ));
    }
    for port in &item.inputs {
        body.push(Stmt::Assign(
            vec![ident(&port.name, span)],
            field_expr("input", &port.name, span),
        ));
    }
    body.push(Stmt::Assign(
        vec![ident("dt", span)],
        dt_expr(item, period_ns, span),
    ));
    if item.def.block.instances.is_empty() {
        run_leaf(project, &mut body, item, "", &BTreeMap::new(), span)?;
        let fields = state_fields
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        unpack_names(&mut body, &fields, "updated", span);
    } else {
        run_composite(project, checked, item, "", &mut body, span)?;
    }
    let output = if item.outputs.len() == 1 {
        expr_name(&field_name(&item.outputs[0].name), span)
    } else {
        Expr {
            kind: ExprKind::Call(
                ident("Output", span),
                item.outputs
                    .iter()
                    .map(|port| {
                        (
                            Some(ident(&port.name, span)),
                            expr_name(&field_name(&port.name), span),
                        )
                    })
                    .collect(),
            ),
            span,
        }
    };
    body.push(Stmt::Return(Expr {
        kind: ExprKind::Tuple(vec![
            state_record(state_fields, &calibrations, span),
            output,
        ]),
        span,
    }));
    Ok(Function {
        name: ident("step", span),
        exported: true,
        type_params: Vec::new(),
        parameters: vec![
            (ident("previous", span), named("State", span)),
            (ident("input", span), named("Input", span)),
            (ident("clock", span), time_clock(span)),
        ],
        result: TypeRef::Tuple(vec![named("State", span), output_ty.clone()]),
        body,
    })
}

fn run_composite(
    project: &Project,
    checked: &BTreeMap<String, Checked>,
    item: &Checked,
    prefix: &str,
    body: &mut Vec<Stmt>,
    span: Span,
) -> Result<(), Diagnostic> {
    let bound = bind_instances(project, checked, item)?;
    let links = connections(item, checked, &bound)?;
    let order = schedule(item, checked, &bound, &links)?;
    let delayed: Vec<_> = order
        .iter()
        .filter(|name| {
            let instance = bound.iter().find(|item| item.name == **name).unwrap();
            runs_after_producers(&checked[&instance.key])
        })
        .cloned()
        .collect();
    let direct: Vec<_> = order
        .iter()
        .filter(|name| !delayed.contains(name))
        .cloned()
        .collect();
    for name in direct.iter().chain(delayed.iter()) {
        let instance = bound.iter().find(|item| item.name == *name).unwrap();
        copy_inputs(item, &links, instance, prefix, body, span);
        let target = &checked[&instance.key];
        let path = join(prefix, name);
        if target.def.block.instances.is_empty() {
            run_leaf(project, body, target, &path, &instance.params, span)?;
            let fields = state_fields(project, checked, target, &path)?;
            unpack_state(
                body,
                &fields,
                &format!("{}_updated", field_name(&path)),
                span,
            );
        } else {
            run_composite(project, checked, target, &path, body, span)?;
        }
    }
    for (source, destination, _) in &links {
        if destination.instance.is_none() {
            body.push(Stmt::Assign(
                vec![ident(&field_name(&join(prefix, &destination.port)), span)],
                expr_name(&source_local(prefix, source), span),
            ));
        }
    }
    Ok(())
}

fn copy_inputs(
    item: &Checked,
    links: &[(Endpoint, Endpoint, Span)],
    instance: &Bound,
    prefix: &str,
    body: &mut Vec<Stmt>,
    span: Span,
) {
    let _ = item;
    for (source, destination, _) in links {
        if destination.instance.as_deref() == Some(instance.name.as_str()) {
            body.push(Stmt::Assign(
                vec![ident(
                    &format!(
                        "{}_{}",
                        field_name(&join(prefix, &instance.name)),
                        destination.port
                    ),
                    span,
                )],
                expr_name(&source_local(prefix, source), span),
            ));
        }
    }
}

fn source_local(prefix: &str, source: &Endpoint) -> String {
    match &source.instance {
        Some(instance) => format!("{}_{}", field_name(&join(prefix, instance)), source.port),
        None => field_name(&join(prefix, &source.port)),
    }
}

fn run_leaf(
    project: &Project,
    body: &mut Vec<Stmt>,
    item: &Checked,
    path: &str,
    params: &BTreeMap<String, Expr>,
    span: Span,
) -> Result<(), Diagnostic> {
    let mut args = Vec::new();
    for param in &item.params {
        let value = if let Some(value) = params.get(&param.name) {
            value.clone()
        } else if let Some(default) = &param.default {
            strip_unit(default)
        } else {
            zero_value(project, item, &param.ty, span)?
        };
        args.push((None, value));
    }
    for port in &item.calibrations {
        args.push((None, expr_name(&calibration_field(path, &port.name), span)));
    }
    for port in &item.inputs {
        let local = if path.is_empty() {
            port.name.clone()
        } else {
            format!("{}_{}", field_name(path), port.name)
        };
        args.push((None, expr_name(&local, span)));
    }
    for port in item.vars.iter().chain(&item.outputs) {
        args.push((None, expr_name(&field_name(&join(path, &port.name)), span)));
    }
    args.push((None, expr_name("dt", span)));
    args.push((None, expr_name("clock", span)));
    let updated = if path.is_empty() {
        "updated".into()
    } else {
        format!("{}_updated", field_name(path))
    };
    body.push(Stmt::Assign(
        vec![ident(&updated, span)],
        Expr {
            kind: ExprKind::Call(ident(&helper_name(&item.def, "step"), span), args),
            span,
        },
    ));
    Ok(())
}

fn unpack_state(body: &mut Vec<Stmt>, fields: &[(String, TypeRef)], source: &str, span: Span) {
    let names = fields
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    unpack_names(body, &names, source, span);
}

fn unpack_names(body: &mut Vec<Stmt>, names: &[String], source: &str, span: Span) {
    match names {
        [] => {}
        [name] => body.push(Stmt::Assign(
            vec![ident(name, span)],
            expr_name(source, span),
        )),
        _ => body.push(Stmt::Assign(
            names.iter().map(|name| ident(name, span)).collect(),
            expr_name(source, span),
        )),
    }
}

fn field_name(path: &str) -> String {
    path.replace('.', "_")
}

fn scope_mut<'a>(
    project: &'a mut Project,
    file: usize,
    module: Option<&str>,
) -> &'a mut syntax::Scope {
    match module {
        Some(module) => project.sources[file]
            .ast
            .modules
            .iter_mut()
            .find(|item| item.name.text == module)
            .map(|item| &mut item.scope)
            .unwrap(),
        None => &mut project.sources[file].ast.root,
    }
}

fn ident(text: &str, span: Span) -> Name {
    Name {
        text: text.into(),
        span,
    }
}

fn dt_expr(item: &Checked, period_ns: i64, span: Span) -> Expr {
    let seconds = if period_ns == 0 {
        0.0
    } else {
        period_ns as f64 / 1_000_000_000.0
    };
    let ty = real_type(item, span);
    match &ty {
        TypeRef::Named(name) if name.text == "F32" => Expr {
            kind: ExprKind::F32(seconds as f32),
            span,
        },
        TypeRef::Fixed { .. } => Expr {
            kind: ExprKind::Convert(
                ty,
                Box::new(Expr {
                    kind: ExprKind::F64(seconds),
                    span,
                }),
            ),
            span,
        },
        _ => Expr {
            kind: ExprKind::F64(seconds),
            span,
        },
    }
}

fn real_type(item: &Checked, span: Span) -> TypeRef {
    let mut found = Vec::new();
    for port in item
        .params
        .iter()
        .chain(&item.calibrations)
        .chain(&item.inputs)
        .chain(&item.outputs)
        .chain(&item.vars)
    {
        match &port.ty {
            TypeRef::Named(name) if matches!(name.text.as_str(), "F32" | "F64") => {
                found.push(port.ty.clone());
            }
            TypeRef::Fixed { .. } => found.push(port.ty.clone()),
            _ => {}
        }
    }
    found.dedup_by(|left, right| type_key(left) == type_key(right));
    if found.len() == 1 {
        found.pop().unwrap()
    } else if found
        .iter()
        .all(|ty| matches!(ty, TypeRef::Named(name) if name.text == "F32"))
        && !found.is_empty()
    {
        named("F32", span)
    } else {
        named("F64", span)
    }
}

fn named(text: &str, span: Span) -> TypeRef {
    TypeRef::Named(ident(text, span))
}

fn time_clock(span: Span) -> TypeRef {
    TypeRef::Named(Name {
        text: "Time.Clock".into(),
        span,
    })
}

fn expr_name(text: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Name(ident(text, span)),
        span,
    }
}

fn field_expr(base: &str, field: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Field(Box::new(expr_name(base, span)), ident(field, span)),
        span,
    }
}

fn zero_value(
    project: &Project,
    item: &Checked,
    ty: &TypeRef,
    span: Span,
) -> Result<Expr, Diagnostic> {
    match ty {
        TypeRef::Named(name)
            if !matches!(
                name.text.as_str(),
                "Bool" | "I64" | "F32" | "F64" | "Duration" | "Instant"
            ) =>
        {
            if let Some(record) = find_record(project, item, name) {
                let mut arguments = Vec::new();
                for (field, field_ty) in &record.fields {
                    arguments.push((
                        Some(field.clone()),
                        zero_value(project, item, field_ty, span)?,
                    ));
                }
                return Ok(Expr {
                    kind: ExprKind::Call(name.clone(), arguments),
                    span,
                });
            }
            if let Some(variant) = find_enum_variant(project, item, name) {
                return Ok(Expr {
                    kind: ExprKind::Call(variant, Vec::new()),
                    span,
                });
            }
            Err(Diagnostic::new(
                "E0101",
                name.span,
                format!("unknown type '{}'", name.text),
            ))
        }
        TypeRef::Vector(inner, size) => {
            let mut items = Vec::new();
            for _ in 0..*size {
                items.push(zero_value(project, item, inner, span)?);
            }
            Ok(Expr {
                kind: ExprKind::Vector(items),
                span,
            })
        }
        TypeRef::Matrix(inner, rows, cols) => {
            let mut matrix_rows = Vec::new();
            for _ in 0..*rows {
                let mut row = Vec::new();
                for _ in 0..*cols {
                    row.push(zero_value(project, item, inner, span)?);
                }
                matrix_rows.push(row);
            }
            Ok(Expr {
                kind: ExprKind::Matrix(matrix_rows),
                span,
            })
        }
        TypeRef::Apply(name, _) => Err(Diagnostic::new(
            "E0101",
            name.span,
            format!("unknown type '{}'", name.text),
        )),
        TypeRef::Tuple(items) => {
            let mut values = Vec::new();
            for inner in items {
                values.push(zero_value(project, item, inner, span)?);
            }
            Ok(Expr {
                kind: ExprKind::Tuple(values),
                span,
            })
        }
        _ => Ok(zero(ty, span)),
    }
}

fn find_record<'a>(
    project: &'a Project,
    item: &Checked,
    name: &Name,
) -> Option<&'a syntax::Record> {
    let source = &project.sources[item.def.file];
    let local = |scope: &'a syntax::Scope, text: &str| {
        scope.records.iter().find(|record| record.name.text == text)
    };
    if let Some((module, member)) = name.text.split_once('.') {
        if let Some(record) = source
            .ast
            .modules
            .iter()
            .find(|entry| entry.name.text == module)
            .and_then(|entry| local(&entry.scope, member))
        {
            return Some(record);
        }
        return source
            .ast
            .imports
            .iter()
            .zip(&source.imports)
            .find(|(import, _)| import.module.text == module)
            .and_then(|(_, &file)| {
                project.sources[file]
                    .ast
                    .modules
                    .iter()
                    .find(|entry| entry.name.text == module)
                    .and_then(|entry| local(&entry.scope, member))
            });
    }
    if let Some(module) = &item.def.module {
        if let Some(record) = source
            .ast
            .modules
            .iter()
            .find(|entry| entry.name.text == *module)
            .and_then(|entry| local(&entry.scope, &name.text))
        {
            return Some(record);
        }
    }
    local(&source.ast.root, &name.text)
}

fn find_enum_variant<'a>(project: &'a Project, item: &Checked, name: &Name) -> Option<Name> {
    let source = &project.sources[item.def.file];
    let local = |scope: &'a syntax::Scope, text: &str| {
        scope.enums.iter().find(|entry| entry.name.text == text)
    };
    let found = if let Some((module, member)) = name.text.split_once('.') {
        source
            .ast
            .modules
            .iter()
            .find(|entry| entry.name.text == module)
            .and_then(|entry| local(&entry.scope, member))
            .or_else(|| {
                source
                    .ast
                    .imports
                    .iter()
                    .zip(&source.imports)
                    .find(|(import, _)| import.module.text == module)
                    .and_then(|(_, &file)| {
                        project.sources[file]
                            .ast
                            .modules
                            .iter()
                            .find(|entry| entry.name.text == module)
                            .and_then(|entry| local(&entry.scope, member))
                    })
            })
    } else if let Some(module) = &item.def.module {
        source
            .ast
            .modules
            .iter()
            .find(|entry| entry.name.text == *module)
            .and_then(|entry| local(&entry.scope, &name.text))
            .or_else(|| local(&source.ast.root, &name.text))
    } else {
        local(&source.ast.root, &name.text)
    }?;
    let (variant, payload) = found.variants.first()?;
    if !payload.is_empty() {
        return None;
    }
    Some(Name {
        text: format!("{}.{}", name.text, variant.text),
        span: name.span,
    })
}

fn zero(ty: &TypeRef, span: Span) -> Expr {
    match ty {
        TypeRef::Named(name) if name.text == "Bool" => Expr {
            kind: ExprKind::Bool(false),
            span,
        },
        TypeRef::Named(name) if name.text == "I64" => Expr {
            kind: ExprKind::I64(0),
            span,
        },
        TypeRef::Named(name) if name.text == "F32" => Expr {
            kind: ExprKind::F32(0.0),
            span,
        },
        TypeRef::Named(name) if name.text == "F64" => Expr {
            kind: ExprKind::F64(0.0),
            span,
        },
        TypeRef::Named(name) if name.text == "Duration" || name.text == "Instant" => Expr {
            kind: ExprKind::Duration(0),
            span,
        },
        TypeRef::Vector(item, size) => Expr {
            kind: ExprKind::Vector((0..*size).map(|_| zero(item, span)).collect()),
            span,
        },
        TypeRef::Matrix(item, rows, cols) => Expr {
            kind: ExprKind::Matrix(
                (0..*rows)
                    .map(|_| (0..*cols).map(|_| zero(item, span)).collect())
                    .collect(),
            ),
            span,
        },
        TypeRef::Tuple(items) => Expr {
            kind: ExprKind::Tuple(items.iter().map(|item| zero(item, span)).collect()),
            span,
        },
        TypeRef::Named(name) => Expr {
            kind: ExprKind::Call(name.clone(), Vec::new()),
            span,
        },
        TypeRef::List(_) => Expr {
            kind: ExprKind::I64(0),
            span,
        },
        TypeRef::Apply(_, _) => Expr {
            kind: ExprKind::I64(0),
            span,
        },
        TypeRef::Fixed { .. } => Expr {
            kind: ExprKind::Convert(
                ty.clone(),
                Box::new(Expr {
                    kind: ExprKind::I64(0),
                    span,
                }),
            ),
            span,
        },
    }
}

fn strip_unit(expr: &Expr) -> Expr {
    match &expr.kind {
        ExprKind::Unit(inner, _) => strip_unit(inner),
        _ => expr.clone(),
    }
}

fn read_range(low: &Expr, high: &Expr, span: Span) -> Result<(f64, f64), Diagnostic> {
    let Some(low) = crate::ranges::const_number(low) else {
        return Err(Diagnostic::new(
            "E0221",
            span,
            "a port range needs constant bounds, such as `in 0.0..1.0`",
        ));
    };
    let Some(high) = crate::ranges::const_number(high) else {
        return Err(Diagnostic::new(
            "E0221",
            span,
            "a port range needs constant bounds, such as `in 0.0..1.0`",
        ));
    };
    if low > high {
        return Err(Diagnostic::new(
            "E0221",
            span,
            format!("port range {low}..{high} is empty"),
        ));
    }
    Ok((low, high))
}

fn convert_default(expr: Expr, ty: &TypeRef) -> Expr {
    let span = expr.span;
    let number = match &expr.kind {
        ExprKind::I64(value) => Some(*value as f64),
        ExprKind::F32(value) => Some(f64::from(*value)),
        ExprKind::F64(value) => Some(*value),
        ExprKind::Unary(Unary::Neg, inner) => match &inner.kind {
            ExprKind::I64(value) => Some(-(*value as f64)),
            ExprKind::F32(value) => Some(-f64::from(*value)),
            ExprKind::F64(value) => Some(-*value),
            _ => None,
        },
        _ => None,
    };
    match (ty, number) {
        (TypeRef::Named(name), Some(value)) if name.text == "F32" => Expr {
            kind: ExprKind::F32(value as f32),
            span,
        },
        (TypeRef::Named(name), Some(value)) if name.text == "F64" => Expr {
            kind: ExprKind::F64(value),
            span,
        },
        (TypeRef::Fixed { .. }, Some(value)) => Expr {
            kind: ExprKind::Convert(
                ty.clone(),
                Box::new(Expr {
                    kind: ExprKind::F64(value),
                    span,
                }),
            ),
            span,
        },
        _ => expr,
    }
}

fn strip_units_in_stmts(statements: &mut [Stmt]) {
    for statement in statements {
        match statement {
            Stmt::Assign(_, value)
            | Stmt::Evaluate(value)
            | Stmt::Return(value)
            | Stmt::Assert(value) => strip_units_in_expr(value),
            Stmt::For {
                first, last, body, ..
            } => {
                strip_units_in_expr(first);
                strip_units_in_expr(last);
                strip_units_in_stmts(body);
            }
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    strip_units_in_expr(condition);
                    strip_units_in_stmts(body);
                }
                strip_units_in_stmts(otherwise);
            }
            Stmt::Match { value, arms } => {
                strip_units_in_expr(value);
                for arm in arms {
                    strip_units_in_stmts(&mut arm.body);
                }
            }
        }
    }
}

fn strip_units_in_expr(expr: &mut Expr) {
    match &mut expr.kind {
        ExprKind::Unit(inner, _) => {
            strip_units_in_expr(inner);
            *expr = *inner.clone();
        }
        ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) | ExprKind::Convert(_, inner) => {
            strip_units_in_expr(inner)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            strip_units_in_expr(base);
            strip_units_in_expr(index);
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            for item in items {
                strip_units_in_expr(item);
            }
        }
        ExprKind::Matrix(rows) => {
            for item in rows.iter_mut().flatten() {
                strip_units_in_expr(item);
            }
        }
        ExprKind::Call(_, arguments) => {
            for (_, value) in arguments {
                strip_units_in_expr(value);
            }
        }
        ExprKind::If(condition, then, otherwise) => {
            strip_units_in_expr(condition);
            strip_units_in_expr(then);
            strip_units_in_expr(otherwise);
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            strip_units_in_expr(left);
            strip_units_in_expr(right);
            strip_units_in_expr(tolerance);
        }
        _ => {}
    }
}

fn reject_writes(statements: &[Stmt], ports: &[PortInfo], kind: &str) -> Result<(), Diagnostic> {
    let names: BTreeSet<_> = ports.iter().map(|port| port.name.as_str()).collect();
    walk_assigns(statements, &mut |name| {
        if names.contains(name.text.as_str()) {
            Err(Diagnostic::new(
                "E0221",
                name.span,
                format!("{kind} '{}' is read-only", name.text),
            ))
        } else {
            Ok(())
        }
    })
}

fn reject_reserved(statements: &[Stmt]) -> Result<(), Diagnostic> {
    walk_assigns(statements, &mut |name| {
        if matches!(name.text.as_str(), "dt" | "clock") {
            Err(Diagnostic::new(
                "E0221",
                name.span,
                format!("'{}' is read-only", name.text),
            ))
        } else {
            Ok(())
        }
    })
}

fn reject_state_reserved(statements: &[Stmt]) -> Result<(), Diagnostic> {
    walk_assigns(statements, &mut |name| {
        if crate::states::reserved_name(&name.text) {
            Err(Diagnostic::new(
                "E0221",
                name.span,
                format!("'{}' is reserved for the state machine", name.text),
            ))
        } else {
            Ok(())
        }
    })
}

fn walk_assigns(
    statements: &[Stmt],
    visit: &mut impl FnMut(&Name) -> Result<(), Diagnostic>,
) -> Result<(), Diagnostic> {
    for statement in statements {
        match statement {
            Stmt::Assign(names, _) => {
                for name in names {
                    visit(name)?;
                }
            }
            Stmt::For { body, .. } => walk_assigns(body, visit)?,
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    walk_assigns(body, visit)?;
                }
                walk_assigns(otherwise, visit)?;
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    walk_assigns(&arm.body, visit)?;
                }
            }
            Stmt::Evaluate(_) | Stmt::Return(_) | Stmt::Assert(_) => {}
        }
    }
    Ok(())
}

fn assigned_every_path(statements: &[Stmt], name: &str) -> bool {
    let mut assigned = false;
    for statement in statements {
        match statement {
            Stmt::Assign(names, _) if names.iter().any(|item| item.text == name) => assigned = true,
            Stmt::If {
                branches,
                otherwise,
            } => {
                assigned |= !otherwise.is_empty()
                    && branches
                        .iter()
                        .all(|(_, body)| assigned_every_path(body, name))
                    && assigned_every_path(otherwise, name);
            }
            Stmt::Match { arms, .. } => {
                assigned |=
                    !arms.is_empty() && arms.iter().all(|arm| assigned_every_path(&arm.body, name));
            }
            _ => {}
        }
    }
    assigned
}

fn feedthrough_of(
    statements: &[Stmt],
    inputs: &[PortInfo],
    outputs: &[PortInfo],
    vars: &[PortInfo],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut deps: BTreeMap<String, BTreeSet<String>> = inputs
        .iter()
        .map(|port| (port.name.clone(), BTreeSet::from([port.name.clone()])))
        .collect();
    let state: BTreeSet<String> = vars.iter().map(|port| port.name.clone()).collect();
    walk_feedthrough(statements, &mut deps, &state);
    outputs
        .iter()
        .map(|output| {
            (
                output.name.clone(),
                deps.get(&output.name).cloned().unwrap_or_default(),
            )
        })
        .collect()
}

fn walk_feedthrough(
    statements: &[Stmt],
    deps: &mut BTreeMap<String, BTreeSet<String>>,
    state: &BTreeSet<String>,
) {
    for statement in statements {
        match statement {
            Stmt::Assign(names, value) => {
                let used = expr_deps(value, deps);
                for name in names {
                    if state.contains(&name.text) {
                        continue;
                    }
                    deps.insert(name.text.clone(), used.clone());
                }
            }
            Stmt::For { body, .. } => walk_feedthrough(body, deps, state),
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    let _ = expr_deps(condition, deps);
                    walk_feedthrough(body, deps, state);
                }
                walk_feedthrough(otherwise, deps, state);
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    walk_feedthrough(&arm.body, deps, state);
                }
            }
            Stmt::Evaluate(_) | Stmt::Return(_) | Stmt::Assert(_) => {}
        }
    }
}

fn fill_composite_feedthrough(project: &Project, checked: &mut BTreeMap<String, Checked>) {
    for _ in 0..checked.len().saturating_add(1) {
        let mut changed = false;
        let keys: Vec<_> = checked.keys().cloned().collect();
        for key in keys {
            if checked[&key].def.block.instances.is_empty() {
                continue;
            }
            let item = checked[&key].clone();
            let Ok(bound) = bind_instances(project, checked, &item) else {
                continue;
            };
            let Ok(links) = connections(&item, checked, &bound) else {
                continue;
            };
            let feedthrough = composite_feedthrough(&item, checked, &bound, &links);
            if checked[&key].feedthrough != feedthrough {
                checked.get_mut(&key).unwrap().feedthrough = feedthrough;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn composite_feedthrough(
    item: &Checked,
    checked: &BTreeMap<String, Checked>,
    bound: &[Bound],
    links: &[(Endpoint, Endpoint, Span)],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for input in &item.inputs {
        deps.insert(input.name.clone(), BTreeSet::from([input.name.clone()]));
    }
    for instance in bound {
        let child = &checked[&instance.key];
        for port in child.inputs.iter().chain(&child.outputs) {
            deps.entry(format!("{}.{}", instance.name, port.name))
                .or_default();
        }
    }
    for output in &item.outputs {
        deps.entry(output.name.clone()).or_default();
    }
    for _ in 0..deps.len().saturating_add(1) {
        let mut changed = false;
        for (source, destination, _) in links {
            let from = deps.get(&endpoint_key(source)).cloned().unwrap_or_default();
            let entry = deps.entry(endpoint_key(destination)).or_default();
            let before = entry.len();
            entry.extend(from);
            changed |= entry.len() != before;
        }
        for instance in bound {
            let child = &checked[&instance.key];
            for (output, inputs) in &child.feedthrough {
                let mut incoming = BTreeSet::new();
                for input in inputs {
                    if let Some(found) = deps.get(&format!("{}.{}", instance.name, input)) {
                        incoming.extend(found.iter().cloned());
                    }
                }
                let entry = deps
                    .entry(format!("{}.{}", instance.name, output))
                    .or_default();
                let before = entry.len();
                entry.extend(incoming);
                changed |= entry.len() != before;
            }
        }
        if !changed {
            break;
        }
    }
    item.outputs
        .iter()
        .map(|output| {
            (
                output.name.clone(),
                deps.get(&output.name).cloned().unwrap_or_default(),
            )
        })
        .collect()
}

fn endpoint_key(endpoint: &Endpoint) -> String {
    match &endpoint.instance {
        Some(instance) => format!("{instance}.{}", endpoint.port),
        None => endpoint.port.clone(),
    }
}

fn expr_deps(expr: &Expr, deps: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    match &expr.kind {
        ExprKind::Name(name) => deps.get(&name.text).cloned().unwrap_or_default(),
        ExprKind::Unit(inner, _) | ExprKind::Unary(_, inner) | ExprKind::Field(inner, _) => {
            expr_deps(inner, deps)
        }
        ExprKind::Index(base, index) | ExprKind::Binary(_, base, index) => {
            let mut used = expr_deps(base, deps);
            used.extend(expr_deps(index, deps));
            used
        }
        ExprKind::If(condition, then, otherwise) => {
            let mut used = expr_deps(condition, deps);
            used.extend(expr_deps(then, deps));
            used.extend(expr_deps(otherwise, deps));
            used
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => items
            .iter()
            .flat_map(|item| expr_deps(item, deps))
            .collect(),
        ExprKind::Matrix(rows) => rows
            .iter()
            .flatten()
            .flat_map(|item| expr_deps(item, deps))
            .collect(),
        ExprKind::Call(_, arguments) => arguments
            .iter()
            .flat_map(|(_, value)| expr_deps(value, deps))
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn check_units(
    statements: &[Stmt],
    params: &[PortInfo],
    calibrations: &[PortInfo],
    inputs: &[PortInfo],
    outputs: &[PortInfo],
    vars: &[PortInfo],
) -> Result<(), Diagnostic> {
    let mut units = BTreeMap::new();
    for port in params
        .iter()
        .chain(calibrations)
        .chain(inputs)
        .chain(outputs)
        .chain(vars)
    {
        if let Some(unit) = &port.unit {
            units.insert(port.name.clone(), unit.clone());
        }
    }
    // An initial value or default must carry the unit of its port. A bare number takes the port's
    // unit; a number in another unit is a mistake.
    for port in params
        .iter()
        .chain(calibrations)
        .chain(inputs)
        .chain(outputs)
        .chain(vars)
    {
        let (Some(expected), Some(default)) = (&port.unit, &port.default) else {
            continue;
        };
        if let Some(actual) = expr_unit(default, &units)? {
            if &actual != expected {
                return Err(Diagnostic::new(
                    "E0220",
                    default.span,
                    format!(
                        "unit mismatch: '{}' is [{}], its initial value is [{}]",
                        port.name,
                        expected.display(),
                        actual.display()
                    ),
                ));
            }
        }
    }
    walk_units(statements, &mut units)
}

fn walk_units(statements: &[Stmt], units: &mut BTreeMap<String, Unit>) -> Result<(), Diagnostic> {
    for statement in statements {
        match statement {
            Stmt::Assign(names, value) => {
                let unit = expr_unit(value, units)?;
                if let [name] = names.as_slice() {
                    if let (Some(expected), Some(actual)) = (units.get(&name.text), unit.as_ref()) {
                        if expected != actual {
                            return Err(Diagnostic::new(
                                "E0220",
                                value.span,
                                format!(
                                    "unit mismatch: expected [{}], found [{}]",
                                    expected.display(),
                                    actual.display()
                                ),
                            ));
                        }
                    } else if let Some(actual) = unit {
                        units.entry(name.text.clone()).or_insert(actual);
                    }
                }
            }
            Stmt::For { body, .. } => walk_units(body, units)?,
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    walk_units(body, units)?;
                }
                walk_units(otherwise, units)?;
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    walk_units(&arm.body, units)?;
                }
            }
            Stmt::Evaluate(value) | Stmt::Return(value) | Stmt::Assert(value) => {
                expr_unit(value, units)?;
            }
        }
    }
    Ok(())
}

fn expr_unit(expr: &Expr, units: &BTreeMap<String, Unit>) -> Result<Option<Unit>, Diagnostic> {
    match &expr.kind {
        ExprKind::Unit(inner, annotation) => {
            let declared = Unit::parse(annotation)?;
            if let Some(inner) = expr_unit(inner, units)? {
                if inner != declared && !inner.is_dimensionless() {
                    return Err(Diagnostic::new(
                        "E0220",
                        expr.span,
                        format!(
                            "unit mismatch: expected [{}], found [{}]",
                            declared.display(),
                            inner.display()
                        ),
                    ));
                }
            }
            Ok(Some(declared))
        }
        ExprKind::Name(name) => Ok(units.get(&name.text).cloned()),
        ExprKind::Unary(Unary::Neg, inner) | ExprKind::Field(inner, _) => expr_unit(inner, units),
        ExprKind::Binary(op, left, right) => {
            let left_unit = expr_unit(left, units)?;
            let right_unit = expr_unit(right, units)?;
            match op {
                Binary::Add
                | Binary::Sub
                | Binary::Eq
                | Binary::Ne
                | Binary::Lt
                | Binary::Le
                | Binary::Gt
                | Binary::Ge => match (left_unit, right_unit) {
                    (Some(left), Some(right)) if left != right => Err(Diagnostic::new(
                        "E0220",
                        expr.span,
                        format!(
                            "unit mismatch: [{}] and [{}]",
                            left.display(),
                            right.display()
                        ),
                    )),
                    (Some(unit), _) | (_, Some(unit)) => Ok(Some(unit)),
                    _ => Ok(None),
                },
                Binary::Mul | Binary::ElMul => Ok(match (left_unit, right_unit) {
                    (Some(left), Some(right)) => Some(left.mul(&right)),
                    (Some(unit), None) | (None, Some(unit)) => Some(unit),
                    _ => None,
                }),
                Binary::Div | Binary::ElDiv => Ok(match (left_unit, right_unit) {
                    (Some(left), Some(right)) => Some(left.div(&right)),
                    (Some(unit), None) => Some(unit),
                    (None, Some(unit)) => Some(Unit::dimensionless().div(&unit)),
                    _ => None,
                }),
                _ => Ok(None),
            }
        }
        ExprKind::Call(_, arguments) => {
            for (_, value) in arguments {
                expr_unit(value, units)?;
            }
            Ok(None)
        }
        ExprKind::Tuple(items) | ExprKind::Vector(items) => {
            for item in items {
                expr_unit(item, units)?;
            }
            Ok(None)
        }
        ExprKind::Matrix(rows) => {
            for item in rows.iter().flatten() {
                expr_unit(item, units)?;
            }
            Ok(None)
        }
        ExprKind::Index(base, index) => {
            expr_unit(index, units)?;
            expr_unit(base, units)
        }
        ExprKind::If(condition, then, otherwise) => {
            expr_unit(condition, units)?;
            let then_unit = expr_unit(then, units)?;
            let otherwise_unit = expr_unit(otherwise, units)?;
            match (then_unit, otherwise_unit) {
                (Some(left), Some(right)) if left != right => Err(Diagnostic::new(
                    "E0220",
                    expr.span,
                    format!(
                        "unit mismatch: the branches are [{}] and [{}]",
                        left.display(),
                        right.display()
                    ),
                )),
                (Some(unit), _) | (_, Some(unit)) => Ok(Some(unit)),
                (None, None) => Ok(None),
            }
        }
        ExprKind::Approx {
            left,
            right,
            tolerance,
        } => {
            let left_unit = expr_unit(left, units)?;
            let right_unit = expr_unit(right, units)?;
            let tol_unit = expr_unit(tolerance, units)?;
            match (left_unit, right_unit, tol_unit) {
                (Some(left), Some(right), Some(tol)) if left != right || left != tol => {
                    Err(Diagnostic::new(
                        "E0220",
                        expr.span,
                        format!(
                            "unit mismatch: [{}], [{}] and [{}]",
                            left.display(),
                            right.display(),
                            tol.display()
                        ),
                    ))
                }
                (Some(unit), _, _) | (_, Some(unit), _) | (_, _, Some(unit)) => Ok(Some(unit)),
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}
