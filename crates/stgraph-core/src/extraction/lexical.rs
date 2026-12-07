#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MaskedSource {
    pub text: String,
    pub comments: Vec<String>,
}

pub fn strip_comments(code: &str) -> String {
    transform_source(code, false, true).text
}

pub fn mask_non_code(code: &str) -> String {
    transform_source(code, true, false).text
}

pub fn extract_comments(code: &str) -> Vec<String> {
    transform_source(code, false, true).comments
}

pub fn transform_source(code: &str, mask_strings: bool, keep_attributes: bool) -> MaskedSource {
    let units: Vec<u16> = code.encode_utf16().collect();
    let mut output = units.clone();
    let mut comments = Vec::new();
    let mut cursor = 0;
    while cursor < units.len() {
        let start = cursor;
        let unit = units[cursor];
        let next = units.get(cursor + 1).copied();
        if unit == u16::from(b'\'') || unit == u16::from(b'"') {
            let quote = unit;
            cursor += 1;
            while cursor < units.len() {
                if units[cursor] == u16::from(b'$') {
                    cursor = (cursor + 2).min(units.len());
                } else if units[cursor] == quote {
                    if units.get(cursor + 1) == Some(&quote) {
                        cursor += 2;
                    } else {
                        cursor += 1;
                        break;
                    }
                } else {
                    cursor += 1;
                }
            }
            if mask_strings {
                mask(&mut output[start..cursor]);
            }
            continue;
        }
        if unit == u16::from(b'/') && next == Some(u16::from(b'/')) {
            cursor = units[cursor..]
                .iter()
                .position(|value| *value == u16::from(b'\n'))
                .map_or(units.len(), |offset| cursor + offset);
            comments.push(trim_js(&String::from_utf16_lossy(&units[start + 2..cursor])).to_owned());
        } else if unit == u16::from(b'(') && next == Some(u16::from(b'*')) {
            let mut depth = 1_usize;
            cursor += 2;
            while cursor < units.len() && depth > 0 {
                let pair = units.get(cursor..cursor + 2);
                if pair == Some(&[u16::from(b'('), u16::from(b'*')]) {
                    depth += 1;
                    cursor += 2;
                } else if pair == Some(&[u16::from(b'*'), u16::from(b')')]) {
                    depth -= 1;
                    cursor += 2;
                } else {
                    cursor += 1;
                }
            }
            let end = if depth == 0 { cursor - 2 } else { cursor };
            comments.push(trim_js(&String::from_utf16_lossy(&units[start + 2..end])).to_owned());
        } else if unit == u16::from(b'{') {
            cursor = units[cursor + 1..]
                .iter()
                .position(|value| *value == u16::from(b'}'))
                .map_or(units.len(), |offset| cursor + offset + 2);
            if keep_attributes {
                let attribute = String::from_utf16_lossy(&units[start + 1..cursor]);
                let attribute = attribute.trim_start_matches(is_js_whitespace);
                if starts_keyword(attribute, "attribute") {
                    continue;
                }
            }
        } else {
            cursor += 1;
            continue;
        }
        mask(&mut output[start..cursor]);
    }
    MaskedSource {
        text: String::from_utf16_lossy(&output),
        comments,
    }
}

fn mask(units: &mut [u16]) {
    for unit in units {
        if *unit != u16::from(b'\r') && *unit != u16::from(b'\n') {
            *unit = u16::from(b' ');
        }
    }
}

pub(super) fn is_js_whitespace(value: char) -> bool {
    matches!(
        value,
        '\u{0009}'..='\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

pub(super) fn trim_js(value: &str) -> &str {
    value.trim_matches(is_js_whitespace)
}

pub(super) fn whitespace_len(value: &str) -> usize {
    value.len() - value.trim_start_matches(is_js_whitespace).len()
}

pub(super) fn identifier_len(value: &str, allow_dots: bool) -> usize {
    let mut bytes = value.bytes();
    if !bytes.next().is_some_and(is_identifier_start) {
        return 0;
    }
    1 + bytes
        .take_while(|value| is_identifier_part(*value) || (allow_dots && *value == b'.'))
        .count()
}

pub(super) fn is_identifier_start(value: u8) -> bool {
    value.is_ascii_alphabetic() || value == b'_'
}

pub(super) fn is_identifier_part(value: u8) -> bool {
    value.is_ascii_alphanumeric() || value == b'_'
}

pub(super) fn starts_keyword(value: &str, keyword: &str) -> bool {
    value
        .get(..keyword.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(keyword))
        && !value
            .as_bytes()
            .get(keyword.len())
            .is_some_and(|value| is_identifier_part(*value))
}

pub(super) fn keyword_whitespace<'a>(value: &'a str, keyword: &str) -> Option<&'a str> {
    let prefix = value.get(..keyword.len())?;
    if !prefix.eq_ignore_ascii_case(keyword) {
        return None;
    }
    let rest = &value[keyword.len()..];
    let count = whitespace_len(rest);
    (count > 0).then(|| &rest[count..])
}

pub(super) fn replace_ordered<K: PartialEq, V>(values: &mut Vec<(K, V)>, key: K, value: V) {
    if let Some((_, current)) = values.iter_mut().find(|(candidate, _)| *candidate == key) {
        *current = value;
    } else {
        values.push((key, value));
    }
}

pub(super) fn source_line(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1)
}
