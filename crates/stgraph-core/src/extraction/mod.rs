mod calls;
mod declarations;
mod entities;
mod lexical;
mod standard_functions;

use std::collections::BTreeMap;

use crate::facts::{
    EntityId, EntityKind, FileFacts, PouDefinition, RelationKind, Relationship, Symbol,
    SymbolicReference, TargetKind, TypeDefinition, VariableDeclaration,
};
use crate::source::SourceSnapshot;

pub use calls::{
    CallCandidate, collect_call_references, extract_call_candidates, is_standard_call_name,
};
pub use declarations::{
    Inheritance, ParsedVariable, VariableGroup, extract_extends_implements, extract_pou_end_lines,
    extract_variables_with_directions, named_type,
};
pub use entities::{ExtractedEntity, clean_symbol_name, symbols_to_entities};
pub use lexical::{
    MaskedSource, extract_comments, mask_non_code, strip_comments, transform_source,
};

pub fn extract_file(file_path: String, source: SourceSnapshot, symbols: &[Symbol]) -> FileFacts {
    let masked = mask_non_code(source.text());
    let entities = entities::scoped_symbols_to_entities(symbols, &file_path, &masked);
    let variables = declarations::variable_scopes_from_masked(&masked);
    let inheritance = declarations::inheritance_from_masked(&masked);
    let end_lines = declarations::end_lines_by_declaration_from_masked(&masked);
    let inheritance_by_name: BTreeMap<_, _> = inheritance
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    let end_line_by_name: BTreeMap<_, _> = end_lines
        .iter()
        .map(|end| ((end.name.as_str(), end.declaration_line), end.end_line))
        .collect();
    let mut facts = FileFacts {
        file_path,
        source,
        pous: Vec::new(),
        variables: Vec::new(),
        types: Vec::new(),
        variable_lists: Vec::new(),
        fields: Vec::new(),
        relationships: Vec::new(),
        references: Vec::new(),
    };
    let mut entity_ids = BTreeMap::new();
    let mut pou_positions = BTreeMap::new();
    let mut reference_positions = BTreeMap::new();
    for entity in &entities {
        if entity.kind == EntityKind::Variable {
            continue;
        }
        let id = if matches!(entity.kind, EntityKind::Type | EntityKind::Enum) {
            let id = EntityId(format!("st:type:{}", entity.id));
            facts.types.push(TypeDefinition {
                id: id.clone(),
                name: entity.name.clone(),
                type_kind: entity.kind,
                file_path: facts.file_path.clone(),
                start_line: entity.line,
                end_line: None,
                definition: None,
            });
            id
        } else {
            let id = EntityId(format!("st:{}", entity.id));
            let inherited = inheritance_by_name.get(entity.name.as_str());
            pou_positions
                .entry(entity.name.to_uppercase())
                .or_insert_with(Vec::new)
                .push(facts.pous.len());
            facts.pous.push(PouDefinition {
                id: id.clone(),
                name: entity.name.clone(),
                pou_type: entity.kind,
                file_path: facts.file_path.clone(),
                start_line: entity.line,
                end_line: end_line_by_name
                    .get(&(entity.name.as_str(), entity.line))
                    .copied(),
                namespace: entity.parent.clone(),
                extends: inherited.and_then(|value| value.extends.clone()),
                implements: inherited.map_or_else(Vec::new, |value| value.implements.clone()),
                signature: entity.signature.clone(),
            });
            id
        };
        entity_ids.insert(entity.id.as_str(), id);
    }
    for scope in variables {
        let Some(positions) = pou_positions.get(&scope.name.to_uppercase()) else {
            continue;
        };
        let Some(index) = positions
            .iter()
            .find(|index| facts.pous[**index].start_line == scope.declaration_line)
            .or_else(|| (positions.len() == 1).then_some(&positions[0]))
        else {
            continue;
        };
        let pou = &facts.pous[*index];
        for group in scope.groups {
            for variable in group.variables {
                let target_name = named_type(&variable.var_type);
                facts.variables.push(VariableDeclaration {
                    id: EntityId(format!("st:var:{}:{}", pou.id, variable.name)),
                    pou_id: pou.id.clone(),
                    name: variable.name,
                    direction: group.direction,
                    var_type: variable.var_type,
                    default_value: None,
                    start_line: Some(variable.line),
                    end_line: None,
                });
                if let Some(target_name) = target_name {
                    let id = EntityId(format!(
                        "st:rel:uses-type:{}:{}",
                        pou.id,
                        target_name.to_uppercase()
                    ));
                    if reference_positions.contains_key(&id) {
                        continue;
                    }
                    reference_positions.insert(id.clone(), facts.references.len());
                    facts.references.push(SymbolicReference {
                        id,
                        from_id: pou.id.clone(),
                        target_name,
                        target_kind: TargetKind::Any,
                        target_file: None,
                        relation_type: RelationKind::UsesType,
                        file_path: facts.file_path.clone(),
                        line: Some(variable.line),
                        context: None,
                    });
                }
            }
        }
    }
    let mut structural_positions = BTreeMap::new();
    for entity in &entities {
        let Some(parent) = entity.parent.as_ref().filter(|parent| !parent.is_empty()) else {
            continue;
        };
        if entity.kind == EntityKind::Variable {
            continue;
        }
        let parent_id = format!("{}:{parent}", facts.file_path);
        let (Some(from), Some(to)) = (
            entity_ids.get(parent_id.as_str()),
            entity_ids.get(entity.id.as_str()),
        ) else {
            continue;
        };
        let id = EntityId(format!("st:rel:{parent_id}->{}", entity.id));
        let relationship = Relationship {
            id: id.clone(),
            from_id: from.clone(),
            to_id: to.clone(),
            relation_type: RelationKind::Contains,
            file_path: facts.file_path.clone(),
            line: None,
            context: None,
        };
        if let Some(index) = structural_positions.get(&id) {
            facts.relationships[*index] = relationship;
        } else {
            structural_positions.insert(id, facts.relationships.len());
            facts.relationships.push(relationship);
        }
    }
    for (name, inherited) in inheritance {
        let Some(positions) = pou_positions.get(&name.to_uppercase()) else {
            continue;
        };
        let [index] = positions.as_slice() else {
            continue;
        };
        let pou = &facts.pous[*index];
        for (target_name, relation_type) in inherited
            .extends
            .into_iter()
            .map(|name| (name, RelationKind::Extends))
            .chain(
                inherited
                    .implements
                    .into_iter()
                    .map(|name| (name, RelationKind::Implements)),
            )
        {
            let id = EntityId(format!(
                "st:rel:{}:{}:{}:{target_name}",
                relation_type.as_str().to_lowercase(),
                facts.file_path,
                pou.name
            ));
            let reference = SymbolicReference {
                id: id.clone(),
                from_id: pou.id.clone(),
                target_name,
                target_kind: TargetKind::Any,
                target_file: None,
                relation_type,
                file_path: facts.file_path.clone(),
                line: None,
                context: None,
            };
            if let Some(index) = reference_positions.get(&id) {
                facts.references[*index] = reference;
            } else {
                reference_positions.insert(id, facts.references.len());
                facts.references.push(reference);
            }
        }
    }
    facts
}
