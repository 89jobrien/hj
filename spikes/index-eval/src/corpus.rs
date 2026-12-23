//! Loads every HANDOFF file under a directory into searchable chunks.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use walkdir::WalkDir;

/// One searchable unit of handoff content.
#[derive(Debug, Clone)]
pub struct DocChunk {
    pub id: String,
    pub text: String,
    pub source: PathBuf,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Default, Deserialize)]
struct HandoffDoc {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    log: Vec<LogEntry>,
}

#[derive(Debug, Deserialize)]
struct Item {
    id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LogEntry {
    date: Option<String>,
    summary: Option<String>,
}

/// Reads every `.ctx/HANDOFF.*.yaml` under `root`, skipping state files.
///
/// Files that fail to parse are skipped: one malformed handoff must not abort
/// the scan (real repos contain legacy shapes such as `HANDOFF.vz-efi-boot.yaml`).
pub fn load(root: &Path) -> Vec<DocChunk> {
    let mut chunks = Vec::new();
    for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !path.parent().is_some_and(|parent| parent.ends_with(".ctx"))
            || !name.starts_with("HANDOFF.")
            || !name.ends_with(".yaml")
            || name.contains(".state.")
        {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(doc) = serde_yaml::from_str::<HandoffDoc>(&contents) else {
            continue;
        };
        let file = path.display().to_string();
        for (index, item) in doc.items.iter().enumerate() {
            chunks.push(DocChunk {
                id: format!("{file}#item-{index}"),
                text: format!(
                    "[item] {} {}: {} {}",
                    item.id.as_deref().unwrap_or(""),
                    item.status.as_deref().unwrap_or(""),
                    item.title.as_deref().unwrap_or(""),
                    item.description.as_deref().unwrap_or("")
                ),
                source: path.to_path_buf(),
                occurred_at: DateTime::<Utc>::UNIX_EPOCH,
            });
        }
        for (index, entry) in doc.log.iter().enumerate() {
            chunks.push(DocChunk {
                id: format!("{file}#log-{index}"),
                text: format!(
                    "[log] {}: {}",
                    entry.date.as_deref().unwrap_or(""),
                    entry.summary.as_deref().unwrap_or("")
                ),
                source: path.to_path_buf(),
                occurred_at: parse_date(entry.date.as_deref()).unwrap_or(DateTime::<Utc>::UNIX_EPOCH),
            });
        }
    }
    chunks
}

fn parse_date(value: Option<&str>) -> Option<DateTime<Utc>> {
    let value = value?;
    let format = match value.len() {
        15 => "%Y%m%d.%H%M%S",
        19 => "%Y-%m-%dT%H:%M:%S",
        _ => return None,
    };
    chrono::NaiveDateTime::parse_from_str(value, format)
        .ok()
        .map(|naive| naive.and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_items_and_log_and_skips_broken_files() {
        let chunks = load(Path::new("tests/fixtures"));

        assert_eq!(
            chunks.len(),
            2,
            "one item and one log entry; state and broken files are excluded"
        );
        assert!(chunks[0].text.contains("[item] demo-1 open: Fix the parser"));
        assert!(chunks[1].text.contains("[log] 20261220.101500: Shipped the loader"));
        assert_eq!(
            chunks[1].occurred_at.format("%Y-%m-%d %H:%M").to_string(),
            "2026-12-20 10:15"
        );
    }
}
