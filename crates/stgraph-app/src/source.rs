use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use stgraph_core::source::SourceSnapshot;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SourceReadError {
    #[error("cannot read source {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("source {path} is not a regular file")]
    NotRegularFile { path: PathBuf },
    #[error("source {path} exceeds the {max_raw_bytes}-byte input limit")]
    TooLarge { path: PathBuf, max_raw_bytes: usize },
}

pub fn read_source_snapshot(
    path: &Path,
    max_raw_bytes: usize,
) -> Result<SourceSnapshot, SourceReadError> {
    let io_error = |source| SourceReadError::Io {
        path: path.to_owned(),
        source,
    };
    let mut file = File::open(path).map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() {
        return Err(SourceReadError::NotRegularFile {
            path: path.to_owned(),
        });
    }
    if metadata.len() > max_raw_bytes as u64 {
        return Err(SourceReadError::TooLarge {
            path: path.to_owned(),
            max_raw_bytes,
        });
    }
    read_bounded(&mut file, path, max_raw_bytes).map(SourceSnapshot::from_utf8_bytes)
}

fn read_bounded(
    reader: &mut impl Read,
    path: &Path,
    max_raw_bytes: usize,
) -> Result<Vec<u8>, SourceReadError> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 64 * 1024];
    loop {
        let remaining = max_raw_bytes - bytes.len();
        let requested = chunk.len().min(remaining.saturating_add(1));
        let count = match reader.read(&mut chunk[..requested]) {
            Ok(0) => return Ok(bytes),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(source) => {
                return Err(SourceReadError::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        if count > remaining {
            return Err(SourceReadError::TooLarge {
                path: path.to_owned(),
                max_raw_bytes,
            });
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn byte_limit_is_enforced_by_reads_without_trusting_file_metadata() {
        let path = Path::new("growing.st");
        let mut reader = Cursor::new(b"abcde");
        assert!(matches!(
            read_bounded(&mut reader, path, 3),
            Err(SourceReadError::TooLarge {
                max_raw_bytes: 3,
                ..
            })
        ));
        assert_eq!(reader.position(), 4);
        assert_eq!(
            read_bounded(&mut Cursor::new(b"abc"), path, 3).unwrap(),
            b"abc"
        );
        assert_eq!(read_bounded(&mut Cursor::new(b""), path, 0).unwrap(), b"");
        assert!(matches!(
            read_bounded(&mut Cursor::new(b"a"), path, 0),
            Err(SourceReadError::TooLarge { .. })
        ));
    }

    #[test]
    fn failed_partial_read_never_yields_a_source_revision() {
        struct FailingReader(bool);

        impl Read for FailingReader {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                if self.0 {
                    Err(io::Error::other("injected read failure"))
                } else {
                    output[0] = b'a';
                    self.0 = true;
                    Ok(1)
                }
            }
        }

        assert!(matches!(
            read_bounded(&mut FailingReader(false), Path::new("partial.st"), 1024),
            Err(SourceReadError::Io { .. })
        ));
    }
}
