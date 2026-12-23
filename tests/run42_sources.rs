//! The controllers Run42 ships as Cadlo sources (its hotend and brushless-motor examples), as they
//! are written there. A release must still check, test and serve them: 0.4.0 broke the motor
//! drive with a type-inference regression that no test of this repository's own sources caught.
//! Copy them again when Run42's versions change.

use std::path::PathBuf;
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/run42")
        .join(name)
}

fn cadlo() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cadlo"))
}

fn success(command: &mut Command) -> String {
    let output = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    text
}

#[test]
fn the_hotend_controller_checks_and_is_a_controller() {
    let path = fixture("hotend.cadlo");
    success(cadlo().arg("check").arg(&path).arg("--controller"));
}

#[test]
fn each_motor_controller_checks_as_a_controller() {
    let path = fixture("drive.cadlo");
    for block in ["field_oriented", "block_commutation"] {
        success(
            cadlo()
                .arg("check")
                .arg(&path)
                .args(["--controller", "--block", block]),
        );
    }
}

#[test]
fn the_motor_drive_tests_pass_in_both_backends() {
    let path = fixture("drive.cadlo");
    let interpreted = success(cadlo().arg("test").arg(&path));
    assert!(interpreted.contains("PASS"), "{interpreted}");
    let native = success(
        cadlo()
            .arg("test")
            .arg(&path)
            .args(["--native", "--offline"]),
    );
    assert_eq!(native, interpreted);
}
