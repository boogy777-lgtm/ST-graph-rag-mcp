use std::collections::{HashMap, hash_map::Entry};

use crate::facts::VariableDirection;

use super::lexical::{
    identifier_len, is_js_whitespace, keyword_whitespace, mask_non_code, source_line,
    starts_keyword, trim_js, whitespace_len,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedVariable {
    pub name: String,
    pub var_type: String,
    pub line: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableGroup {
    pub direction: VariableDirection,
    pub variables: Vec<ParsedVariable>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct VariableScope {
    pub name: String,
    pub declaration_line: u32,
    pub groups: Vec<VariableGroup>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct DefinitionEnd {
    pub name: String,
    pub declaration_line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inheritance {
    pub extends: Option<String>,
    pub implements: Vec<String>,
}

pub fn named_type(declaration: &str) -> Option<String> {
    let before_initializer = declaration.split(":=").next().unwrap_or_default();
    let mut value = before_initializer.trim_end_matches(is_js_whitespace);
    value = trim_js(value.strip_suffix(';').unwrap_or(value));
    loop {
        if let Some(rest) = keyword_whitespace(value, "POINTER")
            .and_then(strip_to)
            .or_else(|| keyword_whitespace(value, "REFERENCE").and_then(strip_to))
        {
            value = trim_js(rest);
            continue;
        }
        if value
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ARRAY"))
        {
            let rest = value[5..].trim_start_matches(is_js_whitespace);
            if let Some(after_open) = rest.strip_prefix('[')
                && let Some(close) = after_open.find(']')
            {
                let after_close = after_open[close + 1..].trim_start_matches(is_js_whitespace);
                if after_close
                    .get(..2)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("OF"))
                {
                    value = trim_js(&after_close[2..]);
                    continue;
                }
            }
        }
        break;
    }
    if value.is_empty()
        || !value.split('.').all(|component| {
            identifier_len(component, false) == component.len() && !component.is_empty()
        })
        || BUILTIN_TYPES
            .iter()
            .any(|builtin| value.eq_ignore_ascii_case(builtin))
    {
        None
    } else {
        Some(value.to_owned())
    }
}

fn strip_to(value: &str) -> Option<&str> {
    value
        .get(..2)
        .filter(|prefix| prefix.eq_ignore_ascii_case("TO"))
        .map(|_| &value[2..])
}

const BUILTIN_TYPES: &[&str] = &[
    "BOOL",
    "BYTE",
    "WORD",
    "DWORD",
    "LWORD",
    "SINT",
    "INT",
    "DINT",
    "LINT",
    "USINT",
    "UINT",
    "UDINT",
    "ULINT",
    "REAL",
    "LREAL",
    "STRING",
    "WSTRING",
    "CHAR",
    "WCHAR",
    "TIME",
    "LTIME",
    "DATE",
    "LDATE",
    "TOD",
    "LTOD",
    "TIME_OF_DAY",
    "LTIME_OF_DAY",
    "DT",
    "LDT",
    "DATE_AND_TIME",
    "LDATE_AND_TIME",
    "ANY",
    "ANY_INT",
    "ANY_NUM",
    "ANY_REAL",
    "ANY_BIT",
    "ANY_STRING",
    "ANY_DATE",
];

pub fn extract_variables_with_directions(content: &str) -> Vec<(String, Vec<VariableGroup>)> {
    let masked = mask_non_code(content);
    variables_from_masked(&masked)
}

pub(super) fn variables_from_masked(masked: &str) -> Vec<(String, Vec<VariableGroup>)> {
    let mut result = Vec::new();
    let mut positions = HashMap::new();
    scan_variable_scopes(masked, |name, _, groups| {
        replace_ordered(&mut result, &mut positions, name, groups);
    });
    result
}

pub(super) fn variable_scopes_from_masked(masked: &str) -> Vec<VariableScope> {
    let mut result = Vec::new();
    scan_variable_scopes(masked, |name, declaration_line, groups| {
        result.push(VariableScope {
            name: name.to_owned(),
            declaration_line,
            groups,
        });
    });
    result
}

fn scan_variable_scopes<'a>(
    masked: &'a str,
    mut emit: impl FnMut(&'a str, u32, Vec<VariableGroup>),
) {
    let lines: Vec<_> = masked.split('\n').collect();
    let mut current = None;
    let mut groups = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let line = trim_js(line);
        if let Some((_, name, _)) = declaration_header(line, false) {
            if let Some((previous, declaration_line)) = current.take() {
                emit(previous, declaration_line, std::mem::take(&mut groups));
            }
            current = Some((name, source_line(index)));
            continue;
        }
        if let Some(direction) = variable_direction(line)
            && current.is_some()
        {
            let end = lines[index + 1..]
                .iter()
                .position(|line| trim_js(line).eq_ignore_ascii_case("END_VAR"))
                .map_or(index + 1, |offset| index + 1 + offset);
            let mut variables = Vec::new();
            for (offset, line) in lines[index + 1..end].iter().enumerate() {
                for (name, var_type) in parse_variable_line(line) {
                    variables.push(ParsedVariable {
                        name,
                        var_type,
                        line: source_line(index + 1 + offset),
                    });
                }
            }
            if !variables.is_empty() {
                groups.push(VariableGroup {
                    direction,
                    variables,
                });
            }
            continue;
        }
        if [
            "END_FUNCTION_BLOCK",
            "END_PROGRAM",
            "END_FUNCTION",
            "END_METHOD",
        ]
        .iter()
        .any(|ending| {
            line.get(..ending.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(ending))
        }) && let Some((previous, declaration_line)) = current.take()
        {
            emit(previous, declaration_line, std::mem::take(&mut groups));
        }
    }
    if let Some((previous, declaration_line)) = current {
        emit(previous, declaration_line, groups);
    }
}

fn variable_direction(line: &str) -> Option<VariableDirection> {
    [
        ("VAR_INPUT", VariableDirection::Input),
        ("VAR_OUTPUT", VariableDirection::Output),
        ("VAR_IN_OUT", VariableDirection::InOut),
        ("VAR_TEMP", VariableDirection::Temp),
        ("VAR_GLOBAL", VariableDirection::Global),
        ("VAR_EXTERNAL", VariableDirection::External),
        ("VAR_CONSTANT", VariableDirection::Constant),
        ("VAR", VariableDirection::Local),
    ]
    .into_iter()
    .find_map(|(keyword, direction)| starts_keyword(line, keyword).then_some(direction))
}

fn parse_variable_line(line: &str) -> Vec<(String, String)> {
    let line = trim_js(line);
    let first_len = identifier_len(line, false);
    if first_len == 0 {
        return Vec::new();
    }
    let mut names_end = first_len;
    let mut rest = &line[first_len..];
    loop {
        rest = rest.trim_start_matches(is_js_whitespace);
        if let Some(after_comma) = rest.strip_prefix(',') {
            let after_comma = after_comma.trim_start_matches(is_js_whitespace);
            let length = identifier_len(after_comma, false);
            if length == 0 {
                return Vec::new();
            }
            rest = &after_comma[length..];
            names_end = line.len() - rest.len();
        } else {
            break;
        }
    }
    if let Some(address) = rest.strip_prefix("AT") {
        let count = whitespace_len(address);
        if count == 0 {
            return Vec::new();
        }
        let address = &address[count..];
        let address_end = address.find(is_js_whitespace).unwrap_or(address.len());
        let mut type_start = None;
        for end in (1..=address_end).rev() {
            if !address.is_char_boundary(end) {
                continue;
            }
            let possible = address[end..].trim_start_matches(is_js_whitespace);
            if possible.starts_with(':') {
                type_start = Some(possible);
                break;
            }
        }
        let Some(after_address) = type_start else {
            return Vec::new();
        };
        rest = after_address;
    }
    let Some(body) = rest.strip_prefix(':') else {
        return Vec::new();
    };
    let body = body.trim_start_matches(is_js_whitespace);
    if body.is_empty() || body.starts_with('=') || body.contains(['\r', '\u{2028}', '\u{2029}']) {
        return Vec::new();
    }
    let captured = if body.len() > 1 {
        body.strip_suffix(';').unwrap_or(body)
    } else {
        body
    };
    let before_default = captured.split(":=").next().unwrap_or_default();
    let var_type = trim_js(before_default.strip_suffix(';').unwrap_or(before_default));
    line[..names_end]
        .split(',')
        .map(|name| (trim_js(name).to_owned(), var_type.to_owned()))
        .collect()
}

pub fn extract_extends_implements(content: &str) -> Vec<(String, Inheritance)> {
    inheritance_from_masked(&mask_non_code(content))
}

pub(super) fn inheritance_from_masked(masked: &str) -> Vec<(String, Inheritance)> {
    let mut result = Vec::new();
    let mut positions = HashMap::new();
    let mut consumed = 0;
    let starts = std::iter::once(0).chain(masked.char_indices().filter_map(|(offset, value)| {
        matches!(value, '\n' | '\r' | '\u{2028}' | '\u{2029}').then_some(offset + value.len_utf8())
    }));
    for start in starts {
        if start < consumed {
            continue;
        }
        let line = masked[start..].trim_start_matches(is_js_whitespace);
        let Some((_, name, mut rest)) = ["FUNCTION_BLOCK", "PROGRAM", "CLASS"]
            .into_iter()
            .find_map(|kind| parse_header_kind(line, kind))
        else {
            continue;
        };
        let mut inheritance = Inheritance::default();
        let whitespace = whitespace_len(rest);
        if whitespace > 0
            && let Some(base) = keyword_whitespace(&rest[whitespace..], "EXTENDS")
        {
            let length = identifier_len(base, true);
            if length > 0 {
                inheritance.extends = Some(base[..length].to_owned());
                rest = &base[length..];
            }
        }
        let whitespace = whitespace_len(rest);
        if whitespace > 0
            && let Some(mut interfaces) = keyword_whitespace(&rest[whitespace..], "IMPLEMENTS")
        {
            let first = identifier_len(interfaces, false);
            if first > 0 {
                inheritance.implements.push(interfaces[..first].to_owned());
                interfaces = &interfaces[first..];
                loop {
                    let after_space = interfaces.trim_start_matches(is_js_whitespace);
                    let Some(after_comma) = after_space.strip_prefix(',') else {
                        break;
                    };
                    let next = after_comma.trim_start_matches(is_js_whitespace);
                    let length = identifier_len(next, false);
                    if length == 0 {
                        break;
                    }
                    inheritance.implements.push(next[..length].to_owned());
                    interfaces = &next[length..];
                }
                rest = interfaces;
            }
        }
        consumed = masked.len() - rest.len();
        if inheritance.extends.is_some() || !inheritance.implements.is_empty() {
            replace_ordered(&mut result, &mut positions, name, inheritance);
        }
    }
    result
}

pub fn extract_pou_end_lines(content: &str) -> Vec<(String, u32)> {
    end_lines_from_masked(&mask_non_code(content))
}

pub(super) fn end_lines_from_masked(masked: &str) -> Vec<(String, u32)> {
    let mut result = Vec::new();
    let mut positions = HashMap::new();
    scan_definition_ends(masked, |name, _, end_line| {
        replace_ordered(&mut result, &mut positions, name, end_line);
    });
    result
}

pub(super) fn end_lines_by_declaration_from_masked(masked: &str) -> Vec<DefinitionEnd> {
    let mut result = Vec::new();
    scan_definition_ends(masked, |name, declaration_line, end_line| {
        result.push(DefinitionEnd {
            name: name.to_owned(),
            declaration_line,
            end_line,
        });
    });
    result
}

fn scan_definition_ends<'a>(masked: &'a str, mut emit: impl FnMut(&'a str, u32, u32)) {
    let mut stack = Vec::new();
    for (index, line) in masked.split('\n').enumerate() {
        let line = trim_js(line);
        if let Some((kind, name, _)) = declaration_header(line, true) {
            stack.push((kind, name, source_line(index)));
        }
        let Some((kind, _, _)) = stack.last() else {
            continue;
        };
        if line
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("END_"))
            && starts_keyword(&line[4..], kind)
            && let Some((_, name, declaration_line)) = stack.pop()
        {
            emit(name, declaration_line, source_line(index));
        }
    }
}

fn replace_ordered<'a, V>(
    values: &mut Vec<(String, V)>,
    positions: &mut HashMap<&'a str, usize>,
    name: &'a str,
    value: V,
) {
    match positions.entry(name) {
        Entry::Occupied(position) => values[*position.get()].1 = value,
        Entry::Vacant(position) => {
            position.insert(values.len());
            values.push((name.to_owned(), value));
        }
    }
}

fn declaration_header(line: &str, include_class: bool) -> Option<(&'static str, &str, &str)> {
    ["FUNCTION_BLOCK", "PROGRAM", "FUNCTION", "METHOD", "CLASS"]
        .into_iter()
        .filter(|kind| include_class || *kind != "CLASS")
        .find_map(|kind| parse_header_kind(line, kind))
}

fn parse_header_kind<'a>(
    line: &'a str,
    kind: &'static str,
) -> Option<(&'static str, &'a str, &'a str)> {
    let rest = keyword_whitespace(line, kind)?;
    let length = identifier_len(rest, false);
    (length > 0).then(|| (kind, &rest[..length], &rest[length..]))
}
