//! Reads a source tree without following links or running anything in it.

use crate::lang::{self, Lang};
use crate::model::FileFacts;
use std::io;
use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub struct SourceFile {
    pub path: String,
    pub lang: Lang,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Tree {
    pub files: Vec<SourceFile>,
    /// (directory of the manifest, crate name with `-` replaced), for Rust paths.
    pub crates: Vec<(String, String)>,
    pub skipped_large: Vec<String>,
}

pub fn load(root: &Path) -> io::Result<Tree> {
    let mut tree = Tree::default();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !name.starts_with('.') && !matches!(name.as_str(), "target" | "node_modules") {
                    dirs.push(path);
                }
            } else if kind.is_file() {
                if name == "Cargo.toml" {
                    if let Some(krate) =
                        crate_name(&std::fs::read_to_string(entry.path()).unwrap_or_default())
                    {
                        tree.crates.push((dir.clone(), krate));
                    }
                } else if let Some(lang) = Lang::from_path(&path) {
                    if entry.metadata()?.len() > MAX_FILE_BYTES {
                        tree.skipped_large.push(path);
                    } else {
                        tree.files.push(SourceFile {
                            bytes: std::fs::read(entry.path())?,
                            path,
                            lang,
                        });
                    }
                }
            }
        }
    }
    // Directory order differs between filesystems; output must not.
    tree.files.sort_by(|a, b| a.path.cmp(&b.path));
    tree.crates.sort();
    Ok(tree)
}

fn crate_name(manifest: &str) -> Option<String> {
    let package = manifest
        .split("\n[")
        .find(|s| s.starts_with("package]") || s.starts_with("[package]"))?;
    package.lines().find_map(|l| {
        let value = l.strip_prefix("name")?.trim_start().strip_prefix('=')?;
        Some(value.trim().trim_matches('"').replace('-', "_"))
    })
}

pub fn parse_one(file: &SourceFile) -> FileFacts {
    let tree = file
        .lang
        .parser()
        .parse(&file.bytes, None)
        .expect("parsing has no timeout set");
    lang::extract(file.lang, &file.path, &file.bytes, &tree)
}
