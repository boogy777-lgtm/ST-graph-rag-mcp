use std::{fmt, sync::Arc};

use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SourceRevision([u8; 32]);

impl SourceRevision {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for SourceRevision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct SourceSnapshot {
    text: Arc<str>,
    revision: SourceRevision,
}

impl SourceSnapshot {
    pub fn from_utf8_bytes(bytes: Vec<u8>) -> Self {
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
        let revision = SourceRevision(Sha256::digest(text.as_bytes()).into());
        Self {
            text: Arc::from(text),
            revision,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn revision(&self) -> SourceRevision {
        self.revision
    }

    pub fn positions(&self) -> Utf16LineIndex<'_> {
        Utf16LineIndex::new(&self.text)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Utf16Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum PositionError {
    #[error("source position is outside the document")]
    OutOfBounds,
    #[error("source position splits a Unicode scalar")]
    SplitCharacter,
    #[error("source position exceeds the LSP u32 coordinate range")]
    CoordinateOverflow,
    #[error("source offset points inside a line ending")]
    InsideLineEnding,
}

#[derive(Clone, Debug)]
pub struct Utf16LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Utf16LineIndex<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut starts =
            Vec::with_capacity(memchr::memchr_iter(b'\n', text.as_bytes()).count() + 1);
        starts.push(0);
        starts.extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|offset| offset + 1));
        Self { text, starts }
    }

    pub fn byte_offset(&self, position: Utf16Position) -> Result<usize, PositionError> {
        let line = usize::try_from(position.line).map_err(|_| PositionError::OutOfBounds)?;
        let (start, end) = self.line_bounds(line)?;
        let offset =
            usize::try_from(position.character).map_err(|_| PositionError::CoordinateOverflow)?;
        if self.text.as_bytes()[start..end]
            .get(..offset)
            .is_some_and(<[u8]>::is_ascii)
        {
            return Ok(start + offset);
        }
        let mut units = 0_u32;
        for (offset, character) in self.text[start..end].char_indices() {
            if units == position.character {
                return Ok(start + offset);
            }
            units = units
                .checked_add(character.len_utf16() as u32)
                .ok_or(PositionError::CoordinateOverflow)?;
            if units > position.character {
                return Err(PositionError::SplitCharacter);
            }
        }
        if units == position.character {
            Ok(end)
        } else {
            Err(PositionError::OutOfBounds)
        }
    }

    pub fn position(&self, offset: usize) -> Result<Utf16Position, PositionError> {
        if offset > self.text.len() {
            return Err(PositionError::OutOfBounds);
        }
        if !self.text.is_char_boundary(offset) {
            return Err(PositionError::SplitCharacter);
        }
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        let (start, end) = self.line_bounds(line)?;
        if offset > end {
            return Err(PositionError::InsideLineEnding);
        }
        let prefix = &self.text[start..offset];
        let units = if prefix.is_ascii() {
            prefix.len()
        } else {
            prefix.encode_utf16().count()
        };
        Ok(Utf16Position {
            line: u32::try_from(line).map_err(|_| PositionError::CoordinateOverflow)?,
            character: u32::try_from(units).map_err(|_| PositionError::CoordinateOverflow)?,
        })
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn line_bounds(&self, line: usize) -> Result<(usize, usize), PositionError> {
        let start = *self.starts.get(line).ok_or(PositionError::OutOfBounds)?;
        let mut end = self.starts.get(line + 1).map_or(self.text.len(), |next| {
            let before_lf = next - 1;
            if before_lf > start && self.text.as_bytes()[before_lf - 1] == b'\r' {
                before_lf - 1
            } else {
                before_lf
            }
        });
        if end < start {
            end = start;
        }
        Ok((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_bom_cyrillic_non_bmp_and_crlf_have_exact_coordinates() {
        let text = "\u{feff}А😀Z\r\nб\n";
        let index = Utf16LineIndex::new(text);
        let expected = [
            (0, 0, 0),
            (3, 0, 1),
            (5, 0, 2),
            (9, 0, 4),
            (10, 0, 5),
            (12, 1, 0),
            (14, 1, 1),
            (15, 2, 0),
        ];
        for (offset, line, character) in expected {
            let position = Utf16Position { line, character };
            assert_eq!(index.byte_offset(position), Ok(offset));
            assert_eq!(index.position(offset), Ok(position));
        }
        assert_eq!(index.line_count(), 3);
        assert_eq!(index.position(11), Err(PositionError::InsideLineEnding));
        assert_eq!(index.position(6), Err(PositionError::SplitCharacter));
        assert_eq!(
            index.byte_offset(Utf16Position {
                line: 0,
                character: 3,
            }),
            Err(PositionError::SplitCharacter)
        );
    }

    #[test]
    fn invalid_positions_do_not_silently_clamp_or_panic() {
        let index = Utf16LineIndex::new("x\n");
        assert_eq!(index.position(3), Err(PositionError::OutOfBounds));
        assert_eq!(
            index.byte_offset(Utf16Position {
                line: 1,
                character: 1,
            }),
            Err(PositionError::OutOfBounds)
        );
        assert_eq!(
            index.byte_offset(Utf16Position {
                line: u32::MAX,
                character: 0,
            }),
            Err(PositionError::OutOfBounds)
        );
        assert_eq!(
            Utf16LineIndex::new("").position(0),
            Ok(Utf16Position {
                line: 0,
                character: 0,
            })
        );
    }

    #[test]
    fn every_representable_boundary_round_trips() {
        for text in ["", "a\n\n", "\r\n", "\r", "é\r\nЖ😀\n終", "a\nb"] {
            let index = Utf16LineIndex::new(text);
            for offset in 0..=text.len() {
                if let Ok(position) = index.position(offset) {
                    assert_eq!(index.byte_offset(position), Ok(offset), "{text:?}");
                }
            }
        }
    }
}
