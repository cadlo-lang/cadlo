use crate::syntax::{self, Diagnostic, Import};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum SourceKey {
    File(PathBuf),
    Bundled(&'static str),
}

pub struct Source {
    pub ast: syntax::File,
    pub imports: Vec<usize>,
    pub is_bundled: bool,
    pub label: String,
    pub(crate) text: String,
    pub(crate) offset: usize,
}

#[derive(Default)]
pub struct Project {
    pub sources: Vec<Source>,
    pub warnings: Vec<Diagnostic>,
    pub root: PathBuf,
    files: BTreeMap<SourceKey, usize>,
    active: Vec<usize>,
}

impl Project {
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_with_text(path, None)
    }

    /// Load a project, optionally replacing the root file with an unsaved editor buffer.
    pub fn load_with_text(path: &Path, text: Option<&str>) -> Result<Self, String> {
        let label = path.display().to_string();
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("{label}: {error}"))?;
        let mut project = Self {
            root: canonical.clone(),
            ..Self::default()
        };
        project.load_source(SourceKey::File(canonical), label, text.map(str::to_owned))?;
        Ok(project)
    }

    pub(crate) fn locate(&self, span: syntax::Span) -> crate::diagram::Location {
        let index = self
            .sources
            .partition_point(|source| source.offset <= span.start)
            .saturating_sub(1);
        let source = &self.sources[index];
        let start = span.start.saturating_sub(source.offset);
        let end = span
            .end
            .saturating_sub(source.offset)
            .min(source.text.len());
        let start = start.min(source.text.len());
        crate::diagram::Location {
            path: source.label.clone(),
            bundled: source.is_bundled,
            line: line_of(&source.text, start),
            column: column_of(&source.text, start),
            end_line: line_of(&source.text, end),
            end_column: column_of(&source.text, end),
        }
    }

    pub(crate) fn slice(&self, span: syntax::Span) -> String {
        let index = self
            .sources
            .partition_point(|source| source.offset <= span.start)
            .saturating_sub(1);
        let source = &self.sources[index];
        let start = span
            .start
            .saturating_sub(source.offset)
            .min(source.text.len());
        let end = span
            .end
            .saturating_sub(source.offset)
            .min(source.text.len());
        source.text[start..end].trim().to_owned()
    }

    pub fn ensure_std_time(&mut self) -> Result<(), String> {
        let time = self.load_source(
            SourceKey::Bundled(include_str!("../stdlib/Time.cadlo")),
            "std.Time".into(),
            None,
        )?;
        for source in &mut self.sources {
            let has_blocks = !source.ast.root.blocks.is_empty()
                || source.ast.root.tests.iter().any(|test| {
                    test.items
                        .iter()
                        .any(|item| matches!(item, syntax::TestItem::Instance(_)))
                })
                || source.ast.modules.iter().any(|module| {
                    !module.scope.blocks.is_empty()
                        || module.scope.tests.iter().any(|test| {
                            test.items
                                .iter()
                                .any(|item| matches!(item, syntax::TestItem::Instance(_)))
                        })
                });
            if !has_blocks {
                continue;
            }
            if source
                .ast
                .imports
                .iter()
                .any(|import| import.module.text == "Time")
            {
                continue;
            }
            source.ast.imports.push(syntax::Import {
                package: Some(syntax::Name {
                    text: "std".into(),
                    span: syntax::Span { start: 0, end: 0 },
                }),
                module: syntax::Name {
                    text: "Time".into(),
                    span: syntax::Span { start: 0, end: 0 },
                },
            });
            source.imports.push(time);
        }
        Ok(())
    }

    pub fn render(&self, diagnostic: Diagnostic) -> String {
        let index = self
            .sources
            .partition_point(|source| source.offset <= diagnostic.span.start);
        self.sources[index - 1].render(diagnostic)
    }

    fn load_source(
        &mut self,
        key: SourceKey,
        label: String,
        override_text: Option<String>,
    ) -> Result<usize, String> {
        if let Some(&id) = self.files.get(&key) {
            if let Some(start) = self.active.iter().position(|&active| active == id) {
                let chain = self.active[start..]
                    .iter()
                    .chain(std::iter::once(&id))
                    .map(|&id| self.sources[id].label.as_str())
                    .collect::<Vec<_>>()
                    .join(" -> ");
                return Err(format!("import cycle: {chain}"));
            }
            return Ok(id);
        }
        if self.active.len() == 128 {
            return Err("import nesting limit exceeded".into());
        }
        let text = match (&key, override_text) {
            (_, Some(text)) => text,
            (SourceKey::File(path), None) => {
                fs::read_to_string(path).map_err(|error| format!("{label}: {error}"))?
            }
            (SourceKey::Bundled(text), None) => (*text).to_owned(),
        };
        let offset = self
            .sources
            .last()
            .map_or(0, |source| source.offset + source.text.len() + 1);
        let ast = syntax::parse(&text, offset).map_err(|diagnostics| {
            diagnostics
                .into_iter()
                .map(|diagnostic| render(diagnostic, offset, &label, &text))
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let id = self.sources.len();
        self.files.insert(key.clone(), id);
        self.sources.push(Source {
            ast,
            imports: Vec::new(),
            is_bundled: matches!(key, SourceKey::Bundled(_)),
            label,
            text,
            offset,
        });
        self.active.push(id);
        for index in 0..self.sources[id].ast.imports.len() {
            let import = &self.sources[id].ast.imports[index];
            let span = import.module.span;
            let (target, label) = resolve_import(&key, import).map_err(|message| {
                self.sources[id].render(Diagnostic::new("E0110", span, message))
            })?;
            let imported = self.load_source(target, label, None)?;
            let module = &self.sources[id].ast.imports[index].module;
            if !self.sources[imported]
                .ast
                .modules
                .iter()
                .any(|declaration| declaration.name.text == module.text)
            {
                return Err(self.sources[id].render(Diagnostic::new(
                    "E0110",
                    module.span,
                    format!(
                        "'{}' does not declare module '{}'",
                        self.sources[imported].label, module.text
                    ),
                )));
            }
            self.sources[id].imports.push(imported);
        }
        self.active.pop();
        Ok(id)
    }
}

impl Source {
    fn render(&self, diagnostic: Diagnostic) -> String {
        render(diagnostic, self.offset, &self.label, &self.text)
    }
}

fn render(mut diagnostic: Diagnostic, offset: usize, label: &str, text: &str) -> String {
    diagnostic.span.start -= offset;
    diagnostic.span.end -= offset;
    diagnostic.render(label, text)
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

fn column_of(text: &str, offset: usize) -> usize {
    let offset = offset.min(text.len());
    text[..offset]
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .chars()
        .count()
        + 1
}

fn resolve_import(owner: &SourceKey, import: &Import) -> Result<(SourceKey, String), String> {
    let module = &import.module.text;
    let package = import.package.as_ref().map(|name| name.text.as_str());
    if package == Some("std") {
        let text = match module.as_str() {
            "Math" => include_str!("../stdlib/Math.cadlo"),
            "Control" => include_str!("../stdlib/Control.cadlo"),
            "Csv" => include_str!("../stdlib/Csv.cadlo"),
            "Text" => include_str!("../stdlib/Text.cadlo"),
            "Io" => include_str!("../stdlib/Io.cadlo"),
            "Test" => include_str!("../stdlib/Test.cadlo"),
            "Time" => include_str!("../stdlib/Time.cadlo"),
            "Blocks" => include_str!("../stdlib/Blocks.cadlo"),
            _ => return Err(format!("unknown standard-library module 'std.{module}'")),
        };
        return Ok((SourceKey::Bundled(text), format!("std.{module}")));
    }
    let SourceKey::File(owner) = owner else {
        return Err("standard-library modules can only import from std".into());
    };
    let directory = owner.parent().unwrap();
    let manifest = directory
        .ancestors()
        .map(|ancestor| ancestor.join("Cadlo.toml"))
        .find(|path| path.is_file());
    let path = if let Some(alias) = package {
        let manifest =
            manifest.ok_or_else(|| format!("import '{alias}.{module}' requires a Cadlo.toml"))?;
        dependency_path(&manifest, alias)?
            .join("src")
            .join("lib.cadlo")
    } else {
        let directory = manifest.as_deref().map_or_else(
            || directory.to_path_buf(),
            |manifest| manifest.parent().unwrap().join("src"),
        );
        directory.join(format!("{module}.cadlo"))
    };
    let label = path.display().to_string();
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("{label}: {error}"))?;
    Ok((SourceKey::File(canonical), label))
}

fn dependency_path(manifest: &Path, alias: &str) -> Result<PathBuf, String> {
    let label = manifest.display();
    let text = fs::read_to_string(manifest).map_err(|error| format!("{label}: {error}"))?;
    let table = text
        .parse::<toml::Table>()
        .map_err(|error| format!("{label}: {error}"))?;
    let dependencies = table.get("dependencies").and_then(toml::Value::as_table);
    let mut candidates = dependencies
        .into_iter()
        .flatten()
        .filter(|(name, _)| name.replace('-', "_") == alias);
    let Some((_, dependency)) = candidates.next() else {
        return Err(format!("{label}: unknown dependency '{alias}'"));
    };
    if candidates.next().is_some() {
        return Err(format!(
            "{label}: multiple dependencies normalize to '{alias}'"
        ));
    }
    let path = dependency
        .as_table()
        .and_then(|table| table.get("path"))
        .and_then(toml::Value::as_str)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| format!("{label}: dependency '{alias}' requires a local path"))?;
    Ok(manifest.parent().unwrap().join(path))
}
