use std::fmt;

use crate::source::{SourceSnapshot, Utf16Position};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityId(pub String);

impl EntityId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for EntityId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for EntityId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl AsRef<str> for EntityId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceRange {
    pub start: Utf16Position,
    pub end: Utf16Position,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub kind: u32,
    pub range: Option<SourceRange>,
    pub selection_range: Option<SourceRange>,
    pub location_range: Option<SourceRange>,
    pub detail: Option<String>,
    pub container_name: Option<String>,
    pub children: Vec<Symbol>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EntityKind {
    FunctionBlock,
    Program,
    Method,
    Function,
    Type,
    Enum,
    EnumMember,
    Variable,
    Interface,
    Property,
}

impl EntityKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FunctionBlock => "FUNCTION_BLOCK",
            Self::Program => "PROGRAM",
            Self::Method => "METHOD",
            Self::Function => "FUNCTION",
            Self::Type => "TYPE",
            Self::Enum => "ENUM",
            Self::EnumMember => "ENUM_MEMBER",
            Self::Variable => "VARIABLE",
            Self::Interface => "INTERFACE",
            Self::Property => "PROPERTY",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableDirection {
    Input,
    Output,
    InOut,
    Temp,
    Global,
    External,
    Constant,
    Local,
}

impl VariableDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Input => "VAR_INPUT",
            Self::Output => "VAR_OUTPUT",
            Self::InOut => "VAR_IN_OUT",
            Self::Temp => "VAR_TEMP",
            Self::Global => "VAR_GLOBAL",
            Self::External => "VAR_EXTERNAL",
            Self::Constant => "VAR_CONSTANT",
            Self::Local => "VAR",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationKind {
    Contains,
    UsesType,
    Calls,
    Extends,
    Implements,
    References,
}

impl RelationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "CONTAINS",
            Self::UsesType => "USES_TYPE",
            Self::Calls => "CALLS",
            Self::Extends => "EXTENDS",
            Self::Implements => "IMPLEMENTS",
            Self::References => "REFERENCES",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetKind {
    Pou,
    Type,
    Any,
}

impl TargetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pou => "pou",
            Self::Type => "type",
            Self::Any => "any",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferenceContext {
    LspCallHierarchy,
    SourceCandidate,
}

impl ReferenceContext {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LspCallHierarchy => "lsp_callHierarchy",
            Self::SourceCandidate => "source_candidate",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PouDefinition {
    pub id: EntityId,
    pub name: String,
    pub pou_type: EntityKind,
    pub file_path: String,
    pub start_line: u32,
    pub end_line: Option<u32>,
    pub namespace: Option<String>,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeDefinition {
    pub id: EntityId,
    pub name: String,
    pub type_kind: EntityKind,
    pub file_path: String,
    pub start_line: u32,
    pub end_line: Option<u32>,
    pub definition: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableDeclaration {
    pub id: EntityId,
    pub pou_id: EntityId,
    pub name: String,
    pub direction: VariableDirection,
    pub var_type: String,
    pub default_value: Option<String>,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableList {
    pub id: EntityId,
    pub file_path: String,
    pub name: String,
    pub direction: VariableDirection,
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeField {
    pub id: EntityId,
    pub type_id: EntityId,
    pub name: String,
    pub field_type: String,
    pub default_value: Option<String>,
    pub start_line: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relationship {
    pub id: EntityId,
    pub from_id: EntityId,
    pub to_id: EntityId,
    pub relation_type: RelationKind,
    pub file_path: String,
    pub line: Option<u32>,
    pub context: Option<ReferenceContext>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SymbolicReference {
    pub id: EntityId,
    pub from_id: EntityId,
    pub target_name: String,
    pub target_kind: TargetKind,
    pub target_file: Option<String>,
    pub relation_type: RelationKind,
    pub file_path: String,
    pub line: Option<u32>,
    pub context: Option<ReferenceContext>,
}

#[derive(Clone, Debug)]
pub struct FileFacts {
    pub file_path: String,
    pub source: SourceSnapshot,
    pub pous: Vec<PouDefinition>,
    pub variables: Vec<VariableDeclaration>,
    pub types: Vec<TypeDefinition>,
    pub variable_lists: Vec<VariableList>,
    pub fields: Vec<TypeField>,
    pub relationships: Vec<Relationship>,
    pub references: Vec<SymbolicReference>,
}

impl FileFacts {
    pub fn entity_count(&self) -> usize {
        self.pous.len() + self.variables.len() + self.types.len()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemanticCall {
    pub caller_id: EntityId,
    pub target_name: Option<String>,
    pub target_file: Option<String>,
    pub ranges: Vec<SourceRange>,
}
