//! A spoken request: a recording another program is still writing (the GNOME
//! add-on's, while the talk keys are held), sent to the brain as it grows.

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Half a second of PCM16 at 24 kHz, mono: the most one message carries.
const CHUNK: usize = 24_000;

/// Raw PCM16, 24 kHz, mono, no header.
pub struct Voice {
    path: PathBuf,
    file: Option<File>,
    ended: Arc<AtomicBool>,
    odd: Option<u8>,
    heard: bool,
}

impl Voice {
    /// The recording at `path`, complete once `held` ends (the launcher
    /// closes stdin when the talk keys are let go).
    pub fn follow(path: PathBuf, mut held: impl Read + Send + 'static) -> Voice {
        let ended = Arc::new(AtomicBool::new(false));
        let done = ended.clone();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut held, &mut std::io::sink());
            done.store(true, Ordering::Release);
        });
        Voice {
            path,
            file: None,
            ended,
            odd: None,
            heard: false,
        }
    }

    /// What was recorded since the last call (empty: nothing yet), or None at
    /// the end. An error when nothing was recorded at all.
    pub fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, String> {
        // Read first: what was written before the end is still sent.
        let ended = self.ended.load(Ordering::Acquire);
        if self.file.is_none()
            && let Ok(file) = File::open(&self.path)
        {
            // Only this run reads it: nothing stays behind, also after a crash.
            let _ = std::fs::remove_file(&self.path);
            self.file = Some(file);
        }
        let mut pcm: Vec<u8> = self.odd.take().into_iter().collect();
        if let Some(file) = &mut self.file {
            file.take(CHUNK as u64)
                .read_to_end(&mut pcm)
                .map_err(|e| format!("cannot read the recording: {e}"))?;
        }
        if pcm.len() % 2 == 1 {
            self.odd = pcm.pop();
        }
        self.heard |= !pcm.is_empty();
        match (pcm.is_empty() && ended, self.heard) {
            (false, _) => Ok(Some(pcm)),
            (true, true) => Ok(None),
            (true, false) => Err("no sound was recorded: check the microphone in Settings > Sound".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::mpsc::{Receiver, Sender, channel};

    /// Reads nothing until its sender is dropped, as an open stdin does.
    struct Held(Receiver<()>);
    impl Read for Held {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    fn recording(name: &str) -> (PathBuf, Voice, Sender<()>) {
        let path = std::env::temp_dir().join(format!("freefall-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (keys, held) = channel();
        let voice = Voice::follow(path.clone(), Held(held));
        (path, voice, keys)
    }

    fn rest(voice: &mut Voice) -> Result<Vec<u8>, String> {
        let mut all = Vec::new();
        while let Some(pcm) = voice.next_chunk()? {
            assert!(pcm.len() <= CHUNK + 1 && pcm.len() % 2 == 0);
            all.extend(pcm);
        }
        Ok(all)
    }

    #[test]
    fn a_growing_recording_is_sent_whole_and_left_nowhere() {
        let (path, mut voice, keys) = recording("grows");
        assert_eq!(voice.next_chunk(), Ok(Some(vec![])), "the recorder has not started");
        let mut file = File::create(&path).unwrap();
        file.write_all(&[1, 2, 3]).unwrap();
        assert_eq!(voice.next_chunk(), Ok(Some(vec![1, 2])), "whole samples only");
        assert!(!path.exists());
        assert_eq!(voice.next_chunk(), Ok(Some(vec![])), "still talking");
        file.write_all(&[4]).unwrap();
        file.write_all(&vec![7; CHUNK * 2]).unwrap();
        drop(keys);
        let all = rest(&mut voice).unwrap();
        assert_eq!((all.len(), &all[..2]), (CHUNK * 2 + 2, &[3, 4][..]));
    }

    #[test]
    fn a_silent_microphone_is_named() {
        let (_, mut voice, keys) = recording("silent");
        drop(keys);
        assert!(rest(&mut voice).unwrap_err().contains("microphone"));
    }
}
