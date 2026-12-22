//! The braces syntax and the 0.1 migration.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const LEGACY: &str = r#"import std.Math

# Header comment mentioning end and function.
record Sample   # trailing comment
    tick::I64
    values::Vec{Vec{F64, 2}, 3}
end

enum Mode
    Off
    On(I64, List{String})
end

module Hall
    public step, OFFSET

    const OFFSET = 2

    export function step(sample::Sample, mode::Mode) -> I64   # entry
        total = 0
        for i in 1:3
            match mode
            case Mode.Off
                total = total + 1
            case Mode.On(count, names)
                if count > 1 &&
                   total < 10   # continued
                    total = total + count
                elseif count == 1
                    total = 0
                else
                    total = -1
                end
                match names
                case Hall.Names.Empty
                    total = total
                end
            end
        end
        return total
    end
end
"#;

const MIGRATED: &str = r#"import std.Math

// Header comment mentioning end and function.
struct Sample {   // trailing comment
    tick: I64
    values: Vec<Vec<F64, 2>, 3>
}

enum Mode {
    Off
    On(I64, List<String>)
}

module Hall {
    public step, OFFSET

    const OFFSET = 2

    export fn step(sample: Sample, mode: Mode) -> I64 {   // entry
        total = 0
        for i in 1:3 {
            match mode {
                Mode.Off => {
                    total = total + 1
                }
                Mode.On(count, names) => {
                    if count > 1 &&
                       total < 10 {   // continued
                        total = total + count
                    } else if count == 1 {
                        total = 0
                    } else {
                        total = -1
                    }
                    match names {
                        Hall.Names.Empty => {
                            total = total
                        }
                    }
                }
            }
        }
        return total
    }
}
"#;

#[test]
fn rewrites_every_zero_one_construct_and_a_second_run_changes_nothing() {
    let migrated = cadlo::migrate_source("legacy.cadlo", LEGACY)
        .unwrap()
        .expect("a 0.1 source is rewritten");
    assert_eq!(migrated, MIGRATED);
    assert_eq!(cadlo::migrate_source("migrated.cadlo", &migrated), Ok(None));
}

#[test]
fn keeps_crlf_line_endings() {
    let crlf = LEGACY.replace('\n', "\r\n");
    let migrated = cadlo::migrate_source("legacy.cadlo", &crlf)
        .unwrap()
        .unwrap();
    assert_eq!(migrated, MIGRATED.replace('\n', "\r\n"));
}

#[test]
fn the_parser_reports_each_zero_one_construct_with_its_rewrite() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "legacy.cadlo",
        "record State\n    values::Vec{F64, 3}\nend\n\
         \n\
         function step(previous::State, gain::F64) -> State\n\
         \x20   if gain > 1.0\n\
         \x20       return previous\n\
         \x20   elseif gain < 0.0\n\
         \x20       return previous\n\
         \x20   else\n\
         \x20       return previous\n\
         \x20   end\n\
         end\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    for expected in [
        "error[E0010]: this source uses the 0.1 syntax; `cadlo fmt --migrate <path>` rewrites it",
        "1:1: error[E0011]: write `struct State {`",
        "2:5: error[E0011]: write `values: Vec<F64, 3>`",
        "3:1: error[E0011]: write `}`",
        "5:1: error[E0011]: write `fn step(previous: State, gain: F64) -> State {`",
        "6:5: error[E0011]: write `if gain > 1.0 {`",
        "8:5: error[E0011]: write `} else if gain < 0.0 {`",
        "10:5: error[E0011]: write `} else {`",
        "12:5: error[E0011]: write `}`",
        "13:1: error[E0011]: write `}`",
    ] {
        assert!(
            message.contains(expected),
            "missing {expected:?} in\n{message}"
        );
    }
}

#[test]
fn match_arms_are_reported_with_their_pattern() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "legacy.cadlo",
        "enum Mode\n    Off\n    On\nend\n\
         function pick(mode::Mode) -> I64\n\
         \x20   match mode\n\
         \x20   case Mode.Off\n\
         \x20       return 0\n\
         \x20   case Mode.On\n\
         \x20       return 1\n\
         \x20   end\n\
         end\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains(
            "7:5: error[E0011]: write `Mode.Off => {`, and close each match arm with `}`"
        ),
        "{message}"
    );
    assert!(
        message
            .contains("9:5: error[E0011]: write `Mode.On => {`, and close each match arm with `}`"),
        "{message}"
    );
    assert!(
        message.contains("6:5: error[E0011]: write `match mode {`"),
        "{message}"
    );
}

#[test]
fn unbalanced_zero_one_sources_are_reported_not_guessed() {
    let scratch = Scratch::new();
    let missing = scratch.write("missing.cadlo", "function f() -> I64\n    return 1\n");
    let message = failure(cadlo().arg("check").arg(&missing));
    assert!(
        message.contains("error[E0012]: this `function` block has no `end`"),
        "{message}"
    );

    let stray = scratch.write(
        "stray.cadlo",
        "function f() -> I64\n    return 1\nend\nend\n",
    );
    let message = failure(cadlo().arg("check").arg(&stray));
    assert!(
        message.contains("error[E0012]: `end` closes nothing"),
        "{message}"
    );

    let message = failure(cadlo().args(["fmt", "--migrate"]).arg(&stray));
    assert!(
        message.contains("error[E0012]: `end` closes nothing"),
        "{message}"
    );
    assert_eq!(
        fs::read_to_string(&stray).unwrap(),
        "function f() -> I64\n    return 1\nend\nend\n"
    );
}

#[test]
fn fmt_migrate_rewrites_files_in_place_and_leaves_current_sources_alone() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.path.join("src/nested")).unwrap();
    fs::create_dir_all(scratch.path.join("target")).unwrap();
    let old = scratch.write("src/old.cadlo", LEGACY);
    let nested = scratch.write("src/nested/also_old.cadlo", LEGACY);
    let current = scratch.write("src/current.cadlo", MIGRATED);
    let ignored = scratch.write("target/build.cadlo", LEGACY);
    let notes = scratch.write("src/notes.txt", LEGACY);

    let output = success(cadlo().args(["fmt", "--migrate"]).arg(&scratch.path));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Migrated 2 of 3 files"), "{stdout}");
    assert_eq!(fs::read_to_string(&old).unwrap(), MIGRATED);
    assert_eq!(fs::read_to_string(&nested).unwrap(), MIGRATED);
    assert_eq!(fs::read_to_string(&current).unwrap(), MIGRATED);
    assert_eq!(fs::read_to_string(&notes).unwrap(), LEGACY);
    assert_eq!(fs::read_to_string(&ignored).unwrap(), LEGACY);

    let output = success(cadlo().args(["fmt", "--migrate"]).arg(&scratch.path));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Migrated 0 of 3 files"), "{stdout}");
    assert_eq!(fs::read_to_string(&old).unwrap(), MIGRATED);

    // Only an explicit path reaches into `target`, and `fmt` needs `--migrate`.
    success(cadlo().args(["fmt", "--migrate"]).arg(&ignored));
    assert_eq!(fs::read_to_string(&ignored).unwrap(), MIGRATED);
    let message = failure(cadlo().args(["fmt"]).arg(&old));
    assert!(message.contains("usage: cadlo fmt --migrate"), "{message}");
}

#[test]
fn migrated_programs_check_and_run() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "main.cadlo",
        "enum Mode\n    Off\n    On(I64)\nend\n\
         function weight(mode::Mode) -> I64\n\
         \x20   match mode\n\
         \x20   case Mode.Off\n\
         \x20       return 0\n\
         \x20   case Mode.On(value)\n\
         \x20       if value > 2\n\
         \x20           return 2\n\
         \x20       elseif value > 0\n\
         \x20           return 1\n\
         \x20       end\n\
         \x20       return 0\n\
         \x20   end\n\
         end\n\
         function main(args::List{String}) -> I64\n\
         \x20   return weight(Mode.On(5)) + weight(Mode.On(1)) + weight(Mode.Off)\n\
         end\n",
    );
    let failed = failure(cadlo().arg("run").arg(&path));
    assert!(failed.contains("error[E0010]"), "{failed}");
    success(cadlo().args(["fmt", "--migrate"]).arg(&path));
    let output = cadlo().arg("run").arg(&path).output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

#[test]
fn the_current_syntax_allows_one_line_bodies_commas_and_single_statement_arms() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "current.cadlo",
        "struct Point { x: F64, y: F64 }\n\
         enum Shape { Dot, Circle(F64) }\n\
         fn area(shape: Shape) -> F64 {\n\
         \x20   match shape {\n\
         \x20       Shape.Dot => return 0.0\n\
         \x20       Shape.Circle(r) => { return r * r * 3.0 }\n\
         \x20   }\n\
         }\n\
         fn pick(a: Bool, b: Bool) -> I64 {\n\
         \x20   if a { return 1 } else if b { return 2 } else { return 3 }\n\
         }\n\
         fn total(values: Vec<I64, 2>) -> I64 {\n\
         \x20   sum = 0; sum = sum + values[1]\n\
         \x20   for i in 2:2 { sum = sum + values[i] }\n\
         \x20   return sum\n\
         }\n",
    );
    success(cadlo().arg("check").arg(&path));
}

#[test]
fn syntax_errors_name_the_missing_brace_or_arrow() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "broken.cadlo",
        "fn f(x: I64) -> I64\n    return x\n}\n\
         fn g(x: I64) -> I64 {\n    if x > 0 return x\n    return 0\n}\n\
         enum E { A }\n\
         fn h(e: E) -> I64 {\n    match e {\n        E.A return 1\n    }\n}\n",
    );
    let message = failure(cadlo().arg("check").arg(&path));
    assert!(
        message.contains("1:20: error[E0002]: expected '{' to open the function body"),
        "{message}"
    );
    assert!(
        message.contains("5:14: error[E0002]: expected '{' after the condition"),
        "{message}"
    );
    assert!(
        message.contains("11:13: error[E0002]: expected '=>' after the pattern"),
        "{message}"
    );
}

fn cadlo() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cadlo"));
    command.current_dir(env!("CARGO_MANIFEST_DIR"));
    command
}

fn success(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn failure(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        !output.status.success(),
        "{command:?} unexpectedly succeeded"
    );
    String::from_utf8(output.stderr).unwrap()
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("cadlo-migrate-{}-{sequence}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, file: impl AsRef<Path>, content: &str) -> PathBuf {
        let path = self.path.join(file);
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn current_sources_get_to_and_double_slash_comments_and_leave_strings_alone() {
    let old = "# note\nfn one() -> I64 {   # wire\n    return 1\n}\ntest \"a # b\" {\n    assert one() == 1\n}\n";
    let migrated = cadlo::migrate_source("current.cadlo", old);
    let text = migrated.unwrap().expect("rewritten");
    assert!(text.contains("// note"), "{text}");
    assert!(text.contains("-> I64 {   // wire"), "{text}");
    assert!(text.contains("\"a # b\""), "{text}");
    assert_eq!(cadlo::migrate_source("current.cadlo", &text), Ok(None));
}

#[test]
fn double_slash_comments_are_accepted_by_the_parser() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "slash.cadlo",
        "// header\nexport fn one() -> I64 {   // trailing\n    return 1\n}\n",
    );
    success(cadlo().arg("check").arg(&path));
}

#[test]
fn connect_arrows_become_to() {
    let source = std::fs::read_to_string("examples/closed-loop/ThermalController.cadlo").unwrap();
    let old = source.replace(" to ", " -> ");
    assert_ne!(old, source);
    let migrated = cadlo::migrate_source("old.cadlo", &old).unwrap().unwrap();
    assert!(
        migrated.contains("connect setpoint_c to error.a"),
        "{migrated}"
    );
}
