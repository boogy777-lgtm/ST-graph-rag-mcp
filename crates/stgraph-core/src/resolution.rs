use crate::facts::{EntityId, SymbolicReference, TargetKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefinitionKind {
    Pou,
    Type,
}

impl DefinitionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pou => "pou",
            Self::Type => "type",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefinitionCandidate {
    pub id: EntityId,
    pub name: String,
    pub file_path: String,
    pub kind: DefinitionKind,
}

pub fn choose_target<'a>(
    reference: &SymbolicReference,
    candidates: &'a [DefinitionCandidate],
    file_key: impl Fn(&str) -> String,
) -> Option<&'a DefinitionCandidate> {
    let mut matching: Vec<_> = candidates
        .iter()
        .filter(|candidate| candidate.name.eq_ignore_ascii_case(&reference.target_name))
        .filter(|candidate| match reference.target_kind {
            TargetKind::Any => true,
            TargetKind::Pou => candidate.kind == DefinitionKind::Pou,
            TargetKind::Type => candidate.kind == DefinitionKind::Type,
        })
        .collect();
    if let Some(target_file) = &reference.target_file {
        let target_key = file_key(target_file);
        matching.retain(|candidate| file_key(&candidate.file_path) == target_key);
    } else {
        let local_key = file_key(&reference.file_path);
        if matching
            .iter()
            .any(|candidate| file_key(&candidate.file_path) == local_key)
        {
            matching.retain(|candidate| file_key(&candidate.file_path) == local_key);
        }
    }
    if reference.target_kind == TargetKind::Any
        && matching
            .iter()
            .any(|candidate| candidate.kind == DefinitionKind::Pou)
    {
        matching.retain(|candidate| candidate.kind == DefinitionKind::Pou);
    }
    match matching.as_slice() {
        [candidate] => Some(candidate),
        _ => None,
    }
}
