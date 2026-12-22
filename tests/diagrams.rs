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
        .find(|node| node.id == "instance:HotendController.error")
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
        let edge_id = format!("data-id=\"connect:HotendController.{index}\"");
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
block Feedback {
    output y: F64
    block delay = Blocks.UnitDelay(initial = 0.0)
    block gain = Blocks.Gain(k = 1.0)
    connect delay.y to gain.u
    connect gain.y to delay.u
    connect delay.y to y
}
export Feedback every 10 ms
"#,
    );
    let document = cadlo::Program::diagram(&path, None).unwrap();
    let svg = document.svg().unwrap();
    for index in 0..3 {
        let edge_id = format!("data-id=\"connect:Feedback.{index}\"");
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
    assert!(view.svg.contains("1. not enable"), "{}", view.svg);
    assert!(
        view.svg.contains("2. temperature &gt;= 481.15 [K]")
            || view.svg.contains("2. temperature >= 481.15 [K]"),
        "{}",
        view.svg
    );
    assert!(
        view.svg
            .contains("* not sensor_ok or temperature &gt; 553.15 [K]")
            || view.svg.contains("* not sensor_ok"),
        "{}",
        view.svg
    );
    let state = view
        .nodes
        .iter()
        .find(|node| node.id == "state:HeaterSupervisor.Heating")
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
    let path_for = |id: &str| {
        let (_, group) = svg.split_once(id).unwrap();
        group
            .split_once("<path d=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0
    };
    let self_loop = path_for("transition:Drive.Disabled.0.0");
    let skip = path_for("transition:Drive.Starting.0.1");
    let adjacent = path_for("transition:Drive.Disabled.0.1");
    assert_eq!(self_loop.matches('V').count(), 2, "{self_loop}");
    assert_eq!(skip.matches('V').count(), 2, "{skip}");
    assert!(!adjacent.contains('V'), "{adjacent}");
    let source_x = self_loop.trim_start_matches('M').split_once(' ').unwrap().0;
    let target_x = self_loop
        .split_once('H')
        .unwrap()
        .1
        .split_once('V')
        .unwrap()
        .0;
    assert_ne!(
        source_x, target_x,
        "The self-transition must use two distinct ports"
    );
}

#[test]
fn an_unsaved_buffer_redraws_the_diagram() {
    let scratch = Scratch::new();
    let path = scratch.write("hotend.cadlo", HOTEND);
    let edited = HOTEND.replace("block pi = Blocks.PI", "block loop = Blocks.PI");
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
        "block error = Blocks.Difference",
        "block delta = Blocks.Difference",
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
