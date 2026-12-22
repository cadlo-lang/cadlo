//! Compact, obstacle-aware layout for small statecharts. The layered layout is
//! used when a small grid cannot accommodate all routes and labels.

use super::{
    EdgePlacement, LabelPlacement, Layout, NodePlacement, Point, Section, StateNode, TransitionEdge,
};

const EPS: f64 = 0.01;
const STUB: f64 = 18.0;

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn right(self) -> f64 {
        self.x + self.w
    }
    fn bottom(self) -> f64 {
        self.y + self.h
    }
    fn overlaps(self, other: Self) -> bool {
        self.x < other.right() - EPS
            && self.right() > other.x + EPS
            && self.y < other.bottom() - EPS
            && self.bottom() > other.y + EPS
    }
    fn contains(self, point: Point) -> bool {
        point.x > self.x + EPS
            && point.x < self.right() - EPS
            && point.y > self.y + EPS
            && point.y < self.bottom() - EPS
    }
    fn segment_hits(self, from: Point, to: Point) -> bool {
        if (from.y - to.y).abs() < EPS {
            from.y > self.y + EPS
                && from.y < self.bottom() - EPS
                && from.x.min(to.x) < self.right() - EPS
                && from.x.max(to.x) > self.x + EPS
        } else {
            from.x > self.x + EPS
                && from.x < self.right() - EPS
                && from.y.min(to.y) < self.bottom() - EPS
                && from.y.max(to.y) > self.y + EPS
        }
    }
    fn ports(self) -> Vec<(Point, Point)> {
        let mut ports = Vec::new();
        for fraction in [0.5, 0.25, 0.75] {
            let x = self.x + fraction * self.w;
            let y = self.y + fraction * self.h;
            ports.extend([
                (point(x, self.y), point(x, self.y - STUB)),
                (point(self.right(), y), point(self.right() + STUB, y)),
                (point(x, self.bottom()), point(x, self.bottom() + STUB)),
                (point(self.x, y), point(self.x - STUB, y)),
            ]);
        }
        ports
    }
}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn same(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < EPS && (a.y - b.y).abs() < EPS
}

fn segments_cross(a: Point, b: Point, c: Point, d: Point) -> bool {
    let bounds = |p: Point, q: Point| Rect {
        x: p.x.min(q.x) - EPS,
        y: p.y.min(q.y) - EPS,
        w: (p.x - q.x).abs() + 2.0 * EPS,
        h: (p.y - q.y).abs() + 2.0 * EPS,
    };
    bounds(a, b).overlaps(bounds(c, d))
}

fn simplify(points: Vec<Point>) -> Vec<Point> {
    let mut path = Vec::<Point>::new();
    for next in points {
        if path.last().is_some_and(|last| same(*last, next)) {
            continue;
        }
        if path.len() >= 2 {
            let a = path[path.len() - 2];
            let b = path[path.len() - 1];
            let collinear = ((a.x - b.x).abs() < EPS
                && (b.x - next.x).abs() < EPS
                && (b.y - a.y) * (next.y - b.y) >= 0.0)
                || ((a.y - b.y).abs() < EPS
                    && (b.y - next.y).abs() < EPS
                    && (b.x - a.x) * (next.x - b.x) >= 0.0);
            if collinear {
                path.pop();
            }
        }
        path.push(next);
    }
    path
}

fn segments(path: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    path.windows(2).map(|pair| (pair[0], pair[1]))
}

struct Route {
    points: Vec<Point>,
    label: Rect,
}

fn label_for(
    path: &[Point],
    size: (f64, f64),
    bounds: Rect,
    obstacles: &[Rect],
    previous: &[Route],
) -> Option<Rect> {
    let (w, h) = size;
    let mut choices = Vec::new();
    for (a, b) in segments(path) {
        let mx = (a.x + b.x) / 2.0;
        let my = (a.y + b.y) / 2.0;
        let length = (a.x - b.x).abs() + (a.y - b.y).abs();
        if length < 20.0 {
            continue;
        }
        if (a.y - b.y).abs() < EPS {
            choices.extend([
                (
                    length,
                    Rect {
                        x: mx - w / 2.0,
                        y: my - h - 7.0,
                        w,
                        h,
                    },
                ),
                (
                    length,
                    Rect {
                        x: mx - w / 2.0,
                        y: my + 7.0,
                        w,
                        h,
                    },
                ),
            ]);
        } else {
            choices.extend([
                (
                    length,
                    Rect {
                        x: mx - w - 7.0,
                        y: my - h / 2.0,
                        w,
                        h,
                    },
                ),
                (
                    length,
                    Rect {
                        x: mx + 7.0,
                        y: my - h / 2.0,
                        w,
                        h,
                    },
                ),
            ]);
        }
    }
    choices.sort_by(|a, b| b.0.total_cmp(&a.0));
    choices.into_iter().map(|(_, rect)| rect).find(|rect| {
        bounds.contains(point(rect.x, rect.y))
            && bounds.contains(point(rect.right(), rect.bottom()))
            && !obstacles.iter().any(|other| rect.overlaps(*other))
            && !segments(path).any(|(a, b)| rect.segment_hits(a, b))
            && !previous.iter().any(|route| {
                rect.overlaps(route.label)
                    || segments(&route.points).any(|(a, b)| rect.segment_hits(a, b))
            })
    })
}

fn route_edge(
    source: Rect,
    target: Rect,
    edge: &TransitionEdge,
    grid: (&[f64], &[f64]),
    bounds: Rect,
    obstacles: &[Rect],
    previous: &[Route],
) -> Option<Route> {
    let mut best: Option<(f64, Route)> = None;
    for (start, a) in source.ports() {
        for (end, b) in target.ports() {
            if same(start, end) {
                continue;
            }
            let mut candidates = vec![vec![point(a.x, b.y)], vec![point(b.x, a.y)]];
            for x in grid
                .0
                .iter()
                .copied()
                .chain(std::iter::once((a.x + b.x) / 2.0))
            {
                candidates.push(vec![point(x, a.y), point(x, b.y)]);
            }
            for y in grid
                .1
                .iter()
                .copied()
                .chain(std::iter::once((a.y + b.y) / 2.0))
            {
                candidates.push(vec![point(a.x, y), point(b.x, y)]);
            }
            for middle in candidates {
                let path = simplify([vec![start, a], middle, vec![b, end]].concat());
                if path.len() < 2 || path.iter().any(|p| !bounds.contains(*p)) {
                    continue;
                }
                if segments(&path).any(|(p, q)| {
                    obstacles.iter().any(|rect| rect.segment_hits(p, q))
                        || previous.iter().any(|route| {
                            route.label.segment_hits(p, q)
                                || segments(&route.points).any(|(r, s)| segments_cross(p, q, r, s))
                        })
                }) {
                    continue;
                }
                let cost = segments(&path)
                    .map(|(p, q)| (p.x - q.x).abs() + (p.y - q.y).abs())
                    .sum::<f64>()
                    + 15.0 * (path.len() - 2) as f64;
                if best.as_ref().is_some_and(|(score, _)| cost >= *score) {
                    continue;
                }
                if let Some(label) =
                    label_for(&path, edge.label_size(), bounds, obstacles, previous)
                {
                    best = Some((
                        cost,
                        Route {
                            points: path,
                            label,
                        },
                    ));
                }
            }
        }
    }
    best.map(|(_, route)| route)
}

fn order_states(nodes: &[StateNode], edges: &[TransitionEdge]) -> Vec<usize> {
    fn visit(index: usize, nodes: &[StateNode], edges: &[TransitionEdge], order: &mut Vec<usize>) {
        if order.contains(&index) {
            return;
        }
        order.push(index);
        for edge in edges.iter().filter(|edge| edge.source == nodes[index].id) {
            if let Some(next) = nodes.iter().position(|node| node.id == edge.target) {
                visit(next, nodes, edges, order);
            }
        }
    }
    let mut order = Vec::new();
    if let Some(initial) = nodes.iter().position(|node| node.initial) {
        visit(initial, nodes, edges, &mut order);
    }
    for index in 0..nodes.len() {
        visit(index, nodes, edges, &mut order);
    }
    order
}

pub(super) fn layout(nodes: &[StateNode], edges: &[TransitionEdge], top: f64) -> Option<Layout> {
    if !(3..=8).contains(&nodes.len()) || edges.len() > 16 {
        return None;
    }
    let columns = (nodes.len() as f64).sqrt().ceil() as usize;
    let rows = nodes.len().div_ceil(columns);
    let w = nodes.iter().map(|node| node.width).fold(0.0, f64::max);
    let h = nodes.iter().map(|node| node.height).fold(0.0, f64::max);
    let label_width = edges
        .iter()
        .map(|edge| edge.label_size().0)
        .fold(0.0, f64::max);
    let label_height = edges
        .iter()
        .map(|edge| edge.label_size().1)
        .fold(0.0, f64::max);
    let gap_x = (label_width + 38.0).max(145.0);
    let gap_y = (label_height + 100.0).max(135.0);
    let left = 80.0;
    let first_y = top + 62.0;
    let width = left * 2.0 + columns as f64 * w + (columns - 1) as f64 * gap_x;
    let height = first_y + rows as f64 * h + (rows - 1) as f64 * gap_y + 72.0;
    let bounds = Rect {
        x: 22.0,
        y: top - 16.0,
        w: width - 44.0,
        h: height - top - 6.0,
    };
    let order = order_states(nodes, edges);
    let children = order
        .iter()
        .enumerate()
        .map(|(position, &index)| {
            let row = position / columns;
            let col = if row % 2 == 0 {
                position % columns
            } else {
                columns - 1 - position % columns
            };
            let node = &nodes[index];
            NodePlacement {
                id: node.id.clone(),
                x: left + col as f64 * (w + gap_x) + (w - node.width) / 2.0,
                y: first_y + row as f64 * (h + gap_y) + (h - node.height) / 2.0,
                width: node.width,
                height: node.height,
            }
        })
        .collect::<Vec<_>>();
    let mut obstacles = children
        .iter()
        .map(|node| Rect {
            x: node.x,
            y: node.y,
            w: node.width,
            h: node.height,
        })
        .collect::<Vec<_>>();
    if let Some(initial) = nodes.iter().find(|node| node.initial) {
        let placed = children.iter().find(|node| node.id == initial.id)?;
        obstacles.push(Rect {
            x: placed.x - 34.0,
            y: placed.y + placed.height / 2.0 - 8.0,
            w: 34.0,
            h: 16.0,
        });
    }
    let mut grid_x = vec![left - 30.0, width - left + 30.0];
    let mut grid_y = vec![first_y - 30.0, height - 42.0];
    for column in 0..columns - 1 {
        grid_x.push(left + (column + 1) as f64 * w + (column as f64 + 0.5) * gap_x);
    }
    for row in 0..rows - 1 {
        grid_y.push(first_y + (row + 1) as f64 * h + (row as f64 + 0.5) * gap_y);
    }
    let find = |id: &str| children.iter().position(|node| node.id == id);
    let mut routes = Vec::new();
    let mut placements = Vec::new();
    let mut pending = edges.iter().collect::<Vec<_>>();
    pending.sort_by(|a, b| {
        let distance = |edge: &TransitionEdge| {
            let a = obstacles[find(&edge.source).unwrap()];
            let b = obstacles[find(&edge.target).unwrap()];
            (a.x - b.x).abs() + (a.y - b.y).abs()
        };
        distance(a).total_cmp(&distance(b))
    });
    for edge in pending {
        let route = route_edge(
            obstacles[find(&edge.source)?],
            obstacles[find(&edge.target)?],
            edge,
            (&grid_x, &grid_y),
            bounds,
            &obstacles,
            &routes,
        )?;
        let points = &route.points;
        let label = route.label;
        placements.push(EdgePlacement {
            id: edge.id.clone(),
            sections: vec![Section {
                start_point: points[0],
                end_point: *points.last()?,
                bend_points: points[1..points.len() - 1].to_vec(),
            }],
            labels: vec![LabelPlacement {
                x: label.x,
                y: label.y,
                width: label.w,
                height: label.h,
            }],
        });
        routes.push(route);
    }
    Some(Layout {
        width,
        height,
        children,
        edges: placements,
    })
}
