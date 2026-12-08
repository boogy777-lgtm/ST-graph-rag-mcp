#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MaskedSource {
    pub text: String,
    pub comments: Vec<String>,
}

pub fn strip_comments(code: &str) -> String {
    transform::<true, false>(code, false, true).text
}

pub fn mask_non_code(code: &str) -> String {
    transform::<true, false>(code, true, false).text
}

pub fn extract_comments(code: &str) -> Vec<String> {
    transform::<false, true>(code, false, true).comments
}

pub fn transform_source(code: &str, mask_strings: bool, keep_attributes: bool) -> MaskedSource {
    transform::<true, true>(code, mask_strings, keep_attributes)
}

fn transform<const TEXT: bool, const COMMENTS: bool>(
    code: &str,
    mask_strings: bool,
    keep_attributes: bool,
) -> MaskedSource {
    let bytes = code.as_bytes();
    let mut output = if TEXT {
        String::with_capacity(code.len())
    } else {
        String::new()
    };
    let mut comments = Vec::new();
    let mut cursor = 0;
    let mut copied_until = 0;
    while cursor < bytes.len() {
        let start = cursor;
        let byte = bytes[cursor];
        if byte == b'\'' || byte == b'"' {
            cursor += 1;
            loop {
                let Some(offset) = memchr::memchr2(byte, b'$', &bytes[cursor..]) else {
                    cursor = bytes.len();
                    break;
                };
                cursor += offset;
                if bytes[cursor] == b'$' {
                    cursor = (cursor + 2).min(bytes.len());
                } else if bytes.get(cursor + 1) == Some(&byte) {
                    cursor += 2;
                } else {
                    cursor += 1;
                    break;
                }
            }
            if !mask_strings {
                continue;
            }
        } else if byte == b'/' && bytes.get(cursor + 1) == Some(&b'/') {
            cursor = memchr::memchr(b'\n', &bytes[cursor..])
                .map_or(bytes.len(), |offset| cursor + offset);
            if COMMENTS {
                comments.push(trim_js(&code[start + 2..cursor]).to_owned());
            }
        } else if byte == b'(' && bytes.get(cursor + 1) == Some(&b'*') {
            let mut depth = 1_usize;
            cursor += 2;
            while depth > 0 {
                let Some(offset) = memchr::memchr2(b'(', b'*', &bytes[cursor..]) else {
                    cursor = bytes.len();
                    break;
                };
                cursor += offset;
                let pair = bytes.get(cursor..cursor + 2);
                if pair == Some(b"(*") {
                    depth += 1;
                    cursor += 2;
                } else if pair == Some(b"*)") {
                    depth -= 1;
                    cursor += 2;
                } else {
                    cursor += 1;
                }
            }
            if COMMENTS {
                let end = if depth == 0 { cursor - 2 } else { cursor };
                comments.push(trim_js(&code[start + 2..end]).to_owned());
            }
        } else if byte == b'{' {
            cursor = memchr::memchr(b'}', &bytes[cursor + 1..])
                .map_or(bytes.len(), |offset| cursor + offset + 2);
            if keep_attributes {
                let attribute = code[start + 1..cursor].trim_start_matches(is_js_whitespace);
                if starts_keyword(attribute, "attribute") {
                    continue;
                }
            }
        } else {
            cursor += 1;
            continue;
        }
        if TEXT {
            output.push_str(&code[copied_until..start]);
            append_mask(&mut output, &code[start..cursor]);
            copied_until = cursor;
        }
    }
    if TEXT {
        output.push_str(&code[copied_until..]);
    }
    MaskedSource {
        text: output,
        comments,
    }
}

fn append_mask(output: &mut String, text: &str) {
    let mut start = 0;
    for ending in memchr::memchr2_iter(b'\r', b'\n', text.as_bytes()) {
        output.extend(std::iter::repeat_n(' ', utf16_len(&text[start..ending])));
        output.push(char::from(text.as_bytes()[ending]));
        start = ending + 1;
    }
    output.extend(std::iter::repeat_n(' ', utf16_len(&text[start..])));
}

pub(super) fn utf16_len(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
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

#[cfg(test)]
#[path = "scanner_regressions.rs"]
mod tests;
