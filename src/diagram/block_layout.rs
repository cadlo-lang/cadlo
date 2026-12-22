//! Layered layout of the checked signal graph and its SVG presentation.

use super::{display_type, escape};
use crate::blocks::{Bound, Checked, Endpoint, PortInfo, Tree};
use crate::syntax::Span;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt::Write as _;

const PORT_SIZE: f64 = 8.0;
const PORT_START: f64 = 58.0;
const PORT_SPACING: f64 = 23.0;
const EDGE: &str = "#526b75";

struct BlockNode {
    id: String,
    name: String,
    kind: String,
    has_statechart: bool,
    order: usize,
    inputs: Vec<String>,
    outputs: Vec<String>,
    width: f64,
    height: f64,
}

impl BlockNode {
    fn new(name: &str, instance: &Bound, child: &Checked, order: usize) -> Self {
        let mut kind = display_type(&child.def.block.name.text);
        if !child.has_feedthrough()
            && (!child.vars.is_empty() || !child.def.block.states.is_empty())
        {
            kind.push_str(", has state");
        }
        let inputs = child.inputs.iter().map(port_label).collect::<Vec<_>>();
        let outputs = child.outputs.iter().map(port_label).collect::<Vec<_>>();
        let has_statechart = !child.def.block.states.is_empty();
        let kind_padding = if has_statechart { 52.0 } else { 32.0 };
        let width = 168.0_f64
            .max(text_width(&instance.name) + 60.0)
            .max(text_width(&kind) + kind_padding)
            .max(longest(&inputs) + longest(&outputs) + 48.0);
        let height = PORT_START + inputs.len().max(outputs.len()).max(1) as f64 * PORT_SPACING;
        Self {
            id: format!("instance:{name}.{}", instance.name),
            name: instance.name.clone(),
            kind,
            has_statechart,
            order,
            inputs,
            outputs,
            width,
            height,
        }
    }

    fn elk(&self, child: &Checked) -> Value {
        let mut ports = Vec::new();
        for (index, port) in child.inputs.iter().enumerate() {
            ports.push(pin(&self.id, &port.name, "WEST", 0.0, port_y(index)));
        }
        for (index, port) in child.outputs.iter().enumerate() {
            ports.push(pin(&self.id, &port.name, "EAST", self.width, port_y(index)));
        }
        json!({
            "id": self.id, "width": self.width, "height": self.height,
            "ports": ports,
            "layoutOptions": { "elk.portConstraints": "FIXED_POS" }
        })
    }
}

struct BoundaryPort {
    id: String,
    name: String,
    label: String,
    input: bool,
    width: f64,
}

impl BoundaryPort {
    fn new(name: &str, port: &PortInfo, input: bool) -> Self {
        let label = port_label(port);
        Self {
            id: format!("port:{name}.{}", port.name),
            name: port.name.clone(),
            width: (text_width(&label) + 30.0).max(90.0),
            label,
            input,
        }
    }

    fn elk(&self) -> Value {
        let (side, x, layer) = if self.input {
            ("EAST", self.width, "FIRST")
        } else {
            ("WEST", 0.0, "LAST")
        };
        json!({
            "id": self.id, "width": self.width, "height": 34,
            "ports": [pin(&self.id, &self.name, side, x, 17.0)],
            "layoutOptions": {
                "elk.portConstraints": "FIXED_POS",
                "elk.layered.layering.layerConstraint": layer
            }
        })
    }
}

fn pin(node: &str, port: &str, side: &str, x: f64, y: f64) -> Value {
    json!({
        "id": pin_id(node, port), "width": PORT_SIZE, "height": PORT_SIZE,
        "x": x - PORT_SIZE / 2.0, "y": y - PORT_SIZE / 2.0,
        "layoutOptions": { "elk.port.side": side }
    })
}

fn pin_id(node: &str, port: &str) -> String {
    format!("{node}:pin:{port}")
}

fn endpoint_id(name: &str, endpoint: &Endpoint) -> String {
    let node = match &endpoint.instance {
        Some(instance) => format!("instance:{name}.{instance}"),
        None => format!("port:{name}.{}", endpoint.port),
    };
    pin_id(&node, &endpoint.port)
}

fn port_label(port: &PortInfo) -> String {
    match &port.unit {
        Some(unit) => format!("{} [{}]", port.name, unit.display()),
        None => port.name.clone(),
    }
}

fn text_width(text: &str) -> f64 {
    text.chars().count() as f64 * 8.0
}

fn longest(labels: &[String]) -> f64 {
    labels
        .iter()
        .map(|label| text_width(label))
        .fold(0.0, f64::max)
}

fn port_y(index: usize) -> f64 {
    PORT_START + index as f64 * PORT_SPACING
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
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct NodePlacement {
    id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(default)]
    ports: Vec<PortPlacement>,
}

#[derive(Deserialize)]
struct PortPlacement {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgePlacement {
    id: String,
    sections: Vec<Section>,
    #[serde(default)]
    junction_points: Vec<Point>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Section {
    start_point: Point,
    end_point: Point,
    #[serde(default)]
    bend_points: Vec<Point>,
    #[serde(default)]
    outgoing_sections: Vec<String>,
}

pub(super) fn render(
    tree: &Tree,
    item: &Checked,
    name: &str,
    period: Option<&str>,
    bound: &[Bound],
    order: &[String],
    links: &[(Endpoint, Endpoint, Span)],
) -> Result<String, String> {
    let mut boundary_ports = Vec::new();
    let mut children = Vec::new();
    for (ports, input) in [(&item.inputs, true), (&item.outputs, false)] {
        for port in ports {
            let boundary = BoundaryPort::new(name, port, input);
            children.push(boundary.elk());
            boundary_ports.push(boundary);
        }
    }

    let mut blocks = Vec::new();
    for (index, instance_name) in order.iter().enumerate() {
        let instance = bound
            .iter()
            .find(|instance| &instance.name == instance_name)
            .expect("checked execution order");
        let child = &tree.checked[&instance.key];
        let block = BlockNode::new(name, instance, child, index + 1);
        children.push(block.elk(child));
        blocks.push(block);
    }

    let edges: Vec<_> = links
        .iter()
        .enumerate()
        .map(|(index, (source, target, _))| {
            json!({
                "id": format!("connect:{name}.{index}"),
                "sources": [endpoint_id(name, source)],
                "targets": [endpoint_id(name, target)]
            })
        })
        .collect();
    let graph = json!({
        "id": "controller",
        "layoutOptions": {
            "elk.algorithm": "layered",
            "elk.direction": "RIGHT",
            "elk.edgeRouting": "ORTHOGONAL",
            "elk.spacing.nodeNode": "28",
            "elk.spacing.edgeNode": "20",
            "elk.spacing.edgeEdge": "12",
            "elk.layered.spacing.nodeNodeBetweenLayers": "52",
            "elk.layered.spacing.edgeEdgeBetweenLayers": "14",
            "elk.padding": "[top=68,left=24,bottom=28,right=24]"
        },
        "children": children,
        "edges": edges
    });
    let output = elkrs::create_elk()
        .layout_json(&graph.to_string())
        .map_err(|error| format!("block diagram layout for '{name}': {error}"))?;
    let layout: Layout = serde_json::from_value(output)
        .map_err(|error| format!("block diagram geometry for '{name}': {error}"))?;
    draw(&layout, &blocks, &boundary_ports, name, period)
}

fn draw(
    layout: &Layout,
    blocks: &[BlockNode],
    boundary_ports: &[BoundaryPort],
    name: &str,
    period: Option<&str>,
) -> Result<String, String> {
    let period = period.map(|p| format!("every {p}")).unwrap_or_default();
    let width = layout
        .width
        .max(text_width(name) + text_width(&period) + 78.0);
    let height = layout.height;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.1} {height:.1}" font-family="Inter, Helvetica, Arial, sans-serif" font-size="13" role="img"><title>{}</title><defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="{EDGE}"/></marker></defs><rect width="100%" height="100%" fill="#ffffff"/><rect x="8" y="8" width="{:.1}" height="{:.1}" rx="9" fill="#f8fafb" stroke="#d5dfe3"/><g data-id="block:{}"><text x="24" y="32" font-size="16" font-weight="600" fill="#203c47">{}</text><text x="{:.1}" y="32" text-anchor="end" font-size="12" fill="#536d75">{}</text></g><path d="M24 46H{:.1}" stroke="#dde5e8"/>"##,
        escape(name),
        width - 16.0,
        height - 16.0,
        escape(name),
        escape(name),
        width - 24.0,
        escape(&period),
        width - 24.0
    );
    for edge in &layout.edges {
        let _ = write!(svg, r#"<g data-id="{}">"#, escape(&edge.id));
        for section in &edge.sections {
            let mut path = format!("M{:.1} {:.1}", section.start_point.x, section.start_point.y);
            for point in &section.bend_points {
                let _ = write!(path, "L{:.1} {:.1}", point.x, point.y);
            }
            let _ = write!(
                path,
                "L{:.1} {:.1}",
                section.end_point.x, section.end_point.y
            );
            let marker = if section.outgoing_sections.is_empty() {
                r#" marker-end="url(#a)""#
            } else {
                ""
            };
            let _ = write!(
                svg,
                r#"<path d="{path}" fill="none" stroke="{EDGE}" stroke-width="1.5" stroke-linejoin="round"{marker}/>"#
            );
        }
        for point in &edge.junction_points {
            let _ = write!(
                svg,
                r#"<circle cx="{:.1}" cy="{:.1}" r="2.3" fill="{EDGE}"/>"#,
                point.x, point.y
            );
        }
        svg.push_str("</g>");
    }

    let position = |id: &str| {
        layout
            .children
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| format!("block diagram layout omitted '{id}'"))
    };
    for port in boundary_ports {
        draw_boundary(&mut svg, port, position(&port.id)?);
    }
    for block in blocks {
        draw_block(&mut svg, block, position(&block.id)?);
    }
    svg.push_str("</svg>");
    Ok(svg)
}

fn draw_boundary(svg: &mut String, port: &BoundaryPort, placed: &NodePlacement) {
    let x = placed.x;
    let y = placed.y;
    let width = placed.width;
    let height = placed.height;
    let _ = write!(
        svg,
        r##"<g data-id="{}"><rect x="{x:.1}" y="{y:.1}" width="{width:.1}" height="{height:.1}" rx="5" fill="#e8f1f3" stroke="#a6bec5"/><text x="{:.1}" y="{:.1}" text-anchor="middle" fill="#284c56" font-size="12" font-weight="500">{}</text>"##,
        escape(&port.id),
        x + width / 2.0,
        y + height / 2.0 + 4.0,
        escape(&port.label)
    );
    draw_pins(svg, placed);
    svg.push_str("</g>");
}

fn draw_block(svg: &mut String, block: &BlockNode, placed: &NodePlacement) {
    let x = placed.x;
    let y = placed.y;
    let width = placed.width;
    let height = placed.height;
    let _ = write!(
        svg,
        r##"<g data-id="{}"><rect x="{x:.1}" y="{y:.1}" width="{width:.1}" height="{height:.1}" rx="7" fill="#ffffff" stroke="#859fa8" stroke-width="1.3"/><path d="M{:.1} {:.1}H{:.1}" stroke="#e1e8eb"/><text x="{:.1}" y="{:.1}" font-weight="600" fill="#203c47">{}</text><text x="{:.1}" y="{:.1}" font-size="11" fill="#637982">{}</text><rect x="{:.1}" y="{:.1}" width="23" height="20" rx="4" fill="#e5eef5"/><text x="{:.1}" y="{:.1}" text-anchor="middle" font-size="11" font-weight="600" fill="#32698f">{}</text>"##,
        escape(&block.id),
        x + 1.0,
        y + 44.0,
        x + width - 1.0,
        x + 13.0,
        y + 19.0,
        escape(&block.name),
        x + 13.0,
        y + 34.0,
        escape(&block.kind),
        x + width - 33.0,
        y + 10.0,
        x + width - 21.5,
        y + 24.0,
        block.order
    );
    if block.has_statechart {
        let view = block.id.strip_prefix("instance:").unwrap_or(&block.id);
        let _ = write!(
            svg,
            r##"<g data-view="{}" role="button" tabindex="0" aria-label="Open statechart for {}"><title>Open statechart</title><rect x="{:.1}" y="{:.1}" width="28" height="18" rx="4" fill="#e6f1ed"/><rect x="{:.1}" y="{:.1}" width="7" height="6" rx="2" fill="none" stroke="#245747"/><rect x="{:.1}" y="{:.1}" width="7" height="6" rx="2" fill="none" stroke="#245747"/><path d="M{:.1} {:.1}H{:.1}" stroke="#245747" stroke-width="1.2"/></g>"##,
            escape(view),
            escape(&block.name),
            x + width - 37.0,
            y + 26.0,
            x + width - 33.0,
            y + 32.0,
            x + width - 20.0,
            y + 32.0,
            x + width - 26.0,
            y + 35.0,
            x + width - 20.0
        );
    }

    for (labels, input) in [(&block.inputs, true), (&block.outputs, false)] {
        for (index, label) in labels.iter().enumerate() {
            let py = y + port_y(index);
            let (tx, anchor) = if input {
                (x + 12.0, "start")
            } else {
                (x + width - 12.0, "end")
            };
            let _ = write!(
                svg,
                r##"<text x="{tx:.1}" y="{:.1}" text-anchor="{anchor}" font-size="11.5" fill="#526b75">{}</text>"##,
                py + 4.0,
                escape(label)
            );
        }
    }
    draw_pins(svg, placed);
    svg.push_str("</g>");
}

fn draw_pins(svg: &mut String, placed: &NodePlacement) {
    for port in &placed.ports {
        let _ = write!(
            svg,
            r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="1" fill="#ffffff" stroke="#537783" stroke-width="1.3"/>"##,
            placed.x + port.x,
            placed.y + port.y,
            port.width,
            port.height
        );
    }
}
