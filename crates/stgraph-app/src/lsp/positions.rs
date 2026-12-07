use lsp_types::Position;
use stgraph_core::source::{Utf16LineIndex, Utf16Position};

pub use stgraph_core::source::PositionError;

pub struct SourcePositions<'a> {
    index: Utf16LineIndex<'a>,
}

impl<'a> SourcePositions<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            index: Utf16LineIndex::new(source),
        }
    }

    pub fn byte_offset(&self, position: Position) -> Result<usize, PositionError> {
        self.index.byte_offset(Utf16Position {
            line: position.line,
            character: position.character,
        })
    }

    pub fn position(&self, offset: usize) -> Result<Position, PositionError> {
        let position = self.index.position(offset)?;
        Ok(Position::new(position.line, position.character))
    }
}
