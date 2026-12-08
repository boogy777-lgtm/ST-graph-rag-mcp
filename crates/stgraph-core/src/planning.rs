use std::collections::BTreeSet;

use crate::facts::EntityId;
use crate::resolution::DefinitionCandidate;
use crate::source::SourceRevision;

pub const INDEX_FORMAT_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexPolicy {
    Incremental,
    Rebuild,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexedRevision {
    pub source: SourceRevision,
    pub format_version: u32,
}

pub fn needs_indexing(
    source: SourceRevision,
    previous: Option<IndexedRevision>,
    policy: IndexPolicy,
) -> bool {
    policy == IndexPolicy::Rebuild
        || previous
            != Some(IndexedRevision {
                source,
                format_version: INDEX_FORMAT_VERSION,
            })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefinitionDelta {
    pub removed: Vec<EntityId>,
    pub surviving: Vec<EntityId>,
    pub added: Vec<EntityId>,
    pub affected_names: Vec<String>,
}

pub fn definition_delta(
    previous: &[DefinitionCandidate],
    next: &[DefinitionCandidate],
) -> DefinitionDelta {
    let previous_ids: BTreeSet<_> = previous.iter().map(|value| &value.id).collect();
    let next_ids: BTreeSet<_> = next.iter().map(|value| &value.id).collect();
    let removed = previous
        .iter()
        .filter(|value| !next_ids.contains(&value.id))
        .map(|value| value.id.clone())
        .collect();
    let surviving = next
        .iter()
        .filter(|value| previous_ids.contains(&value.id))
        .map(|value| value.id.clone())
        .collect();
    let added = next
        .iter()
        .filter(|value| !previous_ids.contains(&value.id))
        .map(|value| value.id.clone())
        .collect();
    let mut seen_names = BTreeSet::new();
    let affected_names = previous
        .iter()
        .chain(next)
        .flat_map(|value| [value.name.as_str(), value.qualified_name()])
        .filter(|name| seen_names.insert(name.to_ascii_lowercase()))
        .map(str::to_owned)
        .collect();
    DefinitionDelta {
        removed,
        surviving,
        added,
        affected_names,
    }
}
