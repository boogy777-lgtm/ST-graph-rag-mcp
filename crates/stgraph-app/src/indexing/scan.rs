use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::{Arc, OnceLock},
};

use regex::Regex;
use tokio_util::sync::CancellationToken;
use walkdir::WalkDir;

use super::{IndexError, check_cancel};

pub const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules",
    ".git",
    ".vscode",
    ".code-graph-rag",
    "dist",
    "build",
    "bin",
    "obj",
];

pub async fn scan_files(
    root: PathBuf,
    patterns: Option<Vec<String>>,
    max_files: usize,
    cancel: CancellationToken,
) -> Result<Vec<PathBuf>, IndexError> {
    tokio::task::spawn_blocking(move || {
        check_cancel(&cancel)?;
        let patterns = exclusion_patterns(patterns)?;
        let mut files = Vec::new();
        let entries = WalkDir::new(&root)
            .max_open(32)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                if entry.depth() == 0 {
                    return true;
                }
                let relative = entry
                    .path()
                    .strip_prefix(&root)
                    .unwrap_or(entry.path())
                    .to_string_lossy()
                    .replace('\\', "/");
                !patterns.iter().any(|pattern| pattern.is_match(&relative))
            });
        for entry in entries {
            check_cancel(&cancel)?;
            let entry = entry.map_err(|error| IndexError::Scan(error.to_string()))?;
            if entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| {
                        value.eq_ignore_ascii_case("st") || value.eq_ignore_ascii_case("pou")
                    })
            {
                if files.len() == max_files {
                    return Err(IndexError::InvalidOptions(format!(
                        "workspace exceeds the {max_files}-file indexing budget"
                    )));
                }
                path_string(entry.path())?;
                files.push(entry.into_path());
            }
        }
        files.sort_by_cached_key(|path| {
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned();
            (
                !relative.starts_with("_common"),
                relative.to_lowercase(),
                relative,
            )
        });
        Ok(files)
    })
    .await
    .map_err(|error| IndexError::Worker(error.to_string()))?
}

fn exclusion_patterns(patterns: Option<Vec<String>>) -> Result<Arc<Vec<Regex>>, IndexError> {
    static DEFAULT: OnceLock<Arc<Vec<Regex>>> = OnceLock::new();
    let Some(patterns) = patterns else {
        return Ok(DEFAULT
            .get_or_init(|| {
                Arc::new(
                    DEFAULT_EXCLUDES
                        .iter()
                        .map(|pattern| compile_exclusion(pattern).expect("fixed exclusion pattern"))
                        .collect(),
                )
            })
            .clone());
    };
    if patterns.len() > 128 || patterns.iter().map(String::len).sum::<usize>() > 65_536 {
        return Err(IndexError::InvalidOptions(
            "excludePatterns exceed the 128-pattern/64 KiB budget".into(),
        ));
    }
    patterns
        .iter()
        .map(|pattern| compile_exclusion(pattern))
        .collect::<Result<Vec<_>, _>>()
        .map(Arc::new)
}

fn compile_exclusion(pattern: &str) -> Result<Regex, IndexError> {
    let pattern = pattern
        .replace('\\', "/")
        .split('*')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(".*");
    Regex::new(&format!("(?i)(^|/){pattern}($|/)"))
        .map_err(|error| IndexError::InvalidOptions(error.to_string()))
}

pub fn selected_files(
    root: &Path,
    paths: Vec<PathBuf>,
    max_files: usize,
) -> Result<Vec<PathBuf>, IndexError> {
    if paths.len() > max_files {
        return Err(IndexError::InvalidOptions(format!(
            "filePaths exceeds the {max_files}-file indexing budget"
        )));
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for path in paths {
        let path = normalize_path(if path.is_absolute() {
            path
        } else {
            root.join(path)
        });
        path_string(&path)?;
        if seen.insert(path.clone()) {
            result.push(path);
        }
    }
    Ok(result)
}

pub fn path_string(path: &Path) -> Result<String, IndexError> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        IndexError::InvalidOptions(format!("source path is not UTF-8: {}", path.display()))
    })
}

pub fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn normalize_path(path: PathBuf) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            component => result.push(component),
        }
    }
    result
}

pub async fn missing_files(
    paths: Vec<String>,
    cancel: CancellationToken,
) -> Result<Vec<String>, IndexError> {
    tokio::task::spawn_blocking(move || {
        let mut missing = Vec::new();
        for path in paths {
            check_cancel(&cancel)?;
            match std::fs::metadata(&path) {
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => missing.push(path),
                Err(error) => return Err(IndexError::Scan(format!("{path}: {error}"))),
            }
        }
        Ok(missing)
    })
    .await
    .map_err(|error| IndexError::Worker(error.to_string()))?
}
