use std::path::Path;

use lsp_types::{Diagnostic, NumberOrString};
use serde_json::json;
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
            diagnostics: self
                .diagnostics
                .into_items()
                .into_iter()
                .map(|diagnostic| diagnostic_row(&file_path, diagnostic, now))
                .collect(),
        }
    }
}

fn context(context: Option<ReferenceContext>) -> Option<String> {
    context.map(|context| json!({"context":context.as_str()}).to_string())
}

fn diagnostic_row(file_path: &str, diagnostic: Diagnostic, now: i64) -> DiagnosticRow {
    let prefix: Vec<_> = diagnostic.message.encode_utf16().take(50).collect();
    DiagnosticRow {
        id: format!(
            "st:diag:{file_path}:{}:{}:{}",
            diagnostic.range.start.line,
            diagnostic.range.start.character,
            String::from_utf16_lossy(&prefix)
        ),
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
