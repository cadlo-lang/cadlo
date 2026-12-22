//! Block and state diagrams drawn from the checked block tree.

use crate::blocks::{self, Checked, Tree};

mod block_layout;
use crate::project::Project;
use serde_json::{json, Value};
use std::collections::BTreeMap;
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
    let Some(root_key) = &tree.root_key else {
        return Err("this source has no exported block to diagram".into());
    };
    let root = tree
        .checked
        .get(root_key)
        .ok_or("the exported block is missing from the checked tree")?;
    let mut views = Vec::new();
    collect_views(
        project,
        tree,
        root,
        root.def.block.name.text.as_str(),
        tree.period_text.as_deref(),
        &mut views,
    )?;
    if views.is_empty() {
        views.push(leaf_view(project, root, &root.def.block.name.text));
    }
    Ok(Document {
        path: path.to_owned(),
        block: root.def.block.name.text.clone(),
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
            collect_views(project, tree, child, &instance.name, None, views)?;
        }
    } else if !item.def.block.states.is_empty() {
        views.push(state_view(project, item, name));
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

fn state_view(project: &Project, item: &Checked, name: &str) -> View {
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
    View {
        name: name.to_owned(),
        kind: "states".into(),
        svg: render_states(project, item, name),
        nodes,
    }
}

fn render_states(project: &Project, item: &Checked, name: &str) -> String {
    let states = &item.def.block.states;
    let box_w = 140.0;
    let box_h = 48.0;
    let gap = 90.0;
    let flow: Vec<_> = states.iter().filter(|state| !state.terminal).collect();
    let terminals: Vec<_> = states.iter().filter(|state| state.terminal).collect();
    let row: Vec<_> = if flow.is_empty() {
        states.iter().collect()
    } else {
        flow
    };
    let columns: BTreeMap<_, _> = row
        .iter()
        .enumerate()
        .map(|(index, state)| (state.name.text.as_str(), index))
        .collect();
    let mut upper_lanes = 0;
    let mut lower_lanes = 0;
    for (index, state) in row.iter().enumerate() {
        for arm in state.transitions.iter().flat_map(|chain| &chain.arms) {
            if let Some(&target) = columns.get(arm.target.text.as_str()) {
                if target <= index {
                    upper_lanes += 1;
                } else if target > index + 1 {
                    lower_lanes += 1;
                }
            }
        }
    }
    let lane_spacing = 28.0;
    let row_y = 76.0 + upper_lanes as f64 * lane_spacing;
    let lower_edge = row_y + box_h + lower_lanes as f64 * lane_spacing;
    let terminal_y = lower_edge + 82.0;
    let mut positions = BTreeMap::new();
    for (index, state) in row.iter().enumerate() {
        positions.insert(
            state.name.text.clone(),
            (80.0 + index as f64 * (box_w + gap), row_y),
        );
    }
    for (index, state) in terminals.iter().enumerate() {
        let source = states.iter().find_map(|from| {
            from.transitions.iter().find_map(|chain| {
                chain.arms.iter().find_map(|arm| {
                    (arm.target.text == state.name.text).then(|| from.name.text.clone())
                })
            })
        });
        let mut x = source
            .and_then(|name| positions.get(&name).map(|(x, _)| *x))
            .unwrap_or(80.0 + index as f64 * (box_w + gap));
        while positions.values().any(|&(other_x, other_y)| {
            (other_y - terminal_y).abs() < 1.0 && (other_x - x).abs() < box_w + gap
        }) {
            x += box_w + gap;
        }
        positions.insert(state.name.text.clone(), (x, terminal_y));
    }
    let width = positions
        .values()
        .map(|(x, _)| x + box_w + 80.0)
        .fold(640.0, f64::max);
    let diagram_bottom = if terminals.is_empty() {
        lower_edge
    } else {
        terminal_y + box_h
    };
    let any_count: usize = item
        .def
        .block
        .any_transitions
        .iter()
        .map(|chain| chain.arms.len())
        .sum();
    let height = diagram_bottom + 72.0 + any_count as f64 * 48.0;

    let mut svg = String::new();
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width:.0} {height:.0}\" font-family=\"Inter, Helvetica, Arial, sans-serif\" font-size=\"13\">"
    );
    svg.push_str("<defs><marker id=\"a\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path d=\"M0 0L10 5L0 10z\" fill=\"#9c9a92\"/></marker><marker id=\"r\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path d=\"M0 0L10 5L0 10z\" fill=\"#c62828\"/></marker></defs>");
    svg.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>");
    let _ = write!(
        svg,
        "<g data-id=\"block:{name}\"><text x=\"24\" y=\"30\" font-size=\"15\" font-weight=\"600\" fill=\"#1f1f1f\">{}</text></g>",
        escape(&item.def.block.name.text)
    );

    if let Some(initial) = states.iter().find(|state| state.initial) {
        let (x, y) = positions[&initial.name.text];
        let _ = write!(
            svg,
            "<circle cx=\"50\" cy=\"{:.1}\" r=\"6\" fill=\"#1f1f1f\"/><path d=\"M56 {:.1}H{x:.1}\" fill=\"none\" stroke=\"#9c9a92\" stroke-width=\"1.25\" marker-end=\"url(#a)\"/>",
            y + box_h / 2.0,
            y + box_h / 2.0
        );
    }

    let mut upper_lane = 0;
    let mut lower_lane = 0;
    for state in states {
        for (chain_index, chain) in state.transitions.iter().enumerate() {
            for (arm_index, arm) in chain.arms.iter().enumerate() {
                let (x1, y1): (f64, f64) = positions[&state.name.text];
                let (x2, y2): (f64, f64) = positions
                    .get(&arm.target.text)
                    .copied()
                    .unwrap_or((x1, y1 + 130.0));
                let label = if chain.arms.len() > 1 {
                    format!("{}. {}", arm_index + 1, project.slice(arm.guard.span))
                } else {
                    project.slice(arm.guard.span)
                };
                let same_row = (y1 - y2).abs() < 1.0;
                let (path, label_x, label_y) = if same_row && (x2 - x1 - box_w - gap).abs() < 1.0 {
                    (
                        format!("M{:.1} {:.1}H{:.1}", x1 + box_w, y1 + box_h / 2.0, x2),
                        (x1 + box_w + x2) / 2.0,
                        y1 - 7.0,
                    )
                } else if same_row && x2 > x1 {
                    lower_lane += 1;
                    let lane_y = y1 + box_h + lower_lane as f64 * lane_spacing;
                    (
                        format!(
                            "M{:.1} {:.1}V{:.1}H{:.1}V{:.1}",
                            x1 + box_w / 2.0,
                            y1 + box_h,
                            lane_y,
                            x2 + box_w / 2.0,
                            y2 + box_h
                        ),
                        (x1 + x2 + box_w) / 2.0,
                        lane_y + 15.0,
                    )
                } else if same_row {
                    upper_lane += 1;
                    let lane_y = y1 - upper_lane as f64 * lane_spacing;
                    let self_loop = (x1 - x2).abs() < 1.0;
                    let source_x = x1 + box_w * if self_loop { 0.3 } else { 0.5 };
                    let target_x = x2 + box_w * if self_loop { 0.7 } else { 0.5 };
                    (
                        format!(
                            "M{:.1} {:.1}V{:.1}H{:.1}V{:.1}",
                            source_x, y1, lane_y, target_x, y2
                        ),
                        (source_x + target_x) / 2.0,
                        lane_y - 6.0,
                    )
                } else {
                    (
                        format!(
                            "M{:.1} {:.1}V{:.1}H{:.1}V{:.1}",
                            x1 + box_w / 2.0,
                            y1 + box_h,
                            y2 - 12.0,
                            x2 + box_w / 2.0,
                            y2
                        ),
                        x1 + box_w / 2.0 + 10.0,
                        (y1 + box_h + y2) / 2.0,
                    )
                };
                let _ = write!(
                    svg,
                    "<g data-id=\"transition:{name}.{}.{chain_index}.{arm_index}\"><path d=\"{path}\" fill=\"none\" stroke=\"#9c9a92\" stroke-width=\"1.25\" marker-end=\"url(#a)\"/><text x=\"{label_x:.1}\" y=\"{label_y:.1}\" font-size=\"11.5\" fill=\"#5f5f5f\" text-anchor=\"middle\">{}</text></g>",
                    escape(&state.name.text),
                    escape(&label)
                );
            }
        }
    }

    for state in states {
        let (x, y) = positions[&state.name.text];
        let terminal = state.terminal;
        let stroke = if terminal { "#c62828" } else { "#9c9a92" };
        let fill = if terminal {
            " fill=\"#c62828\" fill-opacity=\"0.1\""
        } else {
            " fill=\"none\""
        };
        let _ = write!(
            svg,
            "<g data-id=\"state:{name}.{}\"><rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{box_w:.1}\" height=\"{box_h:.1}\" rx=\"16\"{fill} stroke=\"{stroke}\" stroke-width=\"{}\"/><text x=\"{:.1}\" y=\"{:.1}\" font-size=\"13\" font-weight=\"600\" text-anchor=\"middle\">{}</text></g>",
            escape(&state.name.text),
            if terminal { "2" } else { "1.25" },
            x + box_w / 2.0,
            y + 28.0,
            escape(&state.name.text)
        );
    }

    let mut any_y = diagram_bottom + 42.0;
    for (chain_index, chain) in item.def.block.any_transitions.iter().enumerate() {
        for (arm_index, arm) in chain.arms.iter().enumerate() {
            let (x2, y2) = positions
                .get(&arm.target.text)
                .copied()
                .unwrap_or((360.0, 220.0));
            let label = format!("* {}", project.slice(arm.guard.span));
            let target_x = x2 + box_w / 2.0;
            let mut channel_x = target_x;
            if (y2 - row_y).abs() < 1.0 {
                for &(x, y) in positions.values() {
                    if (y - terminal_y).abs() < 1.0 && (x..=x + box_w).contains(&channel_x) {
                        channel_x = x + box_w + gap / 2.0;
                    }
                }
            }
            let path = if (channel_x - target_x).abs() < 1.0 {
                format!("M24 {:.1}H{target_x:.1}V{:.1}", any_y + 8.0, y2 + box_h)
            } else {
                format!(
                    "M24 {:.1}H{channel_x:.1}V{:.1}H{target_x:.1}V{:.1}",
                    any_y + 8.0,
                    terminal_y - 16.0,
                    y2 + box_h
                )
            };
            let _ = write!(
                svg,
                "<g data-id=\"transition:{name}.any.{chain_index}.{arm_index}\"><text x=\"24\" y=\"{any_y:.0}\" font-size=\"11.5\" font-weight=\"600\">from any state</text><text x=\"24\" y=\"{:.0}\" font-size=\"11.5\" fill=\"#5f5f5f\">{}</text><path d=\"{path}\" fill=\"none\" stroke=\"#c62828\" stroke-width=\"1.25\" marker-end=\"url(#r)\"/></g>",
                any_y + 16.0,
                escape(&label),
            );
            any_y += 48.0;
        }
    }

    let _ = write!(
        svg,
        "<text x=\"24\" y=\"{:.0}\" font-size=\"11.5\" fill=\"#5f5f5f\">Numbers give the order of the else if chain; * is checked first and never re-enters its target.</text></svg>",
        height - 16.0
    );
    svg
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
