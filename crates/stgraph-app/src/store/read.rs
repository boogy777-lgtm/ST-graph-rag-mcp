use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Params, Row};

use super::{
    DbState, DiagnosticRow, FieldRow, FileRow, GraphSnapshot, JobControl, PouRow, RelationshipRow,
    StoreError, StoreResult, SymbolicReferenceRow, TypeRow, VariableListRow, VariableRow,
};

pub(super) const POU_COLUMNS: &str = "id,name,pou_type,file_path,start_line,end_line,namespace,extends,implements,signature,created_at,updated_at";
pub(super) const TYPE_COLUMNS: &str =
    "id,name,type_kind,file_path,start_line,end_line,definition,created_at";
pub(super) const VARIABLE_COLUMNS: &str =
    "id,pou_id,name,direction,var_type,default_value,start_line,end_line";
pub(super) const LIST_COLUMNS: &str = "id,file_path,name,direction,start_line,end_line";
pub(super) const FIELD_COLUMNS: &str =
    "id,parent_type_id,name,field_type,default_value,start_line,end_line,file_path";
pub(super) const REL_COLUMNS: &str = "id,from_id,to_id,type,file_path,line,metadata";
pub(super) const REF_COLUMNS: &str =
    "id,from_id,target_name,target_kind,target_file,type,file_path,line,metadata";
pub(super) const FILE_COLUMNS: &str = "path,hash,last_indexed,pou_count,var_count,index_version";
pub(super) const DIAGNOSTIC_COLUMNS: &str =
    "id,file_path,line,column,severity,code,message,source,created_at";

pub(super) fn count(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    value
        .try_into()
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}

pub(super) fn statistics(state: &mut DbState) -> StoreResult<super::StoreStatistics> {
    let db_bytes = state
        .connection
        .path()
        .filter(|path| !path.is_empty())
        .map(std::fs::metadata)
        .transpose()?
        .map_or(0, |metadata| metadata.len());
    Ok(state.connection.query_row(
        "SELECT (SELECT COUNT(*) FROM st_pous),(SELECT COUNT(*) FROM st_variables),
         (SELECT COUNT(*) FROM st_types),(SELECT COUNT(*) FROM st_relationships),(SELECT COUNT(*) FROM st_files)",
        [], |row| Ok(super::StoreStatistics { pous:count(row,0)?,variables:count(row,1)?,types:count(row,2)?,relationships:count(row,3)?,files:count(row,4)?,db_bytes })
    )?)
}

pub(super) fn pou_row(row: &Row<'_>) -> rusqlite::Result<PouRow> {
    Ok(PouRow {
        id: row.get(0)?,
        name: row.get(1)?,
        pou_type: row.get(2)?,
        file_path: row.get(3)?,
        start_line: row.get(4)?,
        end_line: row.get(5)?,
        namespace: row.get(6)?,
        extends: row.get(7)?,
        implements: row.get(8)?,
        signature: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

pub(super) fn type_row(row: &Row<'_>) -> rusqlite::Result<TypeRow> {
    Ok(TypeRow {
        id: row.get(0)?,
        name: row.get(1)?,
        type_kind: row.get(2)?,
        file_path: row.get(3)?,
        start_line: row.get(4)?,
        end_line: row.get(5)?,
        definition: row.get(6)?,
        created_at: row.get(7)?,
    })
}

pub(super) fn variable_row(row: &Row<'_>) -> rusqlite::Result<VariableRow> {
    Ok(VariableRow {
        id: row.get(0)?,
        pou_id: row.get(1)?,
        name: row.get(2)?,
        direction: row.get(3)?,
        var_type: row.get(4)?,
        default_value: row.get(5)?,
        start_line: row.get(6)?,
        end_line: row.get(7)?,
    })
}

pub(super) fn list_row(row: &Row<'_>) -> rusqlite::Result<VariableListRow> {
    Ok(VariableListRow {
        id: row.get(0)?,
        file_path: row.get(1)?,
        name: row.get(2)?,
        direction: row.get(3)?,
        start_line: row.get(4)?,
        end_line: row.get(5)?,
    })
}

pub(super) fn field_row(row: &Row<'_>) -> rusqlite::Result<FieldRow> {
    Ok(FieldRow {
        id: row.get(0)?,
        parent_type_id: row.get(1)?,
        name: row.get(2)?,
        field_type: row.get(3)?,
        default_value: row.get(4)?,
        start_line: row.get(5)?,
        end_line: row.get(6)?,
        file_path: row.get(7)?,
    })
}

pub(super) fn relationship_row(row: &Row<'_>) -> rusqlite::Result<RelationshipRow> {
    Ok(RelationshipRow {
        id: row.get(0)?,
        from_id: row.get(1)?,
        to_id: row.get(2)?,
        relationship_type: row.get(3)?,
        file_path: row.get(4)?,
        line: row.get(5)?,
        metadata: row.get(6)?,
    })
}

pub(super) fn reference_row(row: &Row<'_>) -> rusqlite::Result<SymbolicReferenceRow> {
    Ok(SymbolicReferenceRow {
        id: row.get(0)?,
        from_id: row.get(1)?,
        target_name: row.get(2)?,
        target_kind: row.get(3)?,
        target_file: row.get(4)?,
        relationship_type: row.get(5)?,
        file_path: row.get(6)?,
        line: row.get(7)?,
        metadata: row.get(8)?,
    })
}

pub(super) fn file_row(row: &Row<'_>) -> rusqlite::Result<FileRow> {
    Ok(FileRow {
        path: row.get(0)?,
        hash: row.get(1)?,
        last_indexed: row.get(2)?,
        pou_count: row.get(3)?,
        var_count: row.get(4)?,
        index_version: row.get(5)?,
    })
}

pub(super) fn diagnostic_row(row: &Row<'_>) -> rusqlite::Result<DiagnosticRow> {
    Ok(DiagnosticRow {
        id: row.get(0)?,
        file_path: row.get(1)?,
        line: row.get(2)?,
        column: row.get(3)?,
        severity: row.get(4)?,
        code: row.get(5)?,
        message: row.get(6)?,
        source: row.get(7)?,
        created_at: row.get(8)?,
    })
}

pub(super) fn collect<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    control: &JobControl,
    mapper: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> StoreResult<Vec<T>> {
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map(params, mapper)?;
    let mut result = Vec::new();
    for row in rows {
        if result.len() % 128 == 0 {
            control.check()?;
        }
        result.push(row?);
    }
    Ok(result)
}

pub(super) fn file(state: &mut DbState, path: String) -> StoreResult<Option<FileRow>> {
    Ok(state
        .connection
        .prepare_cached(&format!(
            "SELECT {FILE_COLUMNS} FROM st_files WHERE path=?1"
        ))?
        .query_row([path], file_row)
        .optional()?)
}

pub(super) fn get_meta(state: &mut DbState, key: String) -> StoreResult<Option<String>> {
    Ok(state
        .connection
        .prepare_cached("SELECT value FROM st_meta WHERE key=?1")?
        .query_row([key], |row| row.get(0))
        .optional()?)
}

pub(super) fn revision(connection: &Connection) -> StoreResult<u64> {
    let value: Option<String> = connection
        .query_row(
            "SELECT value FROM st_meta WHERE key='graph_revision'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    value.map_or(Ok(0), |value| {
        value
            .parse::<u64>()
            .map_err(|_| StoreError::InvalidInput("Invalid graph revision in database".to_owned()))
    })
}

pub(super) fn snapshot(state: &mut DbState, control: &JobControl) -> StoreResult<GraphSnapshot> {
    let transaction = state.connection.transaction()?;
    let revision = revision(&transaction)?;
    let files = collect(
        &transaction,
        &format!("SELECT {FILE_COLUMNS} FROM st_files ORDER BY path"),
        [],
        control,
        file_row,
    )?;
    let pous = collect(
        &transaction,
        &format!("SELECT {POU_COLUMNS} FROM st_pous ORDER BY file_path,start_line,id"),
        [],
        control,
        pou_row,
    )?;
    let types = collect(
        &transaction,
        &format!("SELECT {TYPE_COLUMNS} FROM st_types ORDER BY file_path,start_line,id"),
        [],
        control,
        type_row,
    )?;
    let variables = collect(
        &transaction,
        &format!("SELECT {VARIABLE_COLUMNS} FROM st_variables ORDER BY pou_id,start_line,id"),
        [],
        control,
        variable_row,
    )?;
    let variable_lists = collect(
        &transaction,
        &format!("SELECT {LIST_COLUMNS} FROM st_variable_lists ORDER BY file_path,start_line,id"),
        [],
        control,
        list_row,
    )?;
    let fields = collect(
        &transaction,
        &format!("SELECT {FIELD_COLUMNS} FROM st_fields ORDER BY file_path,start_line,id"),
        [],
        control,
        field_row,
    )?;
    let relationships = collect(
        &transaction,
        &format!("SELECT {REL_COLUMNS} FROM st_relationships ORDER BY from_id,type,id"),
        [],
        control,
        relationship_row,
    )?;
    let symbolic_references = collect(
        &transaction,
        &format!("SELECT {REF_COLUMNS} FROM st_symbolic_references ORDER BY file_path,id"),
        [],
        control,
        reference_row,
    )?;
    let diagnostics = collect(
        &transaction,
        &format!(
            "SELECT {DIAGNOSTIC_COLUMNS} FROM st_diagnostics ORDER BY file_path,line,column,id"
        ),
        [],
        control,
        diagnostic_row,
    )?;
    let metadata: BTreeMap<String, String> = collect(
        &transaction,
        "SELECT key,value FROM st_meta ORDER BY key",
        [],
        control,
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?
    .into_iter()
    .collect();
    control.check()?;
    transaction.commit()?;
    Ok(GraphSnapshot {
        revision,
        files,
        pous,
        variables,
        variable_lists,
        types,
        fields,
        relationships,
        symbolic_references,
        diagnostics,
        metadata,
    })
}
