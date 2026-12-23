//! A project held in memory.

// Each test file that uses this uses its own part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use zexplore_syntax::facts::FileFacts;
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::resolve::Project;

pub struct Memory {
    /// The order in which the paths are given.
    pub order: Vec<String>,
    pub facts: BTreeMap<String, FileFacts>,
    pub sources: BTreeMap<String, Vec<u8>>,
}

impl Memory {
    pub fn read(files: &[(String, Vec<u8>)]) -> Memory {
        let mut memory = Memory {
            order: Vec::new(),
            facts: BTreeMap::new(),
            sources: files.iter().cloned().collect(),
        };
        for (path, source) in files {
            if let Some(grammar) = Grammar::from_path(path) {
                memory.order.push(path.clone());
                memory.facts.insert(path.clone(), extract(grammar, source));
            }
        }
        memory
    }

    pub fn of(files: &[(&str, &str)]) -> Memory {
        let files: Vec<_> = files
            .iter()
            .map(|(p, s)| (p.to_string(), s.as_bytes().to_vec()))
            .collect();
        Memory::read(&files)
    }
}

impl Project for Memory {
    fn paths(&self) -> Vec<String> {
        self.order.clone()
    }

    fn facts(&self, path: &str) -> Option<&FileFacts> {
        self.facts.get(path)
    }

    fn config(&self, path: &str) -> Option<&[u8]> {
        self.sources.get(path).map(Vec::as_slice)
    }
}

/// Every file below `root`, by its path from there with `/`.
pub fn files_below(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut queue = vec![root.to_path_buf()];
    while let Some(dir) = queue.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                queue.push(path);
            } else {
                let parts: Vec<_> = path
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_str().unwrap())
                    .collect();
                found.push((parts.join("/"), std::fs::read(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}
