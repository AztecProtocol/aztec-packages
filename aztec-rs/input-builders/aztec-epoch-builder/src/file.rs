//! Reads an input file back as the frames of an epoch program, as the zkVM's host maps it: each
//! frame is its length as 8 little-endian bytes, then its bytes, padded with zeros to a multiple
//! of 8.

use std::fs;
use std::path::Path;

use aztec_epoch::input::Frames;

/// The frames of an input file, each readable as bytes or, when its length is whole words, as
/// words.
pub struct FileFrames {
    frames: Vec<(Vec<u8>, Option<Vec<u64>>)>,
}

impl FileFrames {
    /// The frames of the input file at `path`.
    pub fn read(path: &Path) -> Result<FileFrames, String> {
        let file = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        FileFrames::parse(&file).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The frames of an input file's bytes.
    pub fn parse(file: &[u8]) -> Result<FileFrames, String> {
        let mut frames = Vec::new();
        let mut rest = file;
        while !rest.is_empty() {
            let (length, tail) = rest.split_first_chunk::<8>().ok_or("a truncated frame length")?;
            let length = usize::try_from(u64::from_le_bytes(*length))
                .map_err(|_| "a frame too long".to_string())?;
            let padded = length.next_multiple_of(8);
            let body = tail.get(..padded).ok_or("a truncated frame")?;
            let bytes = body[..length].to_vec();
            let words = (length % 8 == 0).then(|| {
                bytes
                    .chunks_exact(8)
                    .map(|w| u64::from_le_bytes(w.try_into().unwrap_or_default()))
                    .collect()
            });
            frames.push((bytes, words));
            rest = &tail[padded..];
        }
        Ok(FileFrames { frames })
    }

    /// The number of frames.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether there are no frames.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Changes word `word` of frame `frame`, for tests that tamper with an input.
    pub fn set_word(&mut self, frame: usize, word: usize, value: u64) -> bool {
        match self.frames.get_mut(frame) {
            Some((bytes, Some(words))) if word < words.len() => {
                words[word] = value;
                bytes[word * 8..word * 8 + 8].copy_from_slice(&value.to_le_bytes());
                true
            }
            _ => false,
        }
    }
}

/// A cursor over [`FileFrames`], which the epoch program reads its input from.
pub struct FileReader<'a> {
    frames: &'a FileFrames,
    next: usize,
}

impl FileFrames {
    /// A reader at the first frame.
    pub fn reader(&self) -> FileReader<'_> {
        FileReader { frames: self, next: 0 }
    }
}

impl<'a> Frames<'a> for FileReader<'a> {
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let frame = self.frames.frames.get(self.next)?;
        self.next += 1;
        Some(&frame.0)
    }

    fn words(&mut self) -> Option<&'a [u64]> {
        let frame = self.frames.frames.get(self.next)?;
        self.next += 1;
        frame.1.as_deref()
    }
}
