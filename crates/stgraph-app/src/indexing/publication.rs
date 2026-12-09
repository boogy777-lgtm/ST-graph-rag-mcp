use std::{collections::BTreeMap, fmt::Write, path::Path};

use lsp_types::{Diagnostic, NumberOrString};
use serde_json::json;
use sha2::{Digest, Sha256};
use stgraph_core::{
    facts::{FileFacts, ReferenceContext},
    planning::INDEX_FORMAT_VERSION,
};

use crate::{
    lsp::{DocumentTicket, PublishedDiagnostics, SymbolSnapshot, file_uri},
    store::{
        DiagnosticRow, FieldRow, FilePublication, FileRow, PouRow, RelationshipRow,
        SymbolicReferenceRow, TypeRow, VariableListRow, VariableRow,
    },
};

use super::{ConfirmedCalls, IndexError};

pub(super) struct ReadySnapshot {
    facts: FileFacts,
    diagnostics: PublishedDiagnostics,
}

impl ReadySnapshot {
    pub(super) fn new(
        facts: FileFacts,
        symbols: &SymbolSnapshot,
        calls: &ConfirmedCalls,
        diagnostics: PublishedDiagnostics,
    ) -> Result<Self, IndexError> {
        let document: &DocumentTicket = symbols.document();
        if file_uri(Path::new(&facts.file_path))? != document.uri()
            || document != diagnostics.document()
            || document != &calls.document
            || facts.source.revision() != document.source_revision()
            || diagnostics
                .version()
                .is_some_and(|version| version != document.version())
        {
            return Err(IndexError::SnapshotMismatch);
        }
        Ok(Self { facts, diagnostics })
    }

    pub(super) fn publication(self, now: i64) -> FilePublication {
        let facts = self.facts;
        let file_path = facts.file_path;
        FilePublication {
            file: FileRow {
                path: file_path.clone(),
                hash: facts.source.revision().to_string(),
                last_indexed: now,
                pou_count: facts.pous.len() as i64,
                var_count: facts.variables.len() as i64,
                index_version: i64::from(INDEX_FORMAT_VERSION),
            },
            pous: facts
                .pous
                .into_iter()
                .map(|pou| PouRow {
                    id: pou.id.0,
                    name: pou.name,
                    pou_type: pou.pou_type.as_str().into(),
                    file_path: pou.file_path,
                    start_line: pou.start_line.into(),
                    end_line: pou.end_line.map(Into::into),
                    namespace: pou.namespace,
                    extends: pou.extends,
                    implements: (!pou.implements.is_empty())
                        .then(|| json!(pou.implements).to_string()),
                    signature: pou.signature,
                    created_at: now,
                    updated_at: now,
                })
                .collect(),
            variables: facts
                .variables
                .into_iter()
                .map(|variable| VariableRow {
                    id: variable.id.0,
                    pou_id: variable.pou_id.0,
                    name: variable.name,
                    direction: variable.direction.as_str().into(),
                    var_type: variable.var_type,
                    default_value: variable.default_value,
                    start_line: variable.start_line.map(Into::into),
                    end_line: variable.end_line.map(Into::into),
                })
                .collect(),
            variable_lists: facts
                .variable_lists
                .into_iter()
                .map(|list| VariableListRow {
                    id: list.id.0,
                    file_path: list.file_path,
                    name: list.name,
                    direction: list.direction.as_str().into(),
                    start_line: list.start_line.map(Into::into),
                    end_line: list.end_line.map(Into::into),
                })
                .collect(),
            types: facts
                .types
                .into_iter()
                .map(|ty| TypeRow {
                    id: ty.id.0,
                    name: ty.name,
                    type_kind: ty.type_kind.as_str().into(),
                    file_path: ty.file_path,
                    start_line: ty.start_line.into(),
                    end_line: ty.end_line.map(Into::into),
                    definition: ty.definition,
                    created_at: now,
                })
                .collect(),
            fields: facts
                .fields
                .into_iter()
                .map(|field| FieldRow {
                    id: field.id.0,
                    parent_type_id: field.type_id.0,
                    name: field.name,
                    field_type: field.field_type,
                    default_value: field.default_value,
                    start_line: field.start_line.map(Into::into),
                    end_line: None,
                    file_path: file_path.clone(),
                })
                .collect(),
            relationships: facts
                .relationships
                .into_iter()
                .map(|relation| RelationshipRow {
                    id: relation.id.0,
                    from_id: relation.from_id.0,
                    to_id: relation.to_id.0,
                    relationship_type: relation.relation_type.as_str().into(),
                    file_path: relation.file_path,
                    line: relation.line.map(Into::into),
                    metadata: context(relation.context),
                })
                .collect(),
            symbolic_references: facts
                .references
                .into_iter()
                .map(|reference| SymbolicReferenceRow {
                    id: reference.id.0,
                    from_id: reference.from_id.0,
                    target_name: reference.target_name,
                    target_kind: reference.target_kind.as_str().into(),
                    target_file: reference.target_file,
                    relationship_type: reference.relation_type.as_str().into(),
                    file_path: reference.file_path,
                    line: reference.line.map(Into::into),
                    metadata: context(reference.context),
                })
                .collect(),
            diagnostics: diagnostic_rows(&file_path, self.diagnostics.into_items(), now),
        }
    }
}

fn context(context: Option<ReferenceContext>) -> Option<String> {
    context.map(|context| json!({"context":context.as_str()}).to_string())
}

struct DiagnosticGroup {
    first: (usize, Diagnostic),
    additional: Vec<(usize, Diagnostic)>,
}

fn diagnostic_rows(file_path: &str, diagnostics: Vec<Diagnostic>, now: i64) -> Vec<DiagnosticRow> {
    let mut groups = BTreeMap::<String, DiagnosticGroup>::new();
    for (index, diagnostic) in diagnostics.into_iter().enumerate() {
        let id = diagnostic_id(file_path, &diagnostic);
        match groups.entry(id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(DiagnosticGroup {
                    first: (index, diagnostic),
                    additional: Vec::new(),
                });
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().additional.push((index, diagnostic));
            }
        }
    }
    let mut rows = Vec::with_capacity(groups.len());
    for (legacy_id, group) in groups {
        if group.additional.is_empty() {
            let (index, diagnostic) = group.first;
            rows.push((index, diagnostic_row(file_path, diagnostic, legacy_id, now)));
            continue;
        }
        let mut unique = BTreeMap::new();
        for (index, diagnostic) in std::iter::once(group.first).chain(group.additional) {
            let mut payload =
                serde_json::to_value(&diagnostic).expect("serializable LSP diagnostic");
            payload.sort_all_objects();
            let payload = serde_json::to_vec(&payload).expect("serializable diagnostic payload");
            unique.entry(payload).or_insert((index, diagnostic));
        }
        let collision = unique.len() > 1;
        for (payload, (index, diagnostic)) in unique {
            let mut id = legacy_id.clone();
            if collision {
                id.push_str(":sha256:");
                id.reserve(64);
                for byte in Sha256::digest(&payload) {
                    let _ = write!(id, "{byte:02x}");
                }
            }
            rows.push((index, diagnostic_row(file_path, diagnostic, id, now)));
        }
    }
    rows.sort_unstable_by_key(|(index, _)| *index);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn diagnostic_id(file_path: &str, diagnostic: &Diagnostic) -> String {
    let prefix: Vec<_> = diagnostic.message.encode_utf16().take(50).collect();
    format!(
        "st:diag:{file_path}:{}:{}:{}",
        diagnostic.range.start.line,
        diagnostic.range.start.character,
        String::from_utf16_lossy(&prefix)
    )
}

fn diagnostic_row(file_path: &str, diagnostic: Diagnostic, id: String, now: i64) -> DiagnosticRow {
    DiagnosticRow {
        id,
        file_path: file_path.to_owned(),
        line: i64::from(diagnostic.range.start.line) + 1,
        column: Some(i64::from(diagnostic.range.start.character) + 1),
        severity: diagnostic
            .severity
            .and_then(|severity| json!(severity).as_i64()),
        code: diagnostic.code.map(|code| match code {
            NumberOrString::Number(value) => value.to_string(),
            NumberOrString::String(value) => value,
        }),
        message: diagnostic.message,
        source: diagnostic.source,
        created_at: now,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use lsp_types::{DiagnosticSeverity, DiagnosticTag, Position, Range};

    use super::*;

    fn diagnostic(message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            range: Range::new(Position::new(4, 3), Position::new(4, 8)),
            severity: Some(DiagnosticSeverity::WARNING),
            code: Some(NumberOrString::String("W001".into())),
            source: Some("fixture".into()),
            message: message.into(),
            ..Diagnostic::default()
        }
    }

    #[test]
    fn identical_diagnostics_collapse_without_changing_the_legacy_utf16_id() {
        let diagnostic = diagnostic(format!("{}😀 trailing", "a".repeat(49)));
        let rows = diagnostic_rows("test.st", vec![diagnostic; 3], 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].id,
            format!("st:diag:test.st:4:3:{}�", "a".repeat(49))
        );
        assert_eq!(rows[0].created_at, 10);
    }

    #[test]
    fn distinct_long_messages_keep_separate_stable_ids_and_first_occurrence_order() {
        let first = diagnostic(format!("{} first", "a".repeat(50)));
        let second = diagnostic(format!("{} second", "a".repeat(50)));
        let unrelated = diagnostic("other diagnostic");
        let rows = diagnostic_rows(
            "test.st",
            vec![
                first.clone(),
                unrelated.clone(),
                second.clone(),
                first.clone(),
            ],
            10,
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].message, first.message);
        assert_eq!(rows[1].message, unrelated.message);
        assert_eq!(rows[2].message, second.message);
        let prefix = format!("{}:sha256:", diagnostic_id("test.st", &first));
        for row in [&rows[0], &rows[2]] {
            assert!(row.id.starts_with(&prefix));
            assert_eq!(row.id.len(), prefix.len() + 64);
        }
        assert_ne!(rows[0].id, rows[2].id);
        assert_eq!(rows[1].id, diagnostic_id("test.st", &unrelated));
        let reverse = diagnostic_rows("test.st", vec![second, unrelated, first], 20);
        let identities = |rows: Vec<DiagnosticRow>| {
            rows.into_iter()
                .map(|row| (row.message, row.id))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(identities(rows), identities(reverse));
    }

    #[test]
    fn collision_identity_includes_full_diagnostic_payload() {
        let original = diagnostic("same position and message");
        let mut values = vec![original.clone()];
        let mut severity = original.clone();
        severity.severity = Some(DiagnosticSeverity::ERROR);
        values.push(severity);
        let mut code = original.clone();
        code.code = Some(NumberOrString::Number(1));
        values.push(code);
        let mut source = original.clone();
        source.source = Some("another analyzer".into());
        values.push(source);
        let mut range = original.clone();
        range.range.end.character += 1;
        values.push(range);
        let mut tags = original.clone();
        tags.tags = Some(vec![DiagnosticTag::UNNECESSARY]);
        values.push(tags);
        let mut related = original.clone();
        related.related_information = Some(Vec::new());
        values.push(related);
        let mut data = original;
        data.data = Some(json!({"rule": "specific"}));
        values.push(data);
        let rows = diagnostic_rows("test.st", values.clone(), 10);
        assert_eq!(rows.len(), values.len());
        assert_eq!(
            rows.iter()
                .map(|row| &row.id)
                .collect::<BTreeSet<_>>()
                .len(),
            values.len()
        );
        values.reverse();
        let reversed = diagnostic_rows("test.st", values, 20);
        assert_eq!(
            rows.into_iter().map(|row| row.id).collect::<BTreeSet<_>>(),
            reversed
                .into_iter()
                .map(|row| row.id)
                .collect::<BTreeSet<_>>()
        );
    }

    #[test]
    fn diagnostic_data_object_order_is_not_part_of_identity() {
        let mut first = diagnostic("same message");
        first.data = Some(
            serde_json::from_str(r#"{"b":2,"a":{"d":4,"c":3},"items":[{"f":6,"e":5}]}"#).unwrap(),
        );
        let mut reordered = first.clone();
        reordered.data = Some(
            serde_json::from_str(r#"{"items":[{"e":5,"f":6}],"a":{"c":3,"d":4},"b":2}"#).unwrap(),
        );
        let single = diagnostic_rows("test.st", vec![first.clone(), reordered.clone()], 10);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].id, diagnostic_id("test.st", &first));
        let mut distinct = first.clone();
        distinct.data = Some(json!({"b":3}));
        let forward = diagnostic_rows("test.st", vec![first, distinct.clone()], 10);
        let reverse = diagnostic_rows("test.st", vec![distinct, reordered], 10);
        assert_eq!(forward.len(), 2);
        assert_eq!(reverse.len(), 2);
        assert_eq!(forward[0].id, reverse[1].id);
        assert_eq!(forward[1].id, reverse[0].id);
    }
}
