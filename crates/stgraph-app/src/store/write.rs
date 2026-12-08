use std::collections::{BTreeMap, BTreeSet, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stgraph_core::resolution::{
    DefinitionCandidate, DefinitionKind, qualified_definition_name, reference_leaf_name,
};

use super::read::{REF_COLUMNS, collect, count, reference_row};
use super::{
    DbState, FilePublication, JobControl, PublishCounts, RelationshipRow, RemovalCounts,
    StoreError, StoreResult,
};

fn transaction<T>(
    state: &mut DbState,
    control: &JobControl,
    operation: impl FnOnce(&Transaction<'_>) -> StoreResult<T>,
) -> StoreResult<T> {
    let mut transaction = state.connection.transaction()?;
    let result = operation(&transaction).and_then(|value| control.check().map(|()| value));
    match result {
        Ok(value) => {
            transaction.commit()?;
            Ok(value)
        }
        Err(error) => {
            transaction.set_drop_behavior(rusqlite::DropBehavior::Ignore);
            drop(transaction);
            let hook_result = state.connection.progress_handler(0, None::<fn() -> bool>);
            let rollback_result = state.connection.execute_batch("ROLLBACK");
            rollback_result?;
            hook_result?;
            Err(error)
        }
    }
}

pub(super) fn bump_revision(connection: &Connection) -> StoreResult<u64> {
    let revision = super::read::revision(connection)?
        .checked_add(1)
        .ok_or_else(|| StoreError::InvalidInput("Graph revision exhausted".to_owned()))?;
    connection.execute(
        "INSERT INTO st_meta(key,value) VALUES ('graph_revision',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [revision.to_string()],
    )?;
    Ok(revision)
}

pub(super) fn set_meta(
    state: &mut DbState,
    key: String,
    value: String,
    control: &JobControl,
) -> StoreResult<()> {
    if key == "graph_revision" {
        return Err(StoreError::InvalidInput(
            "graph_revision is maintained by storage".to_owned(),
        ));
    }
    transaction(state, control, |transaction| {
        transaction.execute("INSERT INTO st_meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,value])?;
        Ok(())
    })
}

pub(super) fn mark_file_dirty(
    state: &mut DbState,
    path: String,
    control: &JobControl,
) -> StoreResult<()> {
    transaction(state, control, |transaction| {
        if transaction.execute(
            "UPDATE st_files SET index_version=0 WHERE path=?1 AND index_version<>0",
            [path],
        )? != 0
        {
            bump_revision(transaction)?;
        }
        Ok(())
    })
}

pub(super) fn configure_analyzer(
    state: &mut DbState,
    path: String,
    control: &JobControl,
) -> StoreResult<()> {
    transaction(state, control, |transaction| {
        let previous: Option<String> = transaction
            .query_row("SELECT value FROM st_meta WHERE key='lspPath'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if previous.as_deref() == Some(&path) {
            return Ok(());
        }
        if transaction.execute(
            "UPDATE st_files SET index_version=0 WHERE index_version<>0",
            [],
        )? != 0
        {
            bump_revision(transaction)?;
        }
        transaction.execute(
            "INSERT INTO st_meta(key,value) VALUES ('lspPath',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [path],
        )?;
        Ok(())
    })
}

fn validate_rows<'a>(
    path: &str,
    rows: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> StoreResult<()> {
    let mut ids = HashSet::new();
    for (id, owner) in rows {
        if owner != path {
            return Err(StoreError::InvalidInput(format!(
                "Entity belongs to another file: {id}"
            )));
        }
        if !ids.insert(id) {
            return Err(StoreError::InvalidInput(format!(
                "Duplicate entity ID: {id}"
            )));
        }
    }
    Ok(())
}

fn validate_publication(publication: &FilePublication) -> StoreResult<()> {
    let path = &publication.file.path;
    validate_rows(
        path,
        publication
            .pous
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .types
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .variable_lists
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .fields
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .relationships
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .symbolic_references
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    validate_rows(
        path,
        publication
            .diagnostics
            .iter()
            .map(|row| (row.id.as_str(), row.file_path.as_str())),
    )?;
    let direct: HashSet<_> = publication
        .relationships
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    for reference in &publication.symbolic_references {
        if direct.contains(reference.id.as_str()) {
            return Err(StoreError::InvalidInput(format!(
                "Relationship and symbolic reference share an ID: {}",
                reference.id
            )));
        }
    }
    Ok(())
}

fn identities(
    connection: &Connection,
    table: &str,
    path: &str,
    control: &JobControl,
) -> StoreResult<BTreeMap<String, String>> {
    Ok(collect(
        connection,
        &format!("SELECT id,name FROM {table} WHERE file_path=?1"),
        [path],
        control,
        |row| Ok((row.get(0)?, row.get::<_, String>(1)?.to_ascii_lowercase())),
    )?
    .into_iter()
    .collect())
}

fn changed_names<'a>(
    old: &BTreeMap<String, String>,
    next: impl Iterator<Item = (&'a str, &'a str)>,
    file_path: &str,
    kind: DefinitionKind,
    changed: &mut BTreeSet<String>,
) {
    let mut previous = old.clone();
    for (id, name) in next {
        let name = name.to_ascii_lowercase();
        let old_name = previous.remove(id);
        if old_name.as_ref() != Some(&name) {
            add_lookup_names(changed, id, &name, file_path, kind);
            if let Some(old_name) = old_name {
                add_lookup_names(changed, id, &old_name, file_path, kind);
            }
        }
    }
    for (id, name) in previous {
        add_lookup_names(changed, &id, &name, file_path, kind);
    }
}

fn add_lookup_names(
    names: &mut BTreeSet<String>,
    id: &str,
    name: &str,
    file_path: &str,
    kind: DefinitionKind,
) {
    names.insert(name.to_ascii_lowercase());
    names.insert(qualified_definition_name(id, name, file_path, kind).to_ascii_lowercase());
}

fn exists(connection: &Connection, table: &str, id: &str) -> StoreResult<bool> {
    Ok(connection
        .prepare_cached(&format!("SELECT 1 FROM {table} WHERE id=?1"))?
        .query_row([id], |_| Ok(()))
        .optional()?
        .is_some())
}

fn entity_exists(connection: &Connection, id: &str) -> StoreResult<bool> {
    Ok(exists(connection, "st_pous", id)? || exists(connection, "st_types", id)?)
}

fn owner(connection: &Connection, table: &str, id: &str) -> StoreResult<Option<String>> {
    Ok(connection
        .prepare_cached(&format!("SELECT file_path FROM {table} WHERE id=?1"))?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

pub(super) fn publish_file(
    state: &mut DbState,
    publication: FilePublication,
    control: &JobControl,
) -> StoreResult<PublishCounts> {
    validate_publication(&publication)?;
    transaction(state, control, |transaction| {
        let path = &publication.file.path;
        let old_pous = identities(transaction, "st_pous", path, control)?;
        let old_types = identities(transaction, "st_types", path, control)?;
        let mut changed = BTreeSet::new();
        changed_names(
            &old_pous,
            publication
                .pous
                .iter()
                .map(|row| (row.id.as_str(), row.name.as_str())),
            path,
            DefinitionKind::Pou,
            &mut changed,
        );
        changed_names(
            &old_types,
            publication
                .types
                .iter()
                .map(|row| (row.id.as_str(), row.name.as_str())),
            path,
            DefinitionKind::Type,
            &mut changed,
        );
        clear_file_dependents(transaction, path, control)?;
        let pou_ids: HashSet<_> = publication.pous.iter().map(|row| row.id.as_str()).collect();
        let type_ids: HashSet<_> = publication
            .types
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        for id in old_pous.keys().filter(|id| !pou_ids.contains(id.as_str())) {
            control.check()?;
            transaction.execute("DELETE FROM st_pous WHERE id=?1", [id])?;
        }
        for id in old_types
            .keys()
            .filter(|id| !type_ids.contains(id.as_str()))
        {
            control.check()?;
            transaction.execute("DELETE FROM st_types WHERE id=?1", [id])?;
        }
        for row in &publication.pous {
            control.check()?;
            let changed = transaction.prepare_cached(
                "INSERT INTO st_pous(id,name,pou_type,file_path,start_line,end_line,namespace,extends,implements,signature,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name,pou_type=excluded.pou_type,start_line=excluded.start_line,
                 end_line=excluded.end_line,namespace=excluded.namespace,extends=excluded.extends,implements=excluded.implements,
                 signature=excluded.signature,updated_at=excluded.updated_at WHERE st_pous.file_path=excluded.file_path")?
                .execute(params![row.id,row.name,row.pou_type,row.file_path,row.start_line,row.end_line,row.namespace,row.extends,row.implements,row.signature,row.created_at,row.updated_at])?;
            if changed == 0 {
                return Err(StoreError::InvalidInput(format!(
                    "POU ID belongs to another file: {}",
                    row.id
                )));
            }
        }
        for row in &publication.types {
            control.check()?;
            let changed = transaction.prepare_cached(
                "INSERT INTO st_types(id,name,type_kind,file_path,start_line,end_line,definition,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name,type_kind=excluded.type_kind,start_line=excluded.start_line,
                 end_line=excluded.end_line,definition=excluded.definition WHERE st_types.file_path=excluded.file_path")?
                .execute(params![row.id,row.name,row.type_kind,row.file_path,row.start_line,row.end_line,row.definition,row.created_at])?;
            if changed == 0 {
                return Err(StoreError::InvalidInput(format!(
                    "Type ID belongs to another file: {}",
                    row.id
                )));
            }
        }
        for row in &publication.variable_lists {
            control.check()?;
            transaction.prepare_cached("INSERT INTO st_variable_lists(id,file_path,name,direction,start_line,end_line) VALUES(?1,?2,?3,?4,?5,?6)")?
                .execute(params![row.id,row.file_path,row.name,row.direction,row.start_line,row.end_line])?;
        }
        let mut counts = PublishCounts::default();
        for row in &publication.variables {
            control.check()?;
            if !pou_ids.contains(row.pou_id.as_str())
                && !exists(transaction, "st_pous", &row.pou_id)?
            {
                counts.skipped_vars += 1;
                continue;
            }
            transaction.prepare_cached("INSERT INTO st_variables(id,pou_id,name,direction,var_type,default_value,start_line,end_line) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?
                .execute(params![row.id,row.pou_id,row.name,row.direction,row.var_type,row.default_value,row.start_line,row.end_line])?;
        }
        for row in &publication.fields {
            control.check()?;
            if !type_ids.contains(row.parent_type_id.as_str())
                && !exists(transaction, "st_types", &row.parent_type_id)?
            {
                counts.skipped_fields += 1;
                continue;
            }
            transaction.prepare_cached("INSERT INTO st_fields(id,parent_type_id,name,field_type,default_value,start_line,end_line,file_path) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?
                .execute(params![row.id,row.parent_type_id,row.name,row.field_type,row.default_value,row.start_line,row.end_line,row.file_path])?;
        }
        for row in &publication.relationships {
            control.check()?;
            if owner(transaction, "st_symbolic_references", &row.id)?.is_some() {
                return Err(StoreError::InvalidInput(format!(
                    "Relationship ID belongs to another symbolic reference: {}",
                    row.id
                )));
            }
            if !entity_exists(transaction, &row.from_id)?
                || !entity_exists(transaction, &row.to_id)?
            {
                counts.skipped_rels += 1;
                continue;
            }
            transaction.prepare_cached("INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line,metadata) VALUES(?1,?2,?3,?4,?5,?6,?7)")?
                .execute(params![row.id,row.from_id,row.to_id,row.relationship_type,row.file_path,row.line,row.metadata])?;
        }
        for row in &publication.symbolic_references {
            control.check()?;
            if owner(transaction, "st_relationships", &row.id)?
                .is_some_and(|existing| existing != *path)
            {
                return Err(StoreError::InvalidInput(format!(
                    "Symbolic reference ID belongs to another file: {}",
                    row.id
                )));
            }
            if !pou_ids.contains(row.from_id.as_str())
                && !type_ids.contains(row.from_id.as_str())
                && entity_exists(transaction, &row.from_id)?
            {
                return Err(StoreError::InvalidInput(format!(
                    "Symbolic reference source belongs to another file: {}",
                    row.from_id
                )));
            }
            if !entity_exists(transaction, &row.from_id)? {
                counts.skipped_rels += 1;
                continue;
            }
            let target_file = row
                .target_file
                .as_deref()
                .filter(|path| !path.is_empty())
                .map(reference_file_key);
            transaction.prepare_cached("INSERT INTO st_symbolic_references(id,from_id,target_name,target_kind,target_file,type,file_path,line,metadata) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?
                .execute(params![row.id,row.from_id,row.target_name,row.target_kind,target_file,row.relationship_type,row.file_path,row.line,row.metadata])?;
        }
        if counts.skipped_vars > 0 || counts.skipped_rels > 0 || counts.skipped_fields > 0 {
            return Err(StoreError::InvalidInput(format!(
                "Invalid file snapshot: {} variables, {} relationships, {} fields rejected",
                counts.skipped_vars, counts.skipped_rels, counts.skipped_fields
            )));
        }
        resolve_references(transaction, path, &changed, control)?;
        transaction.execute("DELETE FROM st_diagnostics WHERE file_path=?1", [path])?;
        for row in &publication.diagnostics {
            control.check()?;
            transaction.prepare_cached("INSERT INTO st_diagnostics(id,file_path,line,column,severity,code,message,source,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?
                .execute(params![row.id,row.file_path,row.line,row.column,row.severity,row.code,row.message,row.source,row.created_at])?;
        }
        transaction.execute(
            "INSERT INTO st_files(path,hash,last_indexed,pou_count,var_count,index_version) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(path) DO UPDATE SET hash=excluded.hash,last_indexed=excluded.last_indexed,pou_count=excluded.pou_count,var_count=excluded.var_count,index_version=excluded.index_version",
            params![path,publication.file.hash,publication.file.last_indexed,publication.pous.len() as i64,
                (publication.variables.len()-counts.skipped_vars) as i64,publication.file.index_version],
        )?;
        counts.revision = bump_revision(transaction)?;
        counts.entity_count =
            (publication.pous.len() + publication.types.len() + publication.variables.len()) as u64;
        counts.edge_count = transaction.query_row(
            "SELECT COUNT(*) FROM st_relationships WHERE file_path=?1",
            [path],
            |row| count(row, 0),
        )?;
        Ok(counts)
    })
}

fn clear_file_dependents(
    connection: &Connection,
    path: &str,
    control: &JobControl,
) -> StoreResult<()> {
    for sql in [
        "DELETE FROM st_relationships WHERE file_path=?1",
        "DELETE FROM st_symbolic_references WHERE file_path=?1",
        "DELETE FROM st_variables WHERE pou_id IN (SELECT id FROM st_pous WHERE file_path=?1)",
        "DELETE FROM st_variable_lists WHERE file_path=?1",
        "DELETE FROM st_fields WHERE file_path=?1",
    ] {
        control.check()?;
        connection.execute(sql, [path])?;
    }
    Ok(())
}

pub(super) fn remove_files(
    state: &mut DbState,
    paths: Vec<String>,
    control: &JobControl,
) -> StoreResult<RemovalCounts> {
    transaction(state, control, |transaction| {
        let mut counts = RemovalCounts::default();
        let mut seen = HashSet::new();
        for path in &paths {
            control.check()?;
            if !seen.insert(path) {
                continue;
            }
            let old_pous = identities(transaction, "st_pous", path, control)?;
            let old_types = identities(transaction, "st_types", path, control)?;
            let mut changed = BTreeSet::new();
            for (definitions, kind) in [
                (&old_pous, DefinitionKind::Pou),
                (&old_types, DefinitionKind::Type),
            ] {
                for (id, name) in definitions {
                    add_lookup_names(&mut changed, id, name, path, kind);
                }
            }
            let deleted_key = reference_file_key(path);
            transaction.execute(
                "UPDATE st_files SET index_version=0 WHERE path IN (SELECT file_path FROM st_symbolic_references WHERE target_file=?1 AND file_path<>?2)",
                params![deleted_key,path],
            )?;
            let variables: u64 = transaction.query_row("SELECT COUNT(*) FROM st_variables WHERE pou_id IN (SELECT id FROM st_pous WHERE file_path=?1)", [path], |row| count(row, 0))?;
            let relationships: u64 = transaction.query_row(
                "SELECT COUNT(*) FROM st_relationships WHERE file_path=?1 OR from_id IN (SELECT id FROM st_pous WHERE file_path=?1)
                 OR to_id IN (SELECT id FROM st_pous WHERE file_path=?1) OR from_id IN (SELECT id FROM st_types WHERE file_path=?1)
                 OR to_id IN (SELECT id FROM st_types WHERE file_path=?1)", [path], |row| count(row, 0))?;
            let had_file = transaction
                .query_row("SELECT 1 FROM st_files WHERE path=?1", [path], |_| Ok(()))
                .optional()?
                .is_some();
            clear_file_dependents(transaction, path, control)?;
            for sql in [
                "DELETE FROM st_pous WHERE file_path=?1",
                "DELETE FROM st_types WHERE file_path=?1",
                "DELETE FROM st_diagnostics WHERE file_path=?1",
                "DELETE FROM st_files WHERE path=?1",
            ] {
                control.check()?;
                transaction.execute(sql, [path])?;
            }
            resolve_references(transaction, path, &changed, control)?;
            counts.removed_entities += old_pous.len() as u64 + old_types.len() as u64 + variables;
            counts.removed_relationships += relationships;
            if had_file {
                counts.removed_files.push(path.clone());
            }
        }
        if !paths.is_empty() {
            bump_revision(transaction)?;
        }
        Ok(counts)
    })
}

fn resolve_references(
    connection: &Connection,
    file_path: &str,
    changed_names: &BTreeSet<String>,
    control: &JobControl,
) -> StoreResult<()> {
    let mut affected = collect(
        connection,
        &format!(
            "SELECT {REF_COLUMNS} FROM st_symbolic_references WHERE file_path=?1 ORDER BY rowid"
        ),
        [file_path],
        control,
        reference_row,
    )?;
    let mut seen: HashSet<_> = affected
        .iter()
        .map(|reference| reference.id.clone())
        .collect();
    for name in changed_names {
        control.check()?;
        for reference in collect(
            connection,
            &format!(
                "SELECT {REF_COLUMNS} FROM st_symbolic_references WHERE target_name=?1 COLLATE NOCASE ORDER BY rowid"
            ),
            [name],
            control,
            reference_row,
        )? {
            if seen.insert(reference.id.clone()) {
                affected.push(reference);
            }
        }
    }
    let mut candidates = BTreeMap::<String, Vec<DefinitionCandidate>>::new();
    for reference in &affected {
        control.check()?;
        if !entity_exists(connection, &reference.from_id)? {
            connection.execute("DELETE FROM st_relationships WHERE id=?1", [&reference.id])?;
            connection.execute(
                "DELETE FROM st_symbolic_references WHERE id=?1",
                [&reference.id],
            )?;
            continue;
        }
        let leaf_name = reference_leaf_name(&reference.target_name);
        let key = reference.target_name.to_ascii_lowercase();
        if !candidates.contains_key(&key) {
            let definitions = collect(
                connection,
                "SELECT id,name,file_path,1 FROM st_pous WHERE name COLLATE NOCASE IN (?1,?2) UNION ALL SELECT id,name,file_path,0 FROM st_types WHERE name COLLATE NOCASE IN (?1,?2)",
                [leaf_name, reference.target_name.as_str()],
                control,
                |row| {
                    Ok(DefinitionCandidate {
                        id: row.get::<_, String>(0)?.into(),
                        name: row.get(1)?,
                        file_path: row.get(2)?,
                        kind: if row.get::<_, bool>(3)? {
                            DefinitionKind::Pou
                        } else {
                            DefinitionKind::Type
                        },
                    })
                },
            )?;
            candidates.insert(key.clone(), definitions);
        }
        let definitions = &candidates[&key];
        let mut eligible: Vec<_> = definitions
            .iter()
            .filter(|candidate| candidate.matches_name(&reference.target_name))
            .filter(|candidate| match reference.target_kind.as_str() {
                "pou" => candidate.kind == DefinitionKind::Pou,
                "type" => candidate.kind == DefinitionKind::Type,
                _ => true,
            })
            .collect();
        if let Some(target_file) = &reference.target_file {
            eligible.retain(|candidate| reference_file_key(&candidate.file_path) == *target_file);
        } else {
            let source_key = reference_file_key(&reference.file_path);
            if eligible
                .iter()
                .any(|candidate| reference_file_key(&candidate.file_path) == source_key)
            {
                eligible.retain(|candidate| reference_file_key(&candidate.file_path) == source_key);
            }
        }
        if reference.target_kind == "any"
            && eligible
                .iter()
                .any(|candidate| candidate.kind == DefinitionKind::Pou)
        {
            eligible.retain(|candidate| candidate.kind == DefinitionKind::Pou);
        }
        if eligible.len() != 1 {
            connection.execute("DELETE FROM st_relationships WHERE id=?1", [&reference.id])?;
            continue;
        }
        let relationship = RelationshipRow {
            id: reference.id.clone(),
            from_id: reference.from_id.clone(),
            to_id: eligible[0].id.0.clone(),
            relationship_type: reference.relationship_type.clone(),
            file_path: reference.file_path.clone(),
            line: reference.line,
            metadata: reference.metadata.clone(),
        };
        let changed = connection.prepare_cached(
            "INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line,metadata) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET from_id=excluded.from_id,to_id=excluded.to_id,type=excluded.type,line=excluded.line,metadata=excluded.metadata WHERE st_relationships.file_path=excluded.file_path")?
            .execute(params![relationship.id,relationship.from_id,relationship.to_id,relationship.relationship_type,relationship.file_path,relationship.line,relationship.metadata])?;
        if changed == 0 {
            return Err(StoreError::InvalidInput(format!(
                "Relationship ID belongs to another file: {}",
                relationship.id
            )));
        }
    }
    Ok(())
}

pub(super) fn reference_file_key(path: &str) -> String {
    let path = if cfg!(windows) {
        path.replace('\\', "/").to_lowercase()
    } else {
        path.to_owned()
    };
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/');
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            _ => parts.push(part),
        }
    }
    let mut result = format!("{}{}", if absolute { "/" } else { "" }, parts.join("/"));
    if result.is_empty() {
        result.push('.');
    }
    if trailing && !result.ends_with('/') {
        result.push('/');
    }
    if cfg!(windows) {
        result.replace('/', "\\")
    } else {
        result
    }
}
