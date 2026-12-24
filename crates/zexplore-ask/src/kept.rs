//! The answers that a run has so far, so that one that was stopped can go on.
//!
//! They are only good for the same program and the same files. So the first line holds the digests
//! of both, and a run refuses to go on if one of them is another.
use crate::{Result, sha256};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

const NAME: &str = "answers.jsonl";
/// Is locked while a run uses the folder. A file of its own, because on Windows nobody else can read
/// a locked one.
const LOCK: &str = "answers.lock";
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Kept {
    file: File,
    lock: File,
    /// The first line of the file, if it has one.
    from: Option<Value>,
    blocks: BTreeMap<(String, u64), Vec<Value>>,
    /// The number of questions in each.
    size: usize,
}

/// Closing the file is not enough. A `git` that another thread is just starting has it open too for
/// a moment, and with it the lock.
impl Drop for Kept {
    fn drop(&mut self) {
        // If this fails, the end of the process frees it.
        _ = self.lock.unlock();
    }
}

impl Kept {
    /// Opens what an earlier run left in the work folder, or begins. Holds the folder until the
    /// end, so that no second run writes there.
    pub fn open(work: &Path, indexes: &[&str], size: usize) -> Result<Kept> {
        let path = work.join(NAME);
        if !path.exists() && indexes.iter().any(|index| work.join(index).exists()) {
            return Err("the work folder is not empty".into());
        }
        let failed = |e: std::io::Error| format!("the kept answers: {e}");
        let mut options = File::options();
        let options = options.read(true).write(true).create(true);
        let lock = options.open(work.join(LOCK)).map_err(failed)?;
        // A run that was just killed, or a program that it was starting, can be there a little
        // longer.
        let start = Instant::now();
        while lock.try_lock().is_err() {
            if start.elapsed() > PATIENCE {
                return Err("another run is using this work folder".into());
            }
            std::thread::sleep(PATIENCE / 40);
        }
        let mut file = options.open(&path).map_err(failed)?;
        // An index takes seconds, and the last one may be half written.
        for index in indexes.iter().map(|index| work.join(index)) {
            if index.exists() {
                std::fs::remove_dir_all(index).map_err(failed)?;
            }
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(failed)?;
        // The run may have stopped in the middle of a line.
        let whole = bytes
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        file.set_len(whole as u64).map_err(failed)?;
        file.seek(SeekFrom::End(0)).map_err(failed)?;
        let damaged = "the kept answers are damaged. Begin again with an empty work folder";
        let lines = bytes[..whole].split_inclusive(|b| *b == b'\n');
        let mut lines = lines.map(serde_json::from_slice::<Value>);
        let from = lines.next().transpose().map_err(|_| damaged)?;
        let mut blocks = BTreeMap::new();
        for line in lines {
            let mut line = line.map_err(|_| damaged)?;
            let Value::Array(answers) = line["answers"].take() else {
                return Err(damaged.into());
            };
            let (part, first) = (line["part"].as_str(), line["first"].as_u64());
            let (part, first) = part.zip(first).ok_or(damaged)?;
            blocks.insert((part.to_string(), first), answers);
        }
        Ok(Kept {
            file,
            lock,
            from,
            blocks,
            size,
        })
    }

    /// Ties the answers to this program and to these files.
    pub fn belongs_to(&mut self, files: &str) -> Result<()> {
        let program = std::env::current_exe().and_then(std::fs::read);
        let program = program.map_err(|e| format!("the program itself: {e}"))?;
        let own = json!({"program": sha256(&program), "files": files});
        let Some(from) = &self.from else {
            return self.add(&own);
        };
        for (key, what) in [
            ("program", "with another program"),
            ("files", "from other files"),
        ] {
            if from[key] != own[key] {
                return Err(format!(
                    "the kept answers were made {what}. Begin again with an empty work folder"
                ));
            }
        }
        Ok(())
    }

    fn add(&mut self, line: &Value) -> Result<()> {
        let written = self.file.write_all(format!("{line}\n").as_bytes());
        let written = written.and_then(|()| self.file.sync_data());
        written.map_err(|e| format!("the kept answers: {e}"))
    }

    /// The answers to `count` questions, block by block. `ask` gets those that are not there yet.
    /// Says how far it is, in numbers only.
    pub fn all(
        &mut self,
        part: &str,
        count: usize,
        ask: impl Fn(Range<usize>) -> Result<Vec<Value>>,
    ) -> Result<Vec<Value>> {
        let mut all = Vec::with_capacity(count);
        for first in (0..count).step_by(self.size) {
            let block = first..(first + self.size).min(count);
            let size = block.len();
            let answers = match self.blocks.remove(&(part.to_string(), first as u64)) {
                Some(answers) => answers,
                None => {
                    let answers = ask(block)?;
                    self.add(&json!({"part": part, "first": first, "answers": answers}))?;
                    eprintln!("{part}: {} of {count}", first + size);
                    answers
                }
            };
            if answers.len() != size {
                return Err("a block of answers has another size than its questions".into());
            }
            all.extend(answers);
        }
        Ok(all)
    }
}
