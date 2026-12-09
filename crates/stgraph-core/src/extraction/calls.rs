use std::collections::BTreeMap;

use crate::facts::{
    EntityId, FileFacts, PouDefinition, ReferenceContext, RelationKind, SemanticCall, SourceRange,
    SymbolicReference, TargetKind,
};

use super::declarations::named_type;
use super::entities::clean_symbol_name;
use super::lexical::{
    identifier_len, is_identifier_part, is_identifier_start, mask_non_code, source_line, utf16_len,
    whitespace_len,
};
use super::standard_functions::IEC_STANDARD_FUNCTIONS;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallCandidate {
    pub callee_name: String,
    pub line: u32,
    pub character: u32,
}

pub fn is_standard_call_name(name: &str) -> bool {
    if name.is_ascii() {
        return IEC_STANDARD_FUNCTIONS
            .binary_search_by(|candidate| {
                candidate
                    .bytes()
                    .cmp(name.bytes().map(|byte| byte.to_ascii_uppercase()))
            })
            .is_ok();
    }
    IEC_STANDARD_FUNCTIONS
        .binary_search(&name.to_uppercase().as_str())
        .is_ok()
}

pub fn extract_call_candidates(content: &str) -> Vec<CallCandidate> {
    let masked = mask_non_code(content);
    let mut calls = Vec::new();
    for (line_index, line) in masked.split('\n').enumerate() {
        let bytes = line.as_bytes();
        let mut cursor = 0;
        let mut column_offset = 0;
        let mut column = 0;
        while cursor < bytes.len() {
            let start = cursor;
            if !is_identifier_start(bytes[start])
                || start > 0 && (is_identifier_part(bytes[start - 1]) || bytes[start - 1] == b'.')
            {
                cursor += 1;
                continue;
            }
            let mut end = start + identifier_len(&line[start..], false);
            while bytes.get(end) == Some(&b'.')
                && bytes
                    .get(end + 1)
                    .is_some_and(|byte| is_identifier_start(*byte))
            {
                end += 1 + identifier_len(&line[end + 1..], false);
            }
            let after_name = end + whitespace_len(&line[end..]);
            if bytes.get(after_name) != Some(&b'(') {
                cursor = end;
                continue;
            }
            cursor = after_name + 1;
            let name = &line[start..end];
            if name.starts_with('_') || is_standard_call_name(name) {
                continue;
            }
            column += utf16_len(&line[column_offset..start]);
            column_offset = start;
            calls.push(CallCandidate {
                callee_name: name.to_owned(),
                line: source_line(line_index),
                character: u32::try_from(column).unwrap_or(u32::MAX),
            });
        }
    }
    calls
}

pub fn collect_call_references(
    facts: &FileFacts,
    semantic_calls: &[SemanticCall],
) -> Vec<SymbolicReference> {
    let pou_by_id: BTreeMap<_, _> = facts.pous.iter().map(|pou| (&pou.id, pou)).collect();
    let mut references = Vec::new();
    let mut reference_positions = BTreeMap::new();
    let mut semantic_sites: BTreeMap<&EntityId, Vec<SourceRange>> = BTreeMap::new();
    for call in semantic_calls {
        let Some(pou) = pou_by_id.get(&call.caller_id) else {
            continue;
        };
        let name = call.target_name.as_deref().map(clean_symbol_name);
        if name.is_some_and(is_standard_call_name) {
            continue;
        }
        semantic_sites
            .entry(&pou.id)
            .or_default()
            .extend(&call.ranges);
        let Some(name) = name else { continue };
        if call.ranges.is_empty() {
            add_call_reference(
                &mut references,
                &mut reference_positions,
                facts,
                pou,
                name,
                call.target_file.as_deref(),
                pou.start_line,
                ReferenceContext::LspCallHierarchy,
            );
        } else {
            for range in &call.ranges {
                add_call_reference(
                    &mut references,
                    &mut reference_positions,
                    facts,
                    pou,
                    name,
                    call.target_file.as_deref(),
                    range.start.line.saturating_add(1),
                    ReferenceContext::LspCallHierarchy,
                );
            }
        }
    }

    let mut variable_types: BTreeMap<&EntityId, BTreeMap<String, String>> = BTreeMap::new();
    for variable in &facts.variables {
        if let Some(target) = named_type(&variable.var_type) {
            variable_types
                .entry(&variable.pou_id)
                .or_default()
                .insert(variable.name.to_uppercase(), target);
        }
    }
    let mut ordered_pous: Vec<_> = facts.pous.iter().collect();
    ordered_pous.sort_by_key(|pou| pou.start_line);
    for call in extract_call_candidates(facts.source.text()) {
        let index = ordered_pous.partition_point(|pou| pou.start_line <= call.line);
        let Some(pou) = index.checked_sub(1).map(|index| ordered_pous[index]) else {
            continue;
        };
        if pou.end_line.is_some_and(|end| call.line > end)
            || semantic_sites
                .get(&pou.id)
                .is_some_and(|ranges| ranges.iter().any(|range| call_overlaps(&call, range)))
        {
            continue;
        }
        let name = variable_types
            .get(&pou.id)
            .and_then(|variables| variables.get(&call.callee_name.to_uppercase()))
            .map_or(call.callee_name.as_str(), String::as_str);
        if !is_standard_call_name(name) {
            add_call_reference(
                &mut references,
                &mut reference_positions,
                facts,
                pou,
                name,
                None,
                call.line,
                ReferenceContext::SourceCandidate,
            );
        }
    }
    references
}

fn call_overlaps(call: &CallCandidate, range: &SourceRange) -> bool {
    let line = call.line.saturating_sub(1);
    if line < range.start.line || line > range.end.line {
        return false;
    }
    let start = if line == range.start.line {
        range.start.character
    } else {
        0
    };
    let end = if line == range.end.line {
        range.end.character
    } else {
        u32::MAX
    };
    let length = u32::try_from(call.callee_name.encode_utf16().count()).unwrap_or(u32::MAX);
    call.character.saturating_add(length) > start && call.character < end
}

#[allow(clippy::too_many_arguments)]
fn add_call_reference(
    references: &mut Vec<SymbolicReference>,
    positions: &mut BTreeMap<EntityId, usize>,
    facts: &FileFacts,
    pou: &PouDefinition,
    name: &str,
    target_file: Option<&str>,
    line: u32,
    context: ReferenceContext,
) {
    let caller = pou
        .id
        .as_str()
        .strip_prefix("st:")
        .and_then(|id| id.strip_prefix(&facts.file_path))
        .and_then(|id| id.strip_prefix(':'))
        .unwrap_or(&pou.name);
    let id = EntityId(format!(
        "st:rel:call:{}:{}:{}:{line}",
        facts.file_path,
        caller,
        name.to_uppercase()
    ));
    if positions.contains_key(&id) && context != ReferenceContext::LspCallHierarchy {
        return;
    }
    let reference = SymbolicReference {
        id: id.clone(),
        from_id: pou.id.clone(),
        target_name: name.to_owned(),
        target_kind: TargetKind::Pou,
        target_file: target_file.map(str::to_owned),
        relation_type: RelationKind::Calls,
        file_path: facts.file_path.clone(),
        line: Some(line),
        context: Some(context),
    };
    if let Some(index) = positions.get(&id) {
        references[*index] = reference;
    } else {
        positions.insert(id, references.len());
        references.push(reference);
    }
}
