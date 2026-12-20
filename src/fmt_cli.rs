use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage: cadlo fmt --migrate <source.cadlo|directory>...";

/// `cadlo fmt --migrate`: rewrite 0.1 sources to the current syntax in place.
/// Sources that already use it are left untouched, so a second run changes
/// nothing.
pub fn run(options: &[String], stdout: &mut impl Write) -> Result<(), String> {
    let [flag, paths @ ..] = options else {
        return Err(USAGE.into());
    };
    if flag != "--migrate" || paths.is_empty() {
        return Err(USAGE.into());
    }
    let mut files = Vec::new();
    for path in paths {
        collect(Path::new(path), true, &mut files)?;
    }
    let mut changed = 0;
    let mut errors = Vec::new();
    for file in &files {
        let label = file.display().to_string();
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => {
                errors.push(format!("{label}: {error}"));
                continue;
            }
        };
        match cadlo::migrate_source(&label, &text) {
            Ok(Some(migrated)) => {
                if let Err(error) = fs::write(file, migrated) {
                    errors.push(format!("{label}: {error}"));
                    continue;
                }
                changed += 1;
                writeln!(stdout, "Migrated {label}").map_err(|error| error.to_string())?;
            }
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    writeln!(stdout, "Migrated {changed} of {} files", files.len())
        .map_err(|error| error.to_string())?;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn collect(path: &Path, explicit: bool, files: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_dir() {
        let mut entries = fs::read_dir(path)
            .map_err(|error| format!("{}: {error}", path.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        entries.sort();
        for entry in entries {
            let name = entry
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if entry.is_dir() && (name == "target" || name.starts_with('.')) {
                continue;
            }
            collect(&entry, false, files)?;
        }
    } else if explicit
        || path
            .extension()
            .is_some_and(|extension| extension == "cadlo")
    {
        if !path.is_file() {
            return Err(format!("{}: no such file", path.display()));
        }
        files.push(path.to_path_buf());
    }
    Ok(())
}
