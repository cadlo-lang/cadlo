//! Block and state diagrams drawn from the checked block tree.

use crate::blocks::{self, Checked, Tree};

mod block_layout;
mod state_layout;
use crate::project::Project;
use serde_json::{json, Value};
use std::fmt::Write as _;

#[derive(Clone, Debug)]
pub struct Location {
    pub path: String,
    pub bundled: bool,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub location: Location,
}

#[derive(Clone, Debug)]
pub struct View {
    pub name: String,
    pub kind: String,
    pub svg: String,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
pub struct Document {
    pub path: String,
    pub block: String,
    pub views: Vec<View>,
}

impl Document {
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(&json!({
            "path": self.path,
            "block": self.block,
            "views": self.views.iter().map(view_json).collect::<Vec<_>>(),
        }))
        .expect("diagram JSON")
    }

    pub fn svg(&self) -> Option<&str> {
        self.views.first().map(|view| view.svg.as_str())
    }
}

fn view_json(view: &View) -> Value {
    json!({
        "name": view.name,
        "kind": view.kind,
        "svg": view.svg,
        "nodes": view.nodes.iter().map(|node| json!({
            "id": node.id,
            "kind": node.kind,
            "label": node.label,
            "location": {
                "path": node.location.path,
                "bundled": node.location.bundled,
                "line": node.location.line,
                "column": node.location.column,
                "endLine": node.location.end_line,
                "endColumn": node.location.end_column,
            }
        })).collect::<Vec<_>>(),
    })
}

pub fn build(project: &Project, tree: &Tree, path: &str) -> Result<Document, String> {
    build_named(project, tree, path, None)
}

pub(crate) fn build_named(
    project: &Project,
    tree: &Tree,
    path: &str,
    display_name: Option<&str>,
) -> Result<Document, String> {
    let Some(root_key) = &tree.root_key else {
        return Err("this source has no exported block to diagram".into());
    };
    let root = tree
        .checked
        .get(root_key)
        .ok_or("the exported block is missing from the checked tree")?;
    let name = display_name.unwrap_or(&root.def.block.name.text);
    let mut views = Vec::new();
    collect_views(
        project,
        tree,
        root,
        name,
        tree.period_text.as_deref(),
        &mut views,
    )?;
    if views.is_empty() {
        views.push(leaf_view(project, root, name));
    }
    Ok(Document {
        path: path.to_owned(),
        block: name.to_owned(),
        views,
    })
}

fn collect_views(
    project: &Project,
    tree: &Tree,
    item: &Checked,
    name: &str,
    period: Option<&str>,
    views: &mut Vec<View>,
) -> Result<(), String> {
    if !item.def.block.instances.is_empty() {
        views.push(block_view(project, tree, item, name, period)?);
        let bound = blocks::bind_instances(project, &tree.checked, item)
            .map_err(|error| project.render(error))?;
        for instance in bound {
            let child = &tree.checked[&instance.key];
            let child_name = format!("{name}.{}", instance.name);
            collect_views(project, tree, child, &child_name, None, views)?;
        }
    } else if !item.def.block.states.is_empty() {
        views.push(state_view(project, item, name)?);
    }
    Ok(())
}

fn block_view(
    project: &Project,
    tree: &Tree,
    item: &Checked,
    name: &str,
    period: Option<&str>,
) -> Result<View, String> {
    let bound = blocks::bind_instances(project, &tree.checked, item)
        .map_err(|error| project.render(error))?;
    let links =
        blocks::connections(item, &tree.checked, &bound).map_err(|error| project.render(error))?;
    let order = blocks::execution_order(item, &tree.checked, &bound, &links)
        .map_err(|error| project.render(error))?;

    let mut nodes = Vec::new();
    nodes.push(Node {
        id: format!("block:{name}"),
        kind: "block".into(),
        label: name.to_owned(),
        location: project.locate(item.def.block.name.span),
    });
    for port in item.inputs.iter().chain(&item.outputs) {
        nodes.push(Node {
            id: format!("port:{name}.{}", port.name),
            kind: "port".into(),
            label: port.name.clone(),
            location: project.locate(port.span),
        });
    }
    for instance in &item.def.block.instances {
        nodes.push(Node {
            id: format!("instance:{name}.{}", instance.name.text),
            kind: "block".into(),
            label: instance.name.text.clone(),
            location: project.locate(instance.span),
        });
    }
    for (index, connect) in item.def.block.connections.iter().enumerate() {
        nodes.push(Node {
            id: format!("connect:{name}.{index}"),
            kind: "port".into(),
            label: format!("{} -> {}", connect.source.text, connect.destination.text),
            location: project.locate(connect.span),
        });
    }

    let svg = block_layout::render(tree, item, name, period, &bound, &order, &links)?;
    Ok(View {
        name: name.to_owned(),
        kind: "blocks".into(),
        svg,
        nodes,
    })
}

fn state_view(project: &Project, item: &Checked, name: &str) -> Result<View, String> {
    let mut nodes = Vec::new();
    nodes.push(Node {
        id: format!("block:{name}"),
        kind: "block".into(),
        label: item.def.block.name.text.clone(),
        location: project.locate(item.def.block.name.span),
    });
    for state in &item.def.block.states {
        nodes.push(Node {
            id: format!("state:{name}.{}", state.name.text),
            kind: "state".into(),
            label: state.name.text.clone(),
            location: project.locate(state.span),
        });
        for (chain_index, chain) in state.transitions.iter().enumerate() {
            for (arm_index, arm) in chain.arms.iter().enumerate() {
                nodes.push(Node {
                    id: format!(
                        "transition:{name}.{}.{chain_index}.{arm_index}",
                        state.name.text
                    ),
                    kind: "transition".into(),
                    label: project.slice(arm.guard.span),
                    location: project.locate(arm.span),
                });
            }
        }
    }
    for (chain_index, chain) in item.def.block.any_transitions.iter().enumerate() {
        for (arm_index, arm) in chain.arms.iter().enumerate() {
            nodes.push(Node {
                id: format!("transition:{name}.any.{chain_index}.{arm_index}"),
                kind: "transition".into(),
                label: format!("* {}", project.slice(arm.guard.span)),
                location: project.locate(arm.span),
            });
        }
    }
    Ok(View {
        name: name.to_owned(),
        kind: "states".into(),
        svg: state_layout::render(project, item, name)?,
        nodes,
    })
}

fn leaf_view(project: &Project, item: &Checked, name: &str) -> View {
    let mut nodes = vec![Node {
        id: format!("block:{name}"),
        kind: "block".into(),
        label: item.def.block.name.text.clone(),
        location: project.locate(item.def.block.name.span),
    }];
    for port in item.inputs.iter().chain(&item.outputs) {
        nodes.push(Node {
            id: format!("port:{name}.{}", port.name),
            kind: "port".into(),
            label: port.name.clone(),
            location: project.locate(port.span),
        });
    }
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 360 160\" font-family=\"Inter, Helvetica, Arial, sans-serif\">",
    );
    let _ = write!(
        svg,
        "<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/><g data-id=\"block:{name}\"><rect x=\"120\" y=\"48\" width=\"120\" height=\"56\" rx=\"8\" fill=\"none\" stroke=\"#9c9a92\"/><text x=\"180\" y=\"80\" text-anchor=\"middle\" font-weight=\"600\">{}</text></g></svg>",
        escape(&item.def.block.name.text)
    );
    View {
        name: name.to_owned(),
        kind: "blocks".into(),
        svg,
        nodes,
    }
}

fn display_type(name: &str) -> String {
    for suffix in ["_F64", "_F32", "_I64", "_Bool"] {
        if let Some(base) = name.strip_suffix(suffix) {
            return base.to_owned();
        }
    }
    if let Some(index) = name.find("_Fixed_") {
        return name[..index].to_owned();
    }
    name.to_owned()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
