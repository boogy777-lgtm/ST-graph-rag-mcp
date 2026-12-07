use std::collections::{BTreeMap, BTreeSet};

use crate::store::GraphSnapshot;

use super::model::{INDEX_KEY, Manifest, PageKind};
use super::{ExportError, conflict, hash_bytes};

#[derive(Clone, Debug)]
pub(super) struct PageName {
    pub relative_path: String,
    pub link: String,
}

#[derive(Clone, Debug)]
pub(super) struct PageMapping {
    pub pages: BTreeMap<String, PageName>,
    by_id: BTreeMap<String, String>,
}

impl PageMapping {
    pub(super) fn build(graph: &GraphSnapshot, manifest: &Manifest) -> Result<Self, ExportError> {
        let identities: Vec<_> = graph
            .pous
            .iter()
            .map(|pou| (PageKind::Pou, &pou.id, &pou.name))
            .chain(
                graph
                    .types
                    .iter()
                    .map(|entity| (PageKind::Type, &entity.id, &entity.name)),
            )
            .collect();
        let mut basename_counts = BTreeMap::<String, usize>::new();
        let mut name_counts = BTreeMap::<String, usize>::new();
        let mut keys = BTreeSet::new();
        for (kind, id, name) in &identities {
            if !keys.insert(kind.key(id)) {
                return Err(conflict("Duplicate export identity", vec![id.to_string()]));
            }
            *basename_counts
                .entry(encode_basename(name).to_ascii_lowercase())
                .or_default() += 1;
            *name_counts.entry(name.to_lowercase()).or_default() += 1;
        }
        let reserved: BTreeMap<_, _> = manifest
            .pages
            .iter()
            .filter(|(_, page)| page.kind != PageKind::Index)
            .map(|(key, page)| {
                (
                    basename(&page.relative_path).to_ascii_lowercase(),
                    key.as_str(),
                )
            })
            .collect();
        let mut paths = BTreeSet::new();
        let mut pages = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        for (kind, id, name) in identities {
            let key = kind.key(id);
            let encoded = encode_basename(name);
            let ordinary = is_ordinary_name(name);
            let relative_path = if let Some(page) = manifest.pages.get(&key) {
                validate_relative_path(&page.relative_path, kind)?;
                page.relative_path.clone()
            } else {
                let needs_suffix = !is_valid_bare_basename(&encoded)
                    || encoded.len() > 200
                    || basename_counts
                        .get(&encoded.to_ascii_lowercase())
                        .is_some_and(|count| *count > 1)
                    || reserved.contains_key(&encoded.to_ascii_lowercase());
                let name = if needs_suffix {
                    suffixed_basename(kind, id, &encoded)
                } else {
                    encoded.clone()
                };
                format!(
                    "{}/{}.md",
                    if kind == PageKind::Pou {
                        "pous"
                    } else {
                        "types"
                    },
                    name
                )
            };
            if !paths.insert(relative_path.to_ascii_lowercase()) {
                return Err(conflict("Export filename collision", vec![relative_path]));
            }
            let bare = ordinary
                && name_counts.get(&name.to_lowercase()) == Some(&1)
                && basename(&relative_path) == name;
            let link = if bare {
                format!("[[{name}]]")
            } else if safe_wiki_alias(name) {
                format!("[[{relative_path}|{name}]]")
            } else {
                format!(
                    "[{}]({})",
                    markdown_label(name),
                    encode_relative_url(&relative_path)
                )
            };
            by_id.entry(id.clone()).or_insert_with(|| key.clone());
            pages.insert(
                key,
                PageName {
                    relative_path,
                    link,
                },
            );
        }
        pages.insert(
            INDEX_KEY.to_owned(),
            PageName {
                relative_path: "_index.md".to_owned(),
                link: "[ST-Graph Index](_index.md)".to_owned(),
            },
        );
        Ok(Self { pages, by_id })
    }

    pub(super) fn page(&self, key: &str) -> Result<&PageName, ExportError> {
        self.pages
            .get(key)
            .ok_or_else(|| conflict("Missing export mapping", vec![key.to_owned()]))
    }

    pub(super) fn link_id(&self, id: &str) -> Option<&str> {
        self.by_id
            .get(id)
            .and_then(|key| self.pages.get(key))
            .map(|page| page.link.as_str())
    }
}

pub(super) fn encode_basename(name: &str) -> String {
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn basename(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .unwrap_or(path)
        .strip_suffix(".md")
        .unwrap_or(path)
}

fn is_reserved(name: &str) -> bool {
    let before_dot = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(before_dot.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            before_dot.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.len() == 1 && suffix.as_bytes()[0] >= b'1' && suffix.as_bytes()[0] <= b'9'
            })
        })
}

fn is_valid_bare_basename(name: &str) -> bool {
    !name.is_empty() && !matches!(name, "." | "..") && !name.ends_with('.') && !is_reserved(name)
}

fn is_ordinary_name(name: &str) -> bool {
    name.len() <= 200
        && is_valid_bare_basename(name)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

fn suffixed_basename(kind: PageKind, id: &str, encoded: &str) -> String {
    let mut prefix = encoded.trim_end_matches('.').to_owned();
    if encoded.is_empty() || matches!(encoded, "." | "..") || is_reserved(encoded) {
        prefix.insert_str(0, "entity_");
    }
    let mut cut = prefix.len().min(120);
    if let Some(percent) = prefix[..cut].rfind('%')
        && cut - percent < 3
    {
        cut = percent;
    }
    prefix.truncate(cut);
    let digest = hash_bytes(kind.key(id).as_bytes());
    format!("{prefix}~{digest}")
}

pub(super) fn validate_relative_path(path: &str, kind: PageKind) -> Result<(), ExportError> {
    let valid = if kind == PageKind::Index {
        path == "_index.md"
    } else {
        let expected = if kind == PageKind::Pou {
            "pous/"
        } else {
            "types/"
        };
        path.strip_prefix(expected).is_some_and(|leaf| {
            leaf.ends_with(".md")
                && leaf.len() <= 204
                && !leaf[..leaf.len() - 3].is_empty()
                && leaf.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'%' | b'~')
                })
                && is_valid_bare_basename(leaf.strip_suffix(".md").unwrap_or_default())
        })
    };
    if valid {
        Ok(())
    } else {
        Err(conflict(
            "Invalid manifest page path",
            vec![path.to_owned()],
        ))
    }
}

fn safe_wiki_alias(name: &str) -> bool {
    !name.chars().any(|value| {
        value.is_control() || matches!(value, '\u{2028}' | '\u{2029}') || {
            matches!(
                value,
                '[' | ']' | '|' | '\r' | '\n' | '#' | '^' | '\\' | '\0'
            )
        }
    })
}

pub(super) fn markdown_label(value: &str) -> String {
    let mut output = String::new();
    for character in value.chars() {
        match character {
            '\r' => output.push_str("&#13;"),
            '\n' => output.push_str("&#10;"),
            '\0' => output.push_str("&#0;"),
            character if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') => {
                use std::fmt::Write;
                let _ = write!(output, "&#{};", u32::from(character));
            }
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\\' | '[' | ']' | '(' | ')' | '*' | '_' | '`' | '#' | '!' | '|' => {
                output.push('\\');
                output.push(character);
            }
            _ => output.push(character),
        }
    }
    output
}

fn encode_relative_url(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            result.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}
