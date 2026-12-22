use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const HOTEND: &str = include_str!("../examples/thermal/hotend.cadlo");
const SUPERVISOR: &str = include_str!("../examples/thermal/supervisor.cadlo");

#[test]
fn a_composite_diagram_shows_the_derived_execution_order() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let document = cadlo::Program::diagram(&path, None).unwrap();
    let view = document
        .views
        .iter()
        .find(|view| view.kind == "blocks")
        .unwrap();
    let error = view.svg.find(">error<").unwrap();
    let pi = view.svg.find(">pi<").unwrap();
    assert!(error < pi, "{}", view.svg);
    assert!(view.svg.contains(">1</text>"), "{}", view.svg);
    assert!(view.svg.contains(">2</text>"), "{}", view.svg);
    let instance = view
        .nodes
        .iter()
        .find(|node| node.id == "instance:hotend_controller.error")
        .unwrap();
    assert_eq!(instance.location.line, 11);
}

#[test]
fn connections_to_different_block_inputs_end_at_different_ports() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let svg = cadlo::Program::diagram(&path, None)
        .unwrap()
        .views
        .remove(0)
        .svg;
    let endpoint = |index| {
        let edge_id = format!("data-id=\"connect:hotend_controller.{index}\"");
        let (_, group) = svg.split_once(&edge_id).unwrap();
        let (_, path) = group.split_once("d=\"").unwrap();
        let (coordinates, _) = path.split_once('"').unwrap();
        coordinates.rsplit('L').next().unwrap()
    };
    assert!(svg.contains(">a</text>"));
    assert!(svg.contains(">b</text>"));
    assert_ne!(endpoint(0), endpoint(1));
}

#[test]
fn a_feedback_loop_with_fanout_draws_every_connection() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "feedback.cadlo",
        r#"import std.Blocks
block def Feedback {
    output y: F64
    block delay: Blocks.UnitDelay(initial = 0.0)
    block gain: Blocks.Gain(k = 1.0)
    connect delay.y to gain.u
    connect gain.y to delay.u
    connect delay.y to y
}
export block feedback: Feedback every 10 ms
"#,
    );
    let document = cadlo::Program::diagram(&path, None).unwrap();
    let svg = document.svg().unwrap();
    for index in 0..3 {
        let edge_id = format!("data-id=\"connect:feedback.{index}\"");
        let (_, edge) = svg.split_once(&edge_id).unwrap();
        assert!(edge.split_once("</g>").unwrap().0.contains("<path d="));
    }
    assert!(svg.contains("has state"));
    assert_eq!(
        document.svg(),
        cadlo::Program::diagram(&path, None).unwrap().svg()
    );
}

#[test]
fn a_state_diagram_shows_priorities_and_star_transitions() {
    let scratch = Scratch::new();
    let path = scratch.write("supervisor.cadlo", SUPERVISOR);
    let document = cadlo::Program::diagram(&path, None).unwrap();
    let view = document
        .views
        .iter()
        .find(|view| view.kind == "states")
        .unwrap();
    assert!(view.svg.contains("1. [not enable]"), "{}", view.svg);
    assert!(
        view.svg.contains("2. [temperature &gt;= 481.15 [K]")
            || view.svg.contains("2. [temperature >= 481.15 [K]"),
        "{}",
        view.svg
    );
    assert!(
        view.svg
            .contains("* [not sensor_ok or temperature &gt; 553.15 [K]")
            || view.svg.contains("* [not sensor_ok"),
        "{}",
        view.svg
    );
    let state = view
        .nodes
        .iter()
        .find(|node| node.id == "state:heater_supervisor.Heating")
        .unwrap();
    assert_eq!(state.location.line, 12);
    let star = view
        .nodes
        .iter()
        .find(|node| node.kind == "transition" && node.label.starts_with('*'))
        .unwrap();
    assert_eq!(star.location.line, 27);
}

#[test]
fn drive_state_transitions_route_around_state_boxes() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/bldc/current_control.cadlo");
    let document = cadlo::Program::diagram(&path, None).unwrap();
    let svg = document.svg().unwrap();
    let state_prefix = format!("<g data-id=\"state:{}.", document.block);
    let transition_prefix = format!("<g data-id=\"transition:{}.", document.block);
    let coordinates = |tag: &str, key: &str| -> f64 {
        tag.split_once(&format!(" {key}=\""))
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0
            .parse()
            .unwrap()
    };
    let boxes = svg
        .split(&state_prefix)
        .skip(1)
        .map(|group| {
            let rect = group
                .split_once("<rect ")
                .unwrap()
                .1
                .split_once("/>")
                .unwrap()
                .0;
            (
                coordinates(&format!(" {rect}"), "x"),
                coordinates(rect, "y"),
                coordinates(rect, "width"),
                coordinates(rect, "height"),
            )
        })
        .collect::<Vec<_>>();
    let paths = svg
        .split(&transition_prefix)
        .skip(1)
        .filter_map(|group| {
            let group = group.split_once("</g>").unwrap().0;
            let path = group.split_once("<path d=\"")?.1.split_once('"')?.0;
            assert!(
                group.contains("<text"),
                "Each transition must have a guard label"
            );
            let points = path
                .trim_start_matches('M')
                .split('L')
                .map(|point| {
                    let (x, y) = point.split_once(' ').unwrap();
                    (x.parse::<f64>().unwrap(), y.parse::<f64>().unwrap())
                })
                .collect::<Vec<_>>();
            Some(points)
        })
        .collect::<Vec<_>>();
    assert_eq!(boxes.len(), 4);
    assert_eq!(paths.len(), 6);
    for path in &paths {
        for segment in path.windows(2) {
            let [(x1, y1), (x2, y2)] = segment else {
                unreachable!()
            };
            for &(x, y, w, h) in &boxes {
                let intersects = if (x1 - x2).abs() < 0.01 {
                    *x1 > x && *x1 < x + w && y1.min(*y2) < y + h && y1.max(*y2) > y
                } else {
                    *y1 > y && *y1 < y + h && x1.min(*x2) < x + w && x1.max(*x2) > x
                };
                assert!(
                    !intersects,
                    "Transition intersects a state box: {segment:?}"
                );
            }
        }
    }
    let extent = |path: &[(f64, f64)]| {
        path.windows(2)
            .map(|pair| {
                let [(a, b), (c, d)] = pair else {
                    unreachable!()
                };
                (a.min(*c), b.min(*d), a.max(*c), b.max(*d))
            })
            .collect::<Vec<_>>()
    };
    for (index, path) in paths.iter().enumerate() {
        for other in &paths[index + 1..] {
            for (x1, y1, x2, y2) in extent(path) {
                for (a, b, c, d) in extent(other) {
                    assert!(
                        x2 < a || c < x1 || y2 < b || d < y1,
                        "Drive transitions cross"
                    );
                }
            }
        }
    }
    assert!(svg.contains("Global transitions"));
    assert!(svg.contains("entry /"));
}

#[test]
fn drive_test_diagram_links_composition_to_nested_statechart() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/bldc/current_control.cadlo");
    let name = "drive starts a free shaft and holds 600 rpm";
    let diagram = cadlo::testing::diagram_test(&path, None, name).unwrap();
    assert_eq!(diagram.views[0].kind, "blocks");
    assert!(diagram.views[0]
        .svg
        .contains(&format!("data-view=\"{name}.drive\"")));
    assert!(diagram.views[0]
        .nodes
        .iter()
        .any(|node| node.label.contains("plant.hall_code")));
    assert!(diagram.views[0].svg.contains("every 100 us"));
    let view_box = diagram.views[0]
        .svg
        .split_once("viewBox=\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    assert!(
        view_box
            .split_whitespace()
            .nth(2)
            .unwrap()
            .parse::<f64>()
            .unwrap()
            < 1200.0
    );
    let statechart = diagram
        .views
        .iter()
        .find(|view| view.name == format!("{name}.drive"))
        .unwrap();
    assert_eq!(statechart.kind, "states");
    assert!(statechart.svg.contains("Global transitions"));
}

#[test]
fn an_unsaved_buffer_redraws_the_diagram() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let edited = HOTEND.replace("block pi: Blocks.PI", "block loop: Blocks.PI");
    let edited = edited
        .replace("pi.error", "loop.error")
        .replace("pi.command", "loop.command");
    let document = cadlo::diagram_source(&path, Some(&edited), None).unwrap();
    assert!(
        document.views[0].svg.contains(">loop<"),
        "{}",
        document.views[0].svg
    );
    assert!(
        !document.views[0].svg.contains(">pi<"),
        "{}",
        document.views[0].svg
    );
}

#[test]
fn cadlo_diagram_json_includes_source_locations() {
    let scratch = Scratch::new();
    let path = scratch.write("supervisor.cadlo", SUPERVISOR);
    let output = success(cadlo().arg("diagram").arg(&path).arg("--json"));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("\"kind\": \"states\""), "{text}");
    assert!(text.contains("\"line\": 12"), "{text}");
}

#[test]
fn cadlo_diagram_stdin_uses_the_editor_buffer() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let edited = HOTEND.replace(
        "block error: Blocks.Difference",
        "block delta: Blocks.Difference",
    );
    let edited = edited
        .replace("error.a", "delta.a")
        .replace("error.b", "delta.b")
        .replace("error.y", "delta.y");
    let mut child = cadlo()
        .arg("diagram")
        .arg(&path)
        .arg("--json")
        .arg("--stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(edited.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("delta"), "{text}");
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "cadlo-diagrams-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn cadlo() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cadlo"))
}

fn success(command: &mut Command) -> std::process::Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
