//! Statecharts laid out from the checked state graph, including edge labels.

mod compact;

use super::escape;
use crate::blocks::Checked;
use crate::project::Project;
use crate::syntax::{ExprKind, State, Stmt, Transition, TransitionChain};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt::Write as _;

const EDGE: &str = "#385b65";
const LABEL_HEIGHT: f64 = 16.0;
const ACTION_HEIGHT: f64 = 24.0;

struct StateNode {
    id: String,
    name: String,
    initial: bool,
    terminal: bool,
    source: String,
    actions: Vec<(String, String)>,
    width: f64,
    height: f64,
}

impl StateNode {
    fn new(project: &Project, chart: &str, state: &State) -> Self {
        let actions = [
            ("entry", &state.entry),
            ("during", &state.during),
            ("exit", &state.exit),
        ]
        .into_iter()
        .filter_map(|(kind, action)| {
            action
                .as_ref()
                .map(|statements| (kind.to_owned(), action_summary(project, statements)))
        })
        .collect::<Vec<_>>();
        let width = actions
            .iter()
            .map(|(kind, summary)| text_width(kind) + text_width(summary) + 35.0)
            .fold(150.0_f64.max(text_width(&state.name.text) + 32.0), f64::max);
        let height = 48.0 + actions.len() as f64 * ACTION_HEIGHT;
        Self {
            id: state_id(chart, &state.name.text),
            name: state.name.text.clone(),
            initial: state.initial,
            terminal: state.terminal,
            source: project.slice(state.span),
            actions,
            width,
            height,
        }
    }

    fn elk(&self) -> Value {
        let mut node = json!({"id": self.id, "width": self.width, "height": self.height});
        if self.initial {
            node["layoutOptions"] = json!({"elk.layered.layering.layerConstraint":"FIRST"});
        }
        node
    }
}

fn action_summary(project: &Project, statements: &[Stmt]) -> String {
    let summary = match statements {
        [] => "empty".to_owned(),
        [Stmt::Assign(names, value)] => format!(
            "{} = {}",
            names
                .iter()
                .map(|name| name.text.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            tidy(&project.slice(value.span))
        ),
        [Stmt::Evaluate(value)] => tidy(&project.slice(value.span)),
        [Stmt::If { branches, .. }] => branches
            .first()
            .map(|(guard, _)| format!("if {} …", tidy(&project.slice(guard.span))))
            .unwrap_or_else(|| "conditional action".to_owned()),
        [Stmt::For { .. }] => "loop action".to_owned(),
        [Stmt::Match { .. }] => "match action".to_owned(),
        [..] => {
            let calls = statements
                .iter()
                .filter_map(|statement| match statement {
                    Stmt::Assign(_, value) | Stmt::Evaluate(value) => match &value.kind {
                        ExprKind::Call(name, _) => Some(format!("{}()", name.text)),
                        _ => None,
                    },
                    _ => None,
                })
                .take(2)
                .collect::<Vec<_>>();
            if calls.is_empty() {
                format!("{} statements", statements.len())
            } else {
                format!("{} …", calls.join(", "))
            }
        }
    };
    if summary.chars().count() > 38 {
        format!("{}…", summary.chars().take(37).collect::<String>())
    } else {
        summary
    }
}

struct TransitionEdge {
    id: String,
    source: String,
    target: String,
    label: Vec<String>,
    detail: String,
}

impl TransitionEdge {
    fn new(
        project: &Project,
        chart: &str,
        state: &State,
        chain_index: usize,
        chain: &TransitionChain,
        arm_index: usize,
        arm: &Transition,
    ) -> Self {
        let guard = guard_label(project, chain, arm_index, arm);
        let label = wrap(&guard, 34);
        Self {
            id: format!(
                "transition:{chart}.{}.{chain_index}.{arm_index}",
                state.name.text
            ),
            source: state_id(chart, &state.name.text),
            target: state_id(chart, &arm.target.text),
            label,
            detail: project.slice(arm.span),
        }
    }

    fn label_size(&self) -> (f64, f64) {
        let width = self
            .label
            .iter()
            .map(|line| text_width(line))
            .fold(0.0, f64::max)
            + 12.0;
        (width, self.label.len() as f64 * LABEL_HEIGHT + 8.0)
    }

    fn elk(&self) -> Value {
        let (width, height) = self.label_size();
        json!({
          "id": self.id, "sources": [self.source], "targets": [self.target],
          "labels": [{"id": format!("{}:guard", self.id), "text": self.label.join("\n"),
            "width": width, "height": height,
            "layoutOptions": {"elk.edgeLabels.placement": "CENTER"}}]
        })
    }
}

fn state_id(chart: &str, state: &str) -> String {
    format!("state:{chart}.{state}")
}

fn guard_label(
    project: &Project,
    chain: &TransitionChain,
    index: usize,
    arm: &Transition,
) -> String {
    let priority = if chain.arms.len() > 1 {
        format!("{}. ", index + 1)
    } else {
        String::new()
    };
    format!("{priority}[{}]", tidy(&project.slice(arm.guard.span)))
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn wrap(text: &str, limit: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        if !line.is_empty() && line.chars().count() + word.chars().count() + 1 > limit {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

fn text_width(text: &str) -> f64 {
    text.chars().count() as f64 * 7.3
}

#[derive(Deserialize)]
struct Layout {
    width: f64,
    height: f64,
    children: Vec<NodePlacement>,
    #[serde(default)]
    edges: Vec<EdgePlacement>,
}

#[derive(Deserialize)]
struct NodePlacement {
    id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Clone, Copy, Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct LabelPlacement {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct EdgePlacement {
    id: String,
    sections: Vec<Section>,
    #[serde(default)]
    labels: Vec<LabelPlacement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Section {
    start_point: Point,
    end_point: Point,
    #[serde(default)]
    bend_points: Vec<Point>,
}

pub(super) fn render(project: &Project, item: &Checked, name: &str) -> Result<String, String> {
    let states = &item.def.block.states;
    let nodes = states
        .iter()
        .map(|state| StateNode::new(project, name, state))
        .collect::<Vec<_>>();
    let children = nodes.iter().map(StateNode::elk).collect::<Vec<_>>();
    let mut edges = Vec::new();
    for state in states {
        for (chain_index, chain) in state.transitions.iter().enumerate() {
            for (arm_index, arm) in chain.arms.iter().enumerate() {
                edges.push(TransitionEdge::new(
                    project,
                    name,
                    state,
                    chain_index,
                    chain,
                    arm_index,
                    arm,
                ));
            }
        }
    }
    let elk_edges = edges.iter().map(TransitionEdge::elk).collect::<Vec<_>>();

    let globals = item
        .def
        .block
        .any_transitions
        .iter()
        .enumerate()
        .flat_map(|(chain_index, chain)| {
            chain.arms.iter().enumerate().map(move |(arm_index, arm)| {
                let id = format!("transition:{name}.any.{chain_index}.{arm_index}");
                let label = format!(
                    "* {} → {}",
                    guard_label(project, chain, arm_index, arm),
                    arm.target.text
                );
                (id, label, project.slice(arm.span))
            })
        })
        .collect::<Vec<_>>();
    let top = if globals.is_empty() {
        76.0
    } else {
        124.0 + globals.len() as f64 * 25.0
    };
    let global_width = globals
        .iter()
        .map(|(_, label, _)| text_width(label) + 64.0)
        .fold(0.0, f64::max);
    let graph = json!({
        "id": "statechart",
        "layoutOptions": {
            "elk.algorithm": "layered", "elk.direction": "RIGHT", "elk.edgeRouting": "ORTHOGONAL",
            "elk.spacing.nodeNode": "56", "elk.spacing.edgeNode": "24", "elk.spacing.edgeEdge": "18",
            "elk.spacing.edgeLabel": "8", "elk.layered.spacing.nodeNodeBetweenLayers": "42",
            "elk.layered.spacing.edgeEdgeBetweenLayers": "18",
            "elk.aspectRatio": "1.5",
            "elk.padding": format!("[top={top:.0},left=60,bottom=32,right=32]")
        },
        "children": children, "edges": elk_edges
    });
    let layout = if let Some(layout) = compact::layout(&nodes, &edges, top) {
        layout
    } else {
        let output = elkrs::create_elk()
            .layout_json(&graph.to_string())
            .map_err(|error| format!("statechart layout for '{name}': {error}"))?;
        serde_json::from_value(output)
            .map_err(|error| format!("statechart geometry for '{name}': {error}"))?
    };
    let title = &item.def.block.name.text;
    let width = layout
        .width
        .max(global_width)
        .max(text_width(title) + 180.0)
        .max(340.0);
    let height = layout.height.max(top + 50.0);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.1} {height:.1}" font-family="Inter, Helvetica, Arial, sans-serif" font-size="13" role="img"><title>{}</title><defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="{EDGE}"/></marker></defs><rect width="100%" height="100%" fill="#fff"/><rect x="8" y="8" width="{:.1}" height="{:.1}" rx="9" fill="#f8fafb" stroke="#d5dfe3"/><g data-id="block:{}"><text x="24" y="32" font-size="17" font-weight="600" fill="#203c47">{}</text><text x="{:.1}" y="32" font-size="12" text-anchor="end" fill="#536d75">Statechart</text></g><path d="M24 46H{:.1}" stroke="#dde5e8"/>"##,
        escape(title),
        width - 16.0,
        height - 16.0,
        escape(name),
        escape(title),
        width - 24.0,
        width - 24.0
    );
    if !globals.is_empty() {
        let _ = write!(
            svg,
            r##"<rect x="24" y="56" width="{:.1}" height="{:.1}" rx="6" fill="#e9f1ef" stroke="#cadbd5"/><text x="38" y="76" font-size="12" font-weight="600" fill="#245747">Global transitions</text><text x="38" y="92" font-size="11" fill="#49635a">Evaluated first, from every other state</text>"##,
            width - 48.0,
            43.0 + globals.len() as f64 * 25.0
        );
        for (index, (id, label, detail)) in globals.iter().enumerate() {
            let y = 110.0 + index as f64 * 25.0;
            let _ = write!(
                svg,
                r##"<g data-id="{}"><title>{}</title><text x="38" y="{y:.1}" font-size="12.5" font-weight="500" fill="#203c47">{}</text></g>"##,
                escape(id),
                escape(detail),
                escape(label)
            );
        }
    }
    for edge in &layout.edges {
        let transition = edges.iter().find(|transition| transition.id == edge.id);
        let _ = write!(svg, r#"<g data-id="{}">"#, escape(&edge.id));
        if let Some(transition) = transition {
            let _ = write!(svg, "<title>{}</title>", escape(&transition.detail));
        }
        for section in &edge.sections {
            let mut path = format!("M{:.1} {:.1}", section.start_point.x, section.start_point.y);
            for point in section
                .bend_points
                .iter()
                .chain(std::iter::once(&section.end_point))
            {
                let _ = write!(path, "L{:.1} {:.1}", point.x, point.y);
            }
            let _ = write!(
                svg,
                r#"<path d="{path}" fill="none" stroke="{EDGE}" stroke-width="1.7" stroke-linejoin="round" marker-end="url(#a)"/>"#
            );
        }
        if let (Some(transition), Some(label)) = (transition, edge.labels.first()) {
            let _ = write!(
                svg,
                r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="4" fill="#ffffff" stroke="#d5dfe3"/>"##,
                label.x, label.y, label.width, label.height
            );
            for (index, line) in transition.label.iter().enumerate() {
                let _ = write!(
                    svg,
                    r##"<text x="{:.1}" y="{:.1}" font-size="12.5" fill="#284c56" text-anchor="middle">{}</text>"##,
                    label.x + label.width / 2.0,
                    label.y + 15.0 + index as f64 * LABEL_HEIGHT,
                    escape(line)
                );
            }
        }
        svg.push_str("</g>");
    }
    for node in &layout.children {
        let state = nodes
            .iter()
            .find(|state| state.id == node.id)
            .ok_or_else(|| format!("statechart layout returned unknown state '{}'", node.id))?;
        let stroke = if state.terminal { "#a84f4b" } else { "#76969a" };
        let fill = if state.terminal { "#fff5f4" } else { "#ffffff" };
        if state.initial {
            let y = node.y + node.height / 2.0;
            let _ = write!(
                svg,
                r##"<circle cx="{:.1}" cy="{y:.1}" r="6" fill="#203c47"/><path d="M{:.1} {y:.1}H{:.1}" stroke="{EDGE}" stroke-width="1.7" marker-end="url(#a)"/>"##,
                node.x - 26.0,
                node.x - 20.0,
                node.x
            );
        }
        let _ = write!(
            svg,
            r##"<g data-id="{}"><title>{}</title><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="10" fill="{fill}" stroke="{stroke}" stroke-width="1.6"/><text x="{:.1}" y="{:.1}" font-size="15" font-weight="600" fill="#203c47" text-anchor="middle">{}</text>"##,
            escape(&state.id),
            escape(&state.source),
            node.x,
            node.y,
            node.width,
            node.height,
            node.x + node.width / 2.0,
            node.y + 28.0,
            escape(&state.name)
        );
        if !state.actions.is_empty() {
            let _ = write!(
                svg,
                r##"<path d="M{:.1} {:.1}H{:.1}" stroke="#dce6e4"/>"##,
                node.x + 12.0,
                node.y + 40.0,
                node.x + node.width - 12.0
            );
            for (index, (kind, summary)) in state.actions.iter().enumerate() {
                let y = node.y + 59.0 + index as f64 * ACTION_HEIGHT;
                let _ = write!(
                    svg,
                    r##"<text x="{:.1}" y="{y:.1}" font-size="12" fill="#536d75"><tspan font-weight="600" fill="#245747">{} /&#160;</tspan>{}</text>"##,
                    node.x + 13.0,
                    escape(kind),
                    escape(summary)
                );
            }
        }
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    Ok(svg)
}
