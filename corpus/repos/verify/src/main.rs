use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: zexplore-corpus --cache <dir> [--root <repo>] <command>
  verify              rebuild every repository and compare digests, citations and the lock
  write               recompute manifest fields, counts and the lock (authoring only)
  export <id> <dir>   write one repository's pinned source, without git metadata
  queries             write the query list for the speed target and print its digest
  freeze <file>...    print the digest of the corpus plus these instruction files
  sample <folder> units | check <labels> | compare units | compare readers | compare whole |
                  compare whole-readers | next | seal | copy <dir> | claims |
                  folders | compare folder | compare folder-readers | cost [<folder>...] |
                  score <folder> | again <folder> [all]
                      the accuracy sample, see docs/evaluation/unseen-code.md";

fn run(mut args: Vec<String>) -> Result<bool, String> {
    let mut take = |flag: &str| -> Option<PathBuf> {
        let at = args.iter().position(|a| a == flag)?;
        if at + 1 >= args.len() {
            return None;
        }
        args.remove(at);
        Some(PathBuf::from(args.remove(at)))
    };
    let cache = take("--cache").ok_or(USAGE)?;
    let root = take("--root")
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [command @ ("verify" | "write")] => {
            let errors = zexplore_corpus::run(&root, &cache, *command == "write")?;
            for error in &errors {
                eprintln!("FAIL {error}");
            }
            if errors.is_empty() {
                let lock = zexplore_corpus::lock(&root)?;
                println!(
                    "ok: {} repositories, corpus_sha256 {}",
                    zexplore_corpus::ids(&root)?.len(),
                    lock["corpus_sha256"].as_str().unwrap_or("")
                );
            }
            Ok(errors.is_empty())
        }
        ["export", id, dest] => {
            zexplore_corpus::export(&root, &cache, id, &PathBuf::from(dest))?;
            Ok(true)
        }
        ["queries"] => {
            println!("{}", zexplore_corpus::queries(&root, &cache)?);
            Ok(true)
        }
        ["freeze", files @ ..] => {
            let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            println!("{}", zexplore_corpus::freeze_digest(&root, &files)?);
            Ok(true)
        }
        ["sample", folder, command @ ..] => {
            let folder = PathBuf::from(folder);
            println!(
                "{}",
                zexplore_corpus::sample::commands::run(&cache, &folder, command)?
            );
            Ok(true)
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
