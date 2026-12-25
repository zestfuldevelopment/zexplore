//! Times how the files of one checkout are resolved.
//! `cargo run --release -p zexplore-syntax --example resolve_time -- <dir> <threads> <rounds>`
//! With `rows` in place of the rounds it prints every row, to compare two builds.
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::Instant;
use zexplore_syntax::facts::FileFacts;
use zexplore_syntax::lang::{Grammar, extract_all};
use zexplore_syntax::resolve::{Project, resolve_on};

struct Memory {
    facts: BTreeMap<String, FileFacts>,
    settings: BTreeMap<String, Vec<u8>>,
}

impl Project for Memory {
    fn paths(&self) -> Vec<String> {
        self.facts.keys().cloned().collect()
    }
    fn facts(&self, path: &str) -> Option<&FileFacts> {
        self.facts.get(path)
    }
    fn config(&self, path: &str) -> Option<&[u8]> {
        self.settings.get(path).map(Vec::as_slice)
    }
}

fn read(root: &Path) -> Memory {
    let (mut sources, mut settings) = (Vec::new(), BTreeMap::new());
    let mut queue = vec![root.to_path_buf()];
    while let Some(dir) = queue.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                queue.push(entry.path());
            } else if kind.is_file() {
                let path = entry.path();
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string();
                if let Some(grammar) = Grammar::from_path(&name) {
                    sources.push((name, grammar, std::fs::read(&path).unwrap()));
                } else if name.ends_with(".json") || name.ends_with("Cargo.toml") {
                    settings.insert(name, std::fs::read(&path).unwrap());
                }
            }
        }
    }
    let given: Vec<_> = sources.iter().map(|(_, g, s)| (*g, s.as_slice())).collect();
    let facts = extract_all(&given);
    let facts = sources.into_iter().map(|(p, ..)| p).zip(facts).collect();
    Memory { facts, settings }
}

fn load() -> String {
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    text.split(' ').take(3).collect::<Vec<_>>().join(" ")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, threads, rounds] = &args[..] else {
        panic!("<dir> <threads> <rounds>");
    };
    let project = read(Path::new(root));
    let threads: NonZeroUsize = threads.parse().expect("a number of threads");
    if rounds == "rows" {
        for (path, r) in resolve_on(&project, threads) {
            println!("{path} {:?}", r.producer);
            r.edges.iter().for_each(|e| println!("  {e:?}"));
            r.folders.iter().for_each(|f| println!("  {f:?}"));
            r.lookups.iter().for_each(|l| println!("  {l:?}"));
        }
        return;
    }
    let rounds: usize = rounds.parse().expect("a number of rounds");
    println!("load before: {}", load());
    let mut ms = Vec::new();
    let (mut edges, mut lookups) = (0, 0);
    for _ in 0..rounds {
        let start = Instant::now();
        let all = resolve_on(&project, threads);
        ms.push(start.elapsed().as_secs_f64() * 1000.0);
        edges = all.values().map(|r| r.edges.len()).sum::<usize>();
        lookups = all.values().map(|r| r.lookups.len()).sum::<usize>();
    }
    ms.sort_by(f64::total_cmp);
    println!(
        "{} files, {edges} edges, {lookups} keys: median {:.0} ms, min {:.0}, max {:.0}, {rounds} rounds",
        project.facts.len(),
        ms[ms.len() / 2],
        ms[0],
        ms[ms.len() - 1]
    );
    println!("load after: {}", load());
}
