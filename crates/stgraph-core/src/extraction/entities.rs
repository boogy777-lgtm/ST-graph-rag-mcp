use crate::facts::{EntityKind, Symbol};
use crate::source::Utf16Position;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractedEntity {
    pub id: String,
    pub name: String,
    pub kind: EntityKind,
    pub file_path: String,
    pub line: u32,
    pub column: u32,
    pub signature: Option<String>,
    pub parent: Option<String>,
    pub symbol_kind: u32,
}

pub fn clean_symbol_name(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name)
}

pub fn symbols_to_entities(symbols: &[Symbol], file_path: &str) -> Vec<ExtractedEntity> {
    let mut entities = Vec::new();
    for symbol in symbols {
        let name = clean_symbol_name(&symbol.name);
        let Some(kind) = entity_kind(symbol.kind, name) else {
            continue;
        };
        entities.push(entity(
            symbol,
            format!("{file_path}:{name}"),
            name,
            kind,
            file_path,
            symbol.container_name.clone(),
        ));
        for child in &symbol.children {
            let child_name = clean_symbol_name(&child.name);
            let Some(child_kind) = entity_kind(child.kind, child_name) else {
                continue;
            };
            entities.push(entity(
                child,
                format!("{file_path}:{name}.{child_name}"),
                child_name,
                child_kind,
                file_path,
                Some(name.to_owned()),
            ));
        }
    }
    entities
}

fn entity(
    symbol: &Symbol,
    id: String,
    name: &str,
    kind: EntityKind,
    file_path: &str,
    parent: Option<String>,
) -> ExtractedEntity {
    let position = symbol
        .location_range
        .or(symbol.selection_range)
        .or(symbol.range)
        .map_or(
            Utf16Position {
                line: 0,
                character: 0,
            },
            |range| range.start,
        );
    ExtractedEntity {
        id,
        name: name.to_owned(),
        kind,
        file_path: file_path.to_owned(),
        line: position.line.saturating_add(1),
        column: position.character.saturating_add(1),
        signature: symbol.detail.clone(),
        parent,
        symbol_kind: symbol.kind,
    }
}

fn entity_kind(kind: u32, name: &str) -> Option<EntityKind> {
    Some(match kind {
        2 => EntityKind::Program,
        5 => EntityKind::FunctionBlock,
        6 => EntityKind::Method,
        7 => EntityKind::Property,
        8 | 13 => EntityKind::Variable,
        10 => EntityKind::Enum,
        11 => EntityKind::Interface,
        12 => EntityKind::Function,
        22 => EntityKind::EnumMember,
        23 => EntityKind::Type,
        _ => return infer_kind(name),
    })
}

fn infer_kind(name: &str) -> Option<EntityKind> {
    if name.starts_with("FB_") {
        Some(EntityKind::FunctionBlock)
    } else if name.starts_with("PRG_") {
        Some(EntityKind::Program)
    } else if name.starts_with("FC_") {
        Some(EntityKind::Function)
    } else if name.starts_with("E_") {
        Some(EntityKind::Enum)
    } else if name.ends_with("_STRUCT") {
        Some(EntityKind::Type)
    } else {
        [
            ("FUNCTION_BLOCK", EntityKind::FunctionBlock),
            ("PROGRAM", EntityKind::Program),
            ("FUNCTION", EntityKind::Function),
            ("ENUM", EntityKind::Enum),
            ("STRUCT", EntityKind::Type),
        ]
        .into_iter()
        .find_map(|(hint, kind)| name.contains(hint).then_some(kind))
    }
}
