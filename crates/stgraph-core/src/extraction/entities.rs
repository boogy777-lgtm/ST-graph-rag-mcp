use crate::facts::{EntityKind, Symbol};
use crate::source::Utf16Position;

use super::lexical::{identifier_len, keyword_whitespace, source_line, trim_js};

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
    collect_entities(symbols, file_path, &[])
}

pub(super) fn scoped_symbols_to_entities(
    symbols: &[Symbol],
    file_path: &str,
    masked: &str,
) -> Vec<ExtractedEntity> {
    let scopes = if symbols.iter().any(|symbol| {
        matches!(
            entity_kind(symbol.kind, clean_symbol_name(&symbol.name)),
            Some(EntityKind::Type | EntityKind::Enum)
        )
    }) {
        recovered_type_scopes(masked)
    } else {
        Vec::new()
    };
    collect_entities(symbols, file_path, &scopes)
}

fn collect_entities(
    symbols: &[Symbol],
    file_path: &str,
    scopes: &[(u32, u32, &str)],
) -> Vec<ExtractedEntity> {
    let mut entities = Vec::new();
    let mut pending = symbols
        .iter()
        .rev()
        .map(|symbol| (symbol, None::<String>))
        .collect::<Vec<_>>();
    while let Some((symbol, owner)) = pending.pop() {
        let name = clean_symbol_name(&symbol.name);
        let Some(kind) = entity_kind(symbol.kind, name) else {
            continue;
        };
        let parent = owner
            .or_else(|| {
                symbol
                    .container_name
                    .as_deref()
                    .map(clean_symbol_name)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| {
                if !matches!(kind, EntityKind::Type | EntityKind::Enum) {
                    return None;
                }
                let line = symbol_position(symbol).line.saturating_add(1);
                let index = scopes.partition_point(|(start, _, _)| *start < line);
                index
                    .checked_sub(1)
                    .and_then(|index| scopes.get(index))
                    .filter(|(_, end, _)| line <= *end)
                    .map(|(_, _, owner)| (*owner).to_owned())
            });
        let qualified = parent
            .as_ref()
            .map_or_else(|| name.to_owned(), |parent| format!("{parent}.{name}"));
        entities.push(entity(
            symbol,
            format!("{file_path}:{qualified}"),
            name,
            kind,
            file_path,
            parent,
        ));
        if kind == EntityKind::Variable {
            continue;
        }
        pending.extend(
            symbol
                .children
                .iter()
                .rev()
                .map(|child| (child, Some(qualified.clone()))),
        );
    }
    entities
}

fn recovered_type_scopes(masked: &str) -> Vec<(u32, u32, &str)> {
    let mut open = None;
    let mut scopes = Vec::new();
    for (index, line) in masked.split('\n').enumerate() {
        let line = trim_js(line);
        if let Some(header) = keyword_whitespace(line, "TYPE") {
            let length = identifier_len(header, false);
            open = (length > 0 && trim_js(&header[length..]).is_empty())
                .then(|| (source_line(index), &header[..length]));
        }
        if line
            .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .any(|token| token.eq_ignore_ascii_case("END_TYPE"))
            && let Some((start, name)) = open.take()
        {
            scopes.push((start, source_line(index), name));
        }
    }
    scopes
}

fn entity(
    symbol: &Symbol,
    id: String,
    name: &str,
    kind: EntityKind,
    file_path: &str,
    parent: Option<String>,
) -> ExtractedEntity {
    let position = symbol_position(symbol);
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

fn symbol_position(symbol: &Symbol) -> Utf16Position {
    symbol
        .location_range
        .or(symbol.selection_range)
        .or(symbol.range)
        .map_or(
            Utf16Position {
                line: 0,
                character: 0,
            },
            |range| range.start,
        )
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
