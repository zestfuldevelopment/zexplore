use std::collections::HashSet;
use std::path::Path;
use std::process::ExitCode;
use zx_parser_spike::resolve::{Analysis, Project, Tier};
use zx_parser_spike::{bench, project, scip_read, score};

const USAGE: &str = "usage:
  zx-parser-spike analyze <root> <name|scoped>
  zx-parser-spike rows <root>
  zx-parser-spike coverage <root>
  zx-parser-spike bench <root> [reps] [threads]
  zx-parser-spike scip-info <index.scip> <root>
  zx-parser-spike compare <index.scip> <root> [sites]
  zx-parser-spike score <labels.json> <source-root> [index.scip]";

fn syntax(tree: &project::Tree, tier: Tier) -> Analysis {
    zx_parser_spike::analyze(tree, tier)
}

fn run(args: &[String]) -> Result<serde_json::Value, String> {
    let load = |root: &String| project::load(Path::new(root)).map_err(|e| format!("{root}: {e}"));
    let value = |v: &Analysis| serde_json::to_value(v).map_err(|e| e.to_string());
    match args {
        [cmd, root, tier] if cmd == "analyze" => {
            let tier = match tier.as_str() {
                "name" => Tier::Name,
                "scoped" => Tier::Scoped,
                _ => return Err(USAGE.into()),
            };
            value(&syntax(&load(root)?, tier))
        }
        [cmd, root] if cmd == "coverage" => {
            let tree = load(root)?;
            let broken: Vec<_> = tree
                .files
                .iter()
                .filter_map(|f| Some((f.path.clone(), bench::errors_in(f))).filter(|x| x.1 > 0))
                .collect();
            Ok(
                serde_json::json!({"files": tree.files.len(), "files_with_parse_errors": broken, "skipped_over_size_limit": tree.skipped_large}),
            )
        }
        [cmd, root, rest @ ..] if cmd == "bench" && rest.len() <= 2 => {
            let number = |i: usize, d: usize| {
                rest.get(i)
                    .map_or(Ok(d), |s| s.parse().map_err(|_| USAGE.to_string()))
            };
            Ok(bench::run(
                &load(root)?,
                number(0, 5)?,
                number(1, 6)?.max(1),
            ))
        }
        [cmd, index, root] if cmd == "scip-info" => {
            let tree = load(root)?;
            let defs: HashSet<_> = syntax(&tree, Tier::Scoped)
                .symbols
                .into_iter()
                .map(|s| s.1)
                .collect();
            let read = scip_read::read(Path::new(index), Path::new(root), &defs)?;
            serde_json::to_value(read.info).map_err(|e| e.to_string())
        }
        [cmd, index, root, rest @ ..] if cmd == "compare" && rest.len() <= 1 => {
            let sites = match rest.first().map(String::as_str) {
                None => false,
                Some("sites") => true,
                Some(_) => return Err(USAGE.into()),
            };
            let scoped = syntax(&load(root)?, Tier::Scoped);
            let defs: HashSet<_> = scoped.symbols.iter().map(|s| s.1.clone()).collect();
            let read = scip_read::read(Path::new(index), Path::new(root), &defs)?;
            Ok(serde_json::json!({
                "scip_info": read.info,
                "call_sites": scip_read::compare_calls(&read.analysis, &scoped, sites),
            }))
        }
        [cmd, labels, root, rest @ ..] if cmd == "score" && rest.len() <= 1 => {
            let text = std::fs::read_to_string(labels).map_err(|e| format!("{labels}: {e}"))?;
            let labels: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let tree = load(root)?;
            let facts: Vec<_> = tree
                .files
                .iter()
                .map(|f| (f.lang, project::parse_one(f)))
                .collect();
            let project = Project::new(&facts, &tree.crates);
            let (name, scoped) = (project.analyze(Tier::Name), project.analyze(Tier::Scoped));
            let mut out = serde_json::Map::new();
            out.insert(
                "tree_sitter_name".into(),
                score::score(&labels, &tree, &name, false),
            );
            out.insert(
                "tree_sitter_scoped".into(),
                score::score(&labels, &tree, &scoped, false),
            );
            if let [index] = rest {
                let defs: HashSet<_> = scoped.symbols.iter().map(|s| s.1.clone()).collect();
                let read = scip_read::read(Path::new(index), Path::new(root), &defs)?;
                out.insert(
                    "scip_alone".into(),
                    score::score(&labels, &tree, &read.analysis, true),
                );
                let hybrid = scip_read::with_call_sites(&read.analysis, &scoped);
                out.insert(
                    "scip_with_syntax_call_sites".into(),
                    score::score(&labels, &tree, &hybrid, false),
                );
                out.insert(
                    "scip_info".into(),
                    serde_json::to_value(read.info).map_err(|e| e.to_string())?,
                );
            }
            Ok(out.into())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, root] = &args[..]
        && cmd == "rows"
    {
        let mut out = std::io::BufWriter::new(std::io::stdout().lock());
        let done =
            project::load(Path::new(root)).and_then(|t| zx_parser_spike::rows::write(&t, &mut out));
        return match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{root}: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match run(&args) {
        Ok(v) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&v).expect("JSON values serialize")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
