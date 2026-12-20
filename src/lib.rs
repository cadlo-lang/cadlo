//! Load, check, interpret, and generate Rust from Cadlo source.
#![forbid(unsafe_code)]

mod blocks;
mod eval;
mod fixed;
mod generics;
mod host_runtime;
mod ir;
mod migrate;
mod project;
mod rust_emit;
mod states;
mod syntax;
mod testing;
mod units;

pub use eval::Value;
pub use fixed::Format;
pub use host_runtime::CsvTable;
pub use ir::{Enum, Function, Program, Record, Type};
pub use migrate::migrate_source;
pub use testing::TestVerdict;

use std::fs;
use std::io;
use std::path::Path;

impl Program {
    /// Resolve imports, type-check the source, and load its host entry points.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::compile(path.as_ref(), None, None)
    }

    /// Load a program and check two exported entry points as a v1 controller.
    pub fn load_controller(path: impl AsRef<Path>, init: &str, step: &str) -> Result<Self, String> {
        Self::compile(path.as_ref(), Some((init, step)), None)
    }

    /// Load a program, optionally selecting one exported block.
    pub fn load_controller_block(
        path: impl AsRef<Path>,
        init: &str,
        step: &str,
        block: Option<&str>,
    ) -> Result<Self, String> {
        Self::compile(path.as_ref(), Some((init, step)), block)
    }

    /// Generate Rust for the checked program and its exported entry points.
    pub fn emit_rust(&self) -> String {
        rust_emit::emit(self)
    }

    /// Find and check the hosted program's conventional entry point.
    pub fn application_entrypoint(&self) -> Result<usize, String> {
        const SIGNATURE: &str = "application requires fn main(args: List<String>) -> I64";
        let index = self
            .entrypoint("main")
            .or_else(|| self.function_index("main"))
            .ok_or(SIGNATURE)?;
        let function = &self.functions[index];
        if function.parameters != [Type::List(Box::new(Type::String))]
            || function.result != Type::I64
        {
            return Err(SIGNATURE.into());
        }
        Ok(index)
    }

    /// Generate the Rust library used by the hosted executable adapter.
    pub fn emit_application_rust(mut self) -> Result<String, String> {
        let entry = self.application_entrypoint()?;
        self.entrypoints.insert("main".into(), entry);
        Ok(self.emit_rust())
    }

    fn compile(
        path: &Path,
        controller: Option<(&str, &str)>,
        block: Option<&str>,
    ) -> Result<Self, String> {
        let mut project = project::Project::load(path)?;
        let mut program = ir::check(&mut project, controller.is_some(), block)
            .map_err(|error| project.render(error))?;
        let config = path.with_extension("host.toml");
        match fs::read_to_string(&config) {
            Ok(text) => {
                let table = text
                    .parse::<toml::Table>()
                    .map_err(|error| format!("{}: {error}", config.display()))?;
                if let Some(entrypoints) = table.get("entrypoints").and_then(toml::Value::as_table)
                {
                    program
                        .set_entrypoints(entrypoints)
                        .map_err(|error| format!("{}: {error}", config.display()))?;
                } else if table.get("types").and_then(toml::Value::as_table).is_none() {
                    return Err(format!(
                        "{}: expected an [entrypoints] table",
                        config.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", config.display())),
        }
        if let Some((init, step)) = controller {
            let (init, step) = program
                .controller_entries(init, step)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            program
                .check_controller(init, step)
                .map_err(|error| project.render(error.clone()))?;
            if program.period().is_none() {
                return Err(format!(
                    "{}: controller requires a period declaration, such as `period 1 s`",
                    path.display()
                ));
            }
        }
        Ok(program)
    }
}
