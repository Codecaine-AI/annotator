//! The microphone as a speech source: the chosen input (`crate::mic`), else the macOS default,
//! at 16 kHz mono, read in pieces as it is heard. A mode takes each new piece and decides what
//! reaches its `Stream` (Dictate drops the pieces of a pause).

use std::sync::{Arc, Mutex};

/// An open microphone. Dropping it closes the microphone.
pub struct Mic {
    recorder: crate::audio::AudioRecorder,
    buffer: Arc<Mutex<Vec<f32>>>,
    cursor: Cursor,
}

impl Mic {
    pub fn open() -> anyhow::Result<Self> {
        let recorder = crate::audio::AudioRecorder::for_speech()?;
        let buffer = recorder.buffer();
        Ok(Self {
            recorder,
            buffer,
            cursor: Cursor::default(),
        })
    }

    /// The samples heard since the last call.
    pub fn take_new(&mut self) -> Vec<f32> {
        let buffer = self
            .buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.cursor.take(&buffer).to_vec()
    }

    /// Closes the microphone.
    pub fn close(self) {
        let _ = self.recorder.stop();
    }
}

/// How far a growing buffer has been read.
#[derive(Debug, Default)]
pub struct Cursor {
    read: usize,
}

impl Cursor {
    /// What `buffer` holds past the last read. A buffer that shrank (taken by a stop) starts
    /// again from its start.
    pub fn take<'a>(&mut self, buffer: &'a [f32]) -> &'a [f32] {
        if buffer.len() < self.read {
            self.read = 0;
        }
        let new = &buffer[self.read..];
        self.read = buffer.len();
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sample_is_read_once_in_order() {
        let mut cursor = Cursor::default();
        let mut buffer = vec![1.0, 2.0];
        assert_eq!(cursor.take(&buffer), [1.0, 2.0]);
        assert_eq!(cursor.take(&buffer), [] as [f32; 0]);
        buffer.extend([3.0, 4.0, 5.0]);
        assert_eq!(cursor.take(&buffer), [3.0, 4.0, 5.0]);
        assert_eq!(cursor.take(&[9.0]), [9.0], "a buffer that was emptied");
    }
}
