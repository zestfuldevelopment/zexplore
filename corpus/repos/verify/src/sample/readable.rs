//! Which files zexplore can read, by name alone (EXP-ACC-005). The copy that
//! sample D asks about holds only these.
//!
//! The list is the one published in `docs/design/graph-semantics.md`, under
//! "Data files". It is repeated here because this crate uses nothing of the
//! engine. A test compares it with the document.

/// Languages with a parser: the language, and whether `<` may open an element.
pub fn grammar(path: &str) -> Option<(&'static str, bool)> {
    match path.rsplit_once('.')?.1 {
        "rs" => Some(("rust", false)),
        "ts" | "mts" | "cts" => Some(("typescript", false)),
        "tsx" => Some(("typescript", true)),
        "py" | "pyi" => Some(("python", false)),
        _ => None,
    }
}

const EXTENSIONS: &str = "csv dic gitkeep keep md rst stderr stdout tsv txt typed cfg ini geojson \
    json jsonc jsonl lock toml yaml yml svg xml bmp ds_store eot gif ico jpeg jpg otf png tif \
    tiff ttf webp woff woff2";

const NAMES: &str = "authors changelog codeowners contributing contributors readme .dockerignore \
    .eslintignore .git-blame-ignore-revs .gitattributes .gitignore .gitmodules .node-version \
    .npmignore .npmrc .nvmrc .prettierignore .python-version .coveragerc .editorconfig .flake8 \
    .prettierrc pipfile";

/// These can have a suffix, as in `LICENSE-MIT`.
const LICENCES: &str = "copying licence license notice";

pub fn readable(path: &str) -> bool {
    let has = |list: &str, word: &str| list.split_whitespace().any(|w| w == word);
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    if grammar(path).is_some() || has(NAMES, &name) {
        return true;
    }
    match name.rsplit_once('.') {
        Some((_, extension)) => name != "cmakelists.txt" && has(EXTENSIONS, extension),
        None => has(LICENCES, name.split('-').next().unwrap_or("")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn exp_acc_005_the_list_is_the_published_one() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let text = std::fs::read_to_string(root.join("docs/design/graph-semantics.md")).unwrap();
        let table = text.split("**The list.**").nth(1).unwrap();
        let rows = table
            .lines()
            .skip_while(|line| !line.starts_with("| ---"))
            .skip(1)
            .take_while(|line| line.starts_with('|'));
        let (mut extensions, mut names) = (BTreeSet::new(), BTreeSet::new());
        for row in rows {
            let cells: Vec<&str> = row.split('|').collect();
            for (cell, found) in [(cells[2], &mut extensions), (cells[3], &mut names)] {
                found.extend(cell.split('`').skip(1).step_by(2).map(str::to_lowercase));
            }
        }
        // Two examples in the table are not entries.
        assert!(extensions.remove("cmakelists.txt") && names.remove("license-mit"));
        let set = |list: &str| -> BTreeSet<String> {
            list.split_whitespace().map(str::to_string).collect()
        };
        assert_eq!(extensions, set(EXTENSIONS));
        assert_eq!(names, set(&format!("{NAMES} {LICENCES}")));
    }

    #[test]
    fn exp_acc_005_files_are_judged_by_name() {
        for path in [
            "a.rs",
            "b/c.tsx",
            "d.pyi",
            "LICENSE-MIT",
            "e/README",
            "f.MD",
            ".npmrc",
        ] {
            assert!(readable(path), "{path}");
        }
        for path in [
            "a.js",
            "b.sh",
            "Makefile",
            "CMakeLists.txt",
            "c.html",
            "d.ipynb",
            "x-LICENSE",
        ] {
            assert!(!readable(path), "{path}");
        }
    }
}
