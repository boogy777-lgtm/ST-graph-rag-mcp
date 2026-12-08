use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::ExportMode;

pub(super) const MANIFEST_FILE: &str = ".code-graph-rag-manifest.json";
pub(super) const CACHE_FILE: &str = ".code-graph-rag-cache.json";
pub(super) const SERVICE_DIR: &str = ".code-graph-rag-export";
pub(super) const JOURNAL_FILE: &str = "intent.json";
pub(super) const MAX_BATCH_PAGES: usize = 64;
pub(super) const MAX_BATCH_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_MANIFEST_BYTES: usize = 128 * 1024 * 1024;
pub(super) const INDEX_KEY: &str = "index\0_index";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum PageKind {
    Pou,
    Type,
    Index,
}

impl PageKind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Pou => "pou",
            Self::Type => "type",
            Self::Index => "index",
        }
    }

    pub(super) fn key(self, id: &str) -> String {
        format!("{}\0{id}", self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ManifestPage {
    pub stable_id: String,
    pub name: String,
    pub kind: PageKind,
    pub relative_path: String,
    pub published_hash: String,
    pub timestamp: u64,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Manifest {
    pub format_version: u32,
    pub revision: u64,
    pub pages: BTreeMap<String, ManifestPage>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            format_version: 1,
            revision: 0,
            pages: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "state", content = "hash", rename_all = "camelCase")]
pub(super) enum ExpectedBefore {
    Absent,
    Hash(String),
}

#[derive(Clone, Debug)]
pub(super) struct PagePlan {
    pub key: String,
    pub page: ManifestPage,
    pub expected_before: ExpectedBefore,
    pub write: bool,
    pub rendered: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct IntentEntry {
    pub key: String,
    pub relative_path: String,
    pub last_published_hash: Option<String>,
    pub expected_before: ExpectedBefore,
    pub desired_hash: String,
    pub staging_path: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PublishIntent {
    pub format_version: u32,
    pub run_id: String,
    pub mode: ExportMode,
    pub base_manifest_revision: u64,
    pub next_manifest_revision: u64,
    pub entries: Vec<IntentEntry>,
    pub updates: BTreeMap<String, ManifestPage>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) struct CacheEntry {
    pub hash: String,
    pub timestamp: u64,
}

pub(super) fn cache_from_manifest(manifest: &Manifest) -> BTreeMap<String, CacheEntry> {
    manifest
        .pages
        .values()
        .filter(|page| page.active && page.kind != PageKind::Index)
        .map(|page| {
            (
                page.stable_id.clone(),
                CacheEntry {
                    hash: page.published_hash.clone(),
                    timestamp: page.timestamp,
                },
            )
        })
        .collect()
}
