use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use askama::Template;
use serde::Deserialize;
use stgraph_core::source::SourceSnapshot;
use tokio_util::sync::CancellationToken;

use crate::store::{GraphSnapshot, PouRow, TypeRow, VariableRow};

use super::filesystem::VaultSession;
use super::model::{ExpectedBefore, INDEX_KEY, MAX_BATCH_BYTES, ManifestPage, PageKind, PagePlan};
use super::names::{PageMapping, markdown_label};
use super::{
    ExportError, ExportMode, ExportOptions, check_cancelled, conflict, hash_bytes, io_error,
};

pub(super) struct RenderSnapshot {
    pub graph: GraphSnapshot,
    sources: BTreeMap<String, CapturedSource>,
    indexes: SnapshotIndexes,
    #[cfg(test)]
    pub render_count: std::cell::Cell<usize>,
}

struct CapturedSource {
    snapshot: SourceSnapshot,
    lines: Vec<std::ops::Range<usize>>,
}

impl CapturedSource {
    fn new(snapshot: SourceSnapshot) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for (index, byte) in snapshot.text().bytes().enumerate() {
            if byte == b'\n' {
                let end = if index > start && snapshot.text().as_bytes()[index - 1] == b'\r' {
                    index - 1
                } else {
                    index
                };
                lines.push(start..end);
                start = index + 1;
            }
        }
        lines.push(start..snapshot.text().len());
        Self { snapshot, lines }
    }
}

#[derive(Default)]
struct SnapshotIndexes {
    pous: BTreeMap<String, usize>,
    types: BTreeMap<String, usize>,
    variables: BTreeMap<String, Vec<usize>>,
    outgoing: BTreeMap<String, Vec<usize>>,
    incoming: BTreeMap<String, Vec<usize>>,
    type_usages: BTreeMap<String, Vec<usize>>,
}

impl SnapshotIndexes {
    fn build(graph: &GraphSnapshot) -> Self {
        let mut indexes = Self {
            pous: graph
                .pous
                .iter()
                .enumerate()
                .map(|(index, pou)| (pou.id.clone(), index))
                .collect(),
            types: graph
                .types
                .iter()
                .enumerate()
                .map(|(index, entity)| (entity.id.clone(), index))
                .collect(),
            ..Self::default()
        };
        for (index, variable) in graph.variables.iter().enumerate() {
            indexes
                .variables
                .entry(variable.pou_id.clone())
                .or_default()
                .push(index);
        }
        for variables in indexes.variables.values_mut() {
            variables.sort_by(|left, right| {
                let left = &graph.variables[*left];
                let right = &graph.variables[*right];
                (&left.direction, &left.name).cmp(&(&right.direction, &right.name))
            });
        }
        for (index, edge) in graph.relationships.iter().enumerate() {
            if edge.relationship_type == "CALLS" {
                indexes
                    .outgoing
                    .entry(edge.from_id.clone())
                    .or_default()
                    .push(index);
                if indexes.pous.contains_key(&edge.from_id) {
                    indexes
                        .incoming
                        .entry(edge.to_id.clone())
                        .or_default()
                        .push(index);
                }
            } else if edge.relationship_type == "USES_TYPE" {
                indexes
                    .type_usages
                    .entry(edge.to_id.clone())
                    .or_default()
                    .push(index);
            }
        }
        indexes
    }
}

impl RenderSnapshot {
    pub(super) fn capture(
        graph: GraphSnapshot,
        workspace: &Path,
        token: &CancellationToken,
    ) -> Result<Self, ExportError> {
        let files: BTreeMap<_, _> = graph
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.hash.as_str()))
            .collect();
        let paths: BTreeSet<_> = graph
            .pous
            .iter()
            .map(|pou| pou.file_path.as_str())
            .chain(graph.types.iter().map(|entity| entity.file_path.as_str()))
            .collect();
        let mut sources = BTreeMap::new();
        let mut captured_bytes = 0_usize;
        let maximum_capture_bytes = 256 * 1024 * 1024;
        for path in paths {
            check_cancelled(token)?;
            let Some(indexed_hash) = files.get(path) else {
                return Err(ExportError::SourceConflict {
                    path: path.to_owned(),
                });
            };
            let disk_path = if Path::new(path).is_absolute() {
                Path::new(path).to_path_buf()
            } else {
                workspace.join(path)
            };
            let maximum_source_bytes = 4 * 1024 * 1024;
            let metadata = fs::metadata(&disk_path).map_err(|_| ExportError::SourceConflict {
                path: path.to_owned(),
            })?;
            if !metadata.is_file() {
                return Err(ExportError::SourceConflict {
                    path: path.to_owned(),
                });
            }
            if metadata.len() > maximum_source_bytes as u64 {
                return Err(ExportError::ResourceLimit(format!(
                    "source {path} exceeds the {maximum_source_bytes}-byte input limit"
                )));
            }
            let mut file = File::open(&disk_path).map_err(|_| ExportError::SourceConflict {
                path: path.to_owned(),
            })?;
            let opened = file.metadata().map_err(|_| ExportError::SourceConflict {
                path: path.to_owned(),
            })?;
            if !opened.is_file() {
                return Err(ExportError::SourceConflict {
                    path: path.to_owned(),
                });
            }
            if opened.len() > maximum_source_bytes as u64 {
                return Err(ExportError::ResourceLimit(format!(
                    "source {path} exceeds the {maximum_source_bytes}-byte input limit"
                )));
            }
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 64 * 1024];
            loop {
                check_cancelled(token)?;
                let count = file
                    .read(&mut chunk)
                    .map_err(|source| io_error(&disk_path, source))?;
                if count == 0 {
                    break;
                }
                if bytes.len() + count > maximum_source_bytes {
                    return Err(ExportError::ResourceLimit(format!(
                        "source {path} exceeds the {maximum_source_bytes}-byte input limit"
                    )));
                }
                bytes.extend_from_slice(&chunk[..count]);
            }
            let source = SourceSnapshot::from_utf8_bytes(bytes);
            if source.revision().to_string() != *indexed_hash {
                return Err(ExportError::SourceConflict {
                    path: path.to_owned(),
                });
            }
            let captured = CapturedSource::new(source);
            captured_bytes += captured.snapshot.text().len()
                + captured.lines.capacity() * std::mem::size_of::<std::ops::Range<usize>>();
            if captured_bytes > maximum_capture_bytes {
                return Err(ExportError::ResourceLimit(format!(
                    "Captured source and line indexes exceed {maximum_capture_bytes} bytes"
                )));
            }
            sources.insert(path.to_owned(), captured);
        }
        let indexes = SnapshotIndexes::build(&graph);
        Ok(Self {
            graph,
            sources,
            indexes,
            #[cfg(test)]
            render_count: std::cell::Cell::new(0),
        })
    }

    pub(super) fn prepare(
        &self,
        mapping: &PageMapping,
        options: &ExportOptions,
        session: &VaultSession,
        token: &CancellationToken,
    ) -> Result<Vec<PagePlan>, ExportError> {
        self.prepare_with_render_budget(mapping, options, session, token, MAX_BATCH_BYTES)
    }

    pub(super) fn prepare_with_render_budget(
        &self,
        mapping: &PageMapping,
        options: &ExportOptions,
        session: &VaultSession,
        token: &CancellationToken,
        render_budget: usize,
    ) -> Result<Vec<PagePlan>, ExportError> {
        let mut plans = Vec::new();
        let mut rendered_bytes = 0;
        let mut conflicts = Vec::new();
        let timestamp = u64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        let identities = self
            .graph
            .pous
            .iter()
            .map(|pou| (PageKind::Pou, pou.id.as_str(), pou.name.as_str()))
            .chain(
                self.graph
                    .types
                    .iter()
                    .map(|entity| (PageKind::Type, entity.id.as_str(), entity.name.as_str())),
            )
            .chain(std::iter::once((
                PageKind::Index,
                "_index",
                "ST-Graph Index",
            )));
        for (kind, stable_id, name) in identities {
            check_cancelled(token)?;
            let key = kind.key(stable_id);
            let target = &mapping.page(&key)?.relative_path;
            let content = self.render(&key, mapping, options.include_mermaid)?;
            if content.len() > MAX_BATCH_BYTES {
                return Err(ExportError::ResourceLimit(format!(
                    "Page exceeds {MAX_BATCH_BYTES} bytes: {target}"
                )));
            }
            let desired = hash_bytes(content.as_bytes());
            let current = session.current_hash(target)?;
            let previous = session.manifest.pages.get(&key);
            if current.is_some() && previous.is_none() {
                conflicts.push(target.clone());
                continue;
            }
            if options.mode == ExportMode::Incremental
                && let (Some(current), Some(previous)) = (&current, previous)
                && current != &previous.published_hash
                && current != &desired
            {
                conflicts.push(target.clone());
                continue;
            }
            let write = kind == PageKind::Index
                || options.mode == ExportMode::Full
                || current.as_ref() != Some(&desired);
            let expected_before = current.map_or(ExpectedBefore::Absent, ExpectedBefore::Hash);
            plans.push(PagePlan {
                key,
                page: ManifestPage {
                    stable_id: stable_id.to_owned(),
                    name: name.to_owned(),
                    kind,
                    relative_path: target.clone(),
                    published_hash: desired,
                    timestamp: if write {
                        timestamp
                    } else {
                        previous.map_or(timestamp, |page| page.timestamp)
                    },
                    active: true,
                },
                expected_before,
                write,
                rendered: if write && content.capacity() <= render_budget - rendered_bytes {
                    rendered_bytes += content.capacity();
                    Some(content.into_bytes())
                } else {
                    None
                },
            });
        }
        if !conflicts.is_empty() {
            return Err(conflict(
                "Existing pages are unowned or were edited; full only replaces manifest-owned pages",
                conflicts,
            ));
        }
        Ok(plans)
    }

    pub(super) fn render(
        &self,
        key: &str,
        mapping: &PageMapping,
        include_mermaid: bool,
    ) -> Result<String, ExportError> {
        #[cfg(test)]
        self.render_count.set(self.render_count.get() + 1);
        if key == INDEX_KEY {
            return self.render_index(mapping, include_mermaid);
        }
        if let Some(id) = key.strip_prefix("pou\0")
            && let Some(index) = self.indexes.pous.get(id)
        {
            return self.render_pou(&self.graph.pous[*index], mapping);
        }
        if let Some(id) = key.strip_prefix("type\0")
            && let Some(index) = self.indexes.types.get(id)
        {
            return self.render_type(&self.graph.types[*index], mapping);
        }
        Err(conflict(
            "Snapshot has no entity for page",
            vec![key.to_owned()],
        ))
    }

    fn excerpt(&self, path: &str, start: i64, end: Option<i64>) -> String {
        let Some(source) = self.sources.get(path) else {
            return String::new();
        };
        let from = usize::try_from(start.max(1) - 1)
            .unwrap_or(usize::MAX)
            .min(source.lines.len());
        let through = usize::try_from(end.filter(|value| *value != 0).unwrap_or(start).max(0))
            .unwrap_or(usize::MAX)
            .min(source.lines.len());
        if through <= from {
            return String::new();
        }
        source.lines[from..through]
            .iter()
            .map(|range| &source.snapshot.text()[range.clone()])
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn render_pou(&self, pou: &PouRow, mapping: &PageMapping) -> Result<String, ExportError> {
        let variables: Vec<_> = self
            .indexes
            .variables
            .get(&pou.id)
            .into_iter()
            .flatten()
            .map(|index| &self.graph.variables[*index])
            .collect();
        let outgoing: Vec<_> = self
            .indexes
            .outgoing
            .get(&pou.id)
            .into_iter()
            .flatten()
            .map(|index| &self.graph.relationships[*index])
            .collect();
        let incoming: Vec<_> = self
            .indexes
            .incoming
            .get(&pou.id)
            .into_iter()
            .flatten()
            .map(|index| &self.graph.relationships[*index])
            .collect();
        let frontmatter = frontmatter(
            &pou.name,
            &pou.pou_type,
            &pou.file_path,
            pou.start_line,
            pou.end_line,
            variables.len(),
            outgoing.len(),
            incoming.len(),
            &[pou.pou_type.to_lowercase(), "pou".to_owned()],
        )?;
        let mut type_line = format!("**Type:** {}", plain_label(&pou.pou_type));
        if let Some(extends) = pou.extends.as_ref().filter(|value| !value.is_empty()) {
            type_line.push_str(&format!(" · extends {}", inline_code(extends)));
        }
        if let Some(implements) = pou.implements.as_ref().filter(|value| !value.is_empty()) {
            type_line.push_str(&format!(" · implements {}", inline_code(implements)));
        }
        let meta = format!(
            "{type_line}\n**File:** {} (lines {}–{})\n",
            inline_code(&pou.file_path),
            pou.start_line,
            pou.end_line.unwrap_or(pou.start_line)
        );
        let calls = if outgoing.is_empty() {
            "_No outgoing calls._".to_owned()
        } else {
            let links = sorted_unique(
                outgoing
                    .iter()
                    .filter_map(|edge| mapping.link_id(&edge.to_id))
                    .map(str::to_owned),
            );
            format!(
                "Outgoing CALLS ({}) from {}:\n\n{}",
                outgoing.len(),
                mapping.page(&PageKind::Pou.key(&pou.id))?.link,
                links.join("\n")
            )
        };
        let called_by = if incoming.is_empty() {
            "_Nothing calls this POU yet._".to_owned()
        } else {
            let links = sorted_unique(
                incoming
                    .iter()
                    .filter_map(|edge| mapping.link_id(&edge.from_id))
                    .map(str::to_owned),
            );
            format!(
                "Incoming CALLS ({}):\n\n{}",
                incoming.len(),
                links.join("\n")
            )
        };
        let source = self.excerpt(&pou.file_path, pou.start_line, pou.end_line);
        let source = code_block(
            "st",
            if source.is_empty() {
                format!("// source not available for {}", pou.name)
            } else {
                source
            },
        );
        Ok(PouPage {
            frontmatter,
            name: plain_label(&pou.name),
            meta,
            variables: variable_table(&variables),
            calls,
            called_by,
            source,
        }
        .render()?)
    }

    fn render_type(&self, entity: &TypeRow, mapping: &PageMapping) -> Result<String, ExportError> {
        let definition: Definition = entity
            .definition
            .as_deref()
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        let fields = definition.fields.as_deref().unwrap_or_default();
        let values = definition.values.as_deref().unwrap_or_default();
        let used_by: Vec<_> = self
            .indexes
            .type_usages
            .get(&entity.id)
            .into_iter()
            .flatten()
            .map(|index| &self.graph.relationships[*index])
            .filter_map(|edge| mapping.link_id(&edge.from_id))
            .map(|link| format!("- {link}"))
            .collect();
        let field_count = definition
            .fields
            .as_ref()
            .map(Vec::len)
            .or_else(|| definition.values.as_ref().map(Vec::len))
            .unwrap_or_default();
        let frontmatter = frontmatter(
            &entity.name,
            &entity.type_kind,
            &entity.file_path,
            entity.start_line,
            entity.end_line,
            field_count,
            0,
            used_by.len(),
            &[entity.type_kind.to_lowercase(), "type".to_owned()],
        )?;
        let meta = format!(
            "**Kind:** {}\n**File:** {} (lines {}–{})\n",
            plain_label(&entity.type_kind),
            inline_code(&entity.file_path),
            entity.start_line,
            entity.end_line.unwrap_or(entity.start_line)
        );
        let definition = if entity.type_kind == "ENUM" && !values.is_empty() {
            format!(
                "**Enum values ({}):**\n\n{}",
                values.len(),
                values
                    .iter()
                    .map(|value| format!("- {}", inline_code(value)))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        } else if !fields.is_empty() {
            let rows = fields
                .iter()
                .map(|field| {
                    format!(
                        "| {} | {} |",
                        inline_code(&field.name),
                        inline_code(&field.field_type)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "**Fields ({}):**\n\n| Field | Type |\n| --- | --- |\n{rows}",
                fields.len()
            )
        } else if let Some(raw) = entity.definition.as_ref().filter(|value| !value.is_empty()) {
            code_block("", raw.clone())
        } else {
            "_No definition recorded._".to_owned()
        };
        let used_by = if used_by.is_empty() {
            "_No usages recorded._".to_owned()
        } else {
            sorted(used_by).join("\n")
        };
        let source = self.excerpt(&entity.file_path, entity.start_line, entity.end_line);
        let source = code_block(
            "st",
            if source.is_empty() {
                format!("// source not available for {}", entity.name)
            } else {
                source
            },
        );
        Ok(TypePage {
            frontmatter,
            name: plain_label(&entity.name),
            meta,
            definition,
            used_by,
            source,
        }
        .render()?)
    }

    fn render_index(
        &self,
        mapping: &PageMapping,
        include_mermaid: bool,
    ) -> Result<String, ExportError> {
        let mut sections = Vec::new();
        for (kind, heading) in [
            ("PROGRAM", "Programs"),
            ("FUNCTION_BLOCK", "Function Blocks"),
            ("FUNCTION", "Functions"),
            ("METHOD", "Methods"),
        ] {
            let links = self
                .graph
                .pous
                .iter()
                .filter(|pou| pou.pou_type == kind)
                .filter_map(|pou| mapping.link_id(&pou.id))
                .map(|link| format!("- {link}"))
                .collect();
            sections.push(format!("## {heading}\n\n{}", link_list(links)));
        }
        let other: Vec<_> = self
            .graph
            .pous
            .iter()
            .filter(|pou| {
                !matches!(
                    pou.pou_type.as_str(),
                    "PROGRAM" | "FUNCTION_BLOCK" | "FUNCTION" | "METHOD"
                )
            })
            .filter_map(|pou| {
                mapping
                    .link_id(&pou.id)
                    .map(|link| format!("- {link} ({})", markdown_label(&pou.pou_type)))
            })
            .collect();
        if !other.is_empty() {
            sections.push(format!("## Other POUs\n\n{}", link_list(other)));
        }
        let types = self
            .graph
            .types
            .iter()
            .filter_map(|entity| {
                mapping
                    .link_id(&entity.id)
                    .map(|link| format!("- {link} ({})", markdown_label(&entity.type_kind)))
            })
            .collect();
        sections.push(format!("## Types\n\n{}", link_list(types)));
        if include_mermaid {
            sections.push(format!("## Graph\n\n{}", self.mermaid()));
        }
        Ok(IndexPage {
            pou_count: self.graph.pous.len(),
            type_count: self.graph.types.len(),
            sections: sections.join("\n"),
        }
        .render()?)
    }

    fn mermaid(&self) -> String {
        let mut names = BTreeMap::new();
        let mut counts = BTreeMap::<String, usize>::new();
        for pou in &self.graph.pous {
            let name: String = pou
                .name
                .encode_utf16()
                .map(|unit| {
                    u8::try_from(unit)
                        .ok()
                        .filter(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                        .map_or('_', char::from)
                })
                .collect();
            *counts.entry(name.clone()).or_default() += 1;
            names.insert(pou.id.as_str(), name);
        }
        for (id, name) in &mut names {
            if name.is_empty() || counts.get(name).is_some_and(|count| *count > 1) {
                name.push('_');
                name.push_str(&hash_bytes(id.as_bytes()));
            }
        }
        let calls: Vec<_> = self
            .graph
            .pous
            .iter()
            .flat_map(|pou| self.indexes.outgoing.get(&pou.id).into_iter().flatten())
            .map(|index| &self.graph.relationships[*index])
            .filter_map(|edge| {
                Some(format!(
                    "  {} --> {}",
                    names.get(edge.from_id.as_str())?,
                    names.get(edge.to_id.as_str())?
                ))
            })
            .take(200)
            .collect();
        if calls.is_empty() {
            "```mermaid\ngraph LR\n  empty[No CALLS relationships]\n```".to_owned()
        } else {
            format!("```mermaid\ngraph LR\n{}\n```", calls.join("\n"))
        }
    }
}

#[derive(Template)]
#[template(
    source = "{{ frontmatter }}\n\n# {{ name }}\n\n{{ meta }}\n## Variables\n\n{{ variables }}\n## Calls\n\n{{ calls }}\n## Called by\n\n{{ called_by }}\n## Source\n\n{{ source }}\n",
    ext = "md",
    escape = "none"
)]
struct PouPage {
    frontmatter: String,
    name: String,
    meta: String,
    variables: String,
    calls: String,
    called_by: String,
    source: String,
}

#[derive(Template)]
#[template(
    source = "{{ frontmatter }}\n\n# {{ name }}\n\n{{ meta }}\n## Definition\n\n{{ definition }}\n## Used by\n\n{{ used_by }}\n## Source\n\n{{ source }}\n",
    ext = "md",
    escape = "none"
)]
struct TypePage {
    frontmatter: String,
    name: String,
    meta: String,
    definition: String,
    used_by: String,
    source: String,
}

#[derive(Template)]
#[template(
    source = "---\ntype: \"INDEX\"\nschema_version: 2\npou_count: {{ pou_count }}\ntype_count: {{ type_count }}\n---\n\n# ST-Graph Index\n\nTotal: **{{ pou_count }}** POUs, **{{ type_count }}** types.\n\n{{ sections }}\n",
    ext = "md",
    escape = "none"
)]
struct IndexPage {
    pou_count: usize,
    type_count: usize,
    sections: String,
}

#[derive(Default, Deserialize)]
struct Definition {
    values: Option<Vec<String>>,
    fields: Option<Vec<DefinitionField>>,
}

#[derive(Deserialize)]
struct DefinitionField {
    name: String,
    #[serde(rename = "type")]
    field_type: String,
}

#[allow(clippy::too_many_arguments)]
fn frontmatter(
    name: &str,
    kind: &str,
    file: &str,
    start: i64,
    end: Option<i64>,
    variables: usize,
    dependencies: usize,
    dependents: usize,
    tags: &[String],
) -> Result<String, ExportError> {
    Ok(format!(
        "---\nname: {}\ntype: {}\nfile: {}\nstart_line: {start}\nend_line: {}\nvariable_count: {variables}\ndependencies_count: {dependencies}\ndependents_count: {dependents}\ntags: [{}]\nschema_version: 2\n---",
        serde_json::to_string(name)?,
        serde_json::to_string(kind)?,
        serde_json::to_string(file)?,
        end.unwrap_or(0),
        tags.iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()?
            .join(", ")
    ))
}

fn variable_table(variables: &[&VariableRow]) -> String {
    if variables.is_empty() {
        return "_No variables._".to_owned();
    }
    let rows = variables
        .iter()
        .map(|value| {
            format!(
                "| {} | {} | {} | {} | {} |",
                plain_label(&value.direction),
                inline_code(&value.name),
                inline_code(&value.var_type),
                plain_label(value.default_value.as_deref().unwrap_or_default()),
                value
                    .start_line
                    .map(|line| line.to_string())
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("| Direction | Name | Type | Default | Line |\n| --- | --- | --- | --- | --- |\n{rows}")
}

fn inline_code(value: &str) -> String {
    let value = value.replace('|', "\\|").replace(['\r', '\n'], " ");
    let width = value
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
        + 1;
    let fence = "`".repeat(width);
    if value.starts_with(['`', ' ']) || value.ends_with(['`', ' ']) {
        format!("{fence} {value} {fence}")
    } else {
        format!("{fence}{value}{fence}")
    }
}

fn plain_label(value: &str) -> String {
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b' '))
    {
        value.to_owned()
    } else {
        markdown_label(value)
    }
}

fn code_block(language: &str, body: String) -> String {
    let width = (body
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
        + 1)
    .max(3);
    let fence = "`".repeat(width);
    format!("{fence}{language}\n{body}\n{fence}")
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    values
}

fn sorted_unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut values = sorted(values.into_iter().collect());
    values.dedup();
    values
}

fn link_list(links: Vec<String>) -> String {
    if links.is_empty() {
        "_None._".to_owned()
    } else {
        sorted(links).join("\n")
    }
}
