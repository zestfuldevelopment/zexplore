//! `zexplore-perf`: times the frozen list and writes the report. See `../README.md`.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zexplore_perf::leftout::{Hit, agrees, without_definition};
use zexplore_perf::report::{self, Timed, shown};
use zexplore_perf::request::{Operation, Repository, read};
use zexplore_perf::scan::{self, CODE};
use zexplore_perf::time;

const USAGE: &str = "usage:
  zexplore-perf time <queries.json> <exports> <index> <out> [<repository>...]
  zexplore-perf report <queries.json> <left-out.json> <exports> <out> [<reference out>]
  zexplore-perf compare <queries.json> <out> <other out>
  zexplore-perf check-left-out <queries.json> <left-out.json> <exports>

<exports> holds one folder for each repository, written by `zexplore-corpus export`.
<index> and <out> must not exist yet.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let path = |p: &str| PathBuf::from(p);
    let done = match args.as_slice() {
        ["time", list, exports, index, out, only @ ..] => {
            timed(&path(list), &path(exports), &path(index), &path(out), only)
        }
        ["report", list, left, exports, out] => {
            written(&path(list), &path(left), &path(exports), &path(out), None)
        }
        ["report", list, left, exports, out, reference] => {
            let reference = path(reference);
            written(
                &path(list),
                &path(left),
                &path(exports),
                &path(out),
                Some(&reference),
            )
        }
        ["compare", list, one, other] => compared(&path(list), &path(one), &path(other)),
        ["check-left-out", list, left, exports] => {
            checked(&path(list), &path(left), &path(exports))
        }
        // The processes that `time` starts, so that each one opens the index anew.
        ["child", what, list, repository, root, index, rest @ ..] => child(
            what,
            &path(list),
            repository,
            &path(root),
            &path(index),
            rest,
        ),
        _ => Err(USAGE.into()),
    };
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, what: &str) -> Result<(), String> {
    std::fs::write(path, what).map_err(|e| format!("{}: {e}", path.display()))
}

/// The list, if its digest is the one recorded beside it.
fn frozen(list: &Path) -> Result<(Vec<Repository>, String), String> {
    let bytes = text(list)?;
    let digest = format!("{:x}", Sha256::digest(bytes.as_bytes()));
    let recorded = text(&list.with_extension("sha256"))?;
    if recorded.split_whitespace().next() != Some(digest.as_str()) {
        return Err(format!(
            "{} is not the frozen list: {digest}",
            list.display()
        ));
    }
    Ok((read(&bytes)?, digest))
}

fn export(exports: &Path, id: &str) -> Result<PathBuf, String> {
    let root = exports.join(id);
    if scan::files(&root)?.is_empty() {
        return Err(format!("{} is empty", root.display()));
    }
    Ok(root)
}

fn new_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn timed(
    list: &Path,
    exports: &Path,
    index: &Path,
    out: &Path,
    only: &[&str],
) -> Result<(), String> {
    let (repositories, _) = frozen(list)?;
    if let Some(unknown) = only
        .iter()
        .find(|o| !repositories.iter().any(|r| r.id == **o))
    {
        return Err(format!("{unknown} is not in the list"));
    }
    new_folder(out)?;
    new_folder(index)?;
    let facts = time::facts(index)?;
    let itself = std::env::current_exe().map_err(|e| e.to_string())?;
    for repository in &repositories {
        let id = repository.id.as_str();
        if !only.is_empty() && !only.contains(&id) {
            continue;
        }
        let root = export(exports, id)?;
        let answers = out.join(format!("{id}.tsv"));
        let step = |what: &str| -> Result<Value, String> {
            let mut command = Command::new(&itself);
            command.args(["child", what]).arg(list).arg(id);
            command.arg(&root).arg(index.join(id)).arg(&answers);
            let said = command.output().map_err(|e| e.to_string())?;
            if !said.status.success() {
                let why = String::from_utf8_lossy(&said.stderr);
                return Err(format!("{id} {what}: {why}"));
            }
            serde_json::from_slice(&said.stdout).map_err(|e| format!("{id} {what}: {e}"))
        };
        let mut record = facts.clone();
        for part in [step("build")?, step("first")?] {
            for (name, value) in part.as_object().ok_or("a step said nothing")? {
                record[name] = value.clone();
            }
        }
        record["load_before"] = json!(time::load());
        step("run")?;
        record["load_after"] = json!(time::load());
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        record["unix_time"] = json!(now.map_or(0, |d| d.as_secs()));
        write(&out.join(format!("{id}.run.json")), &format!("{record}\n"))?;
        println!("{id} {record}");
    }
    Ok(())
}

fn child(
    what: &str,
    list: &Path,
    id: &str,
    root: &Path,
    index: &Path,
    rest: &[&str],
) -> Result<(), String> {
    let (repositories, _) = frozen(list)?;
    let repository = repositories.iter().find(|r| r.id == id);
    let repository = repository.ok_or(format!("{id} is not in the list"))?;
    let said = match (what, rest) {
        ("build", _) => time::build(root, index)?,
        ("first", _) => time::first(root, index, repository)?,
        ("run", [answers]) => {
            time::run(root, index, repository, Path::new(answers))?;
            json!({})
        }
        _ => return Err(USAGE.into()),
    };
    println!("{said}");
    Ok(())
}

fn left_out(path: &Path) -> Result<BTreeMap<String, String>, String> {
    serde_json::from_str(&text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// The lines behind each request without a definition. Fails if the list of left-out names says
/// anything else.
fn source_check(
    repository: &Repository,
    root: &Path,
    listed: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, Vec<Hit>>, String> {
    let mut sources = vec![];
    for path in scan::files(root)? {
        let is_code = path
            .rsplit_once('.')
            .is_some_and(|(_, e)| CODE.contains(&e));
        if is_code {
            let file = root.join(&path);
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            sources.push((path, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    let found = without_definition(&repository.timed, &sources);
    agrees(listed, &found, &repository.timed)?;
    Ok(found)
}

fn checked(list: &Path, left: &Path, exports: &Path) -> Result<(), String> {
    let (repositories, _) = frozen(list)?;
    let listed = left_out(left)?;
    let mut wrong = vec![];
    for repository in &repositories {
        match source_check(repository, &export(exports, &repository.id)?, &listed) {
            Ok(found) => println!(
                "{}: {} left out, as the source shows",
                repository.id,
                found.len()
            ),
            Err(why) => wrong.push(why),
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

fn answers(out: &Path, id: &str) -> Result<BTreeMap<String, Timed>, String> {
    report::answers(&text(&out.join(format!("{id}.tsv")))?)
}

/// The repositories that `out` has a run of. A folder with none is a mistake.
fn ran<'a>(repositories: &'a [Repository], out: &Path) -> Result<Vec<&'a Repository>, String> {
    let ran: Vec<&Repository> = repositories
        .iter()
        .filter(|r| out.join(format!("{}.tsv", r.id)).exists())
        .collect();
    if ran.is_empty() {
        return Err(format!("{} has no answers", out.display()));
    }
    Ok(ran)
}

/// Prints the report and writes the result count and group of every request to `out`.
fn written(
    list: &Path,
    left: &Path,
    exports: &Path,
    out: &Path,
    reference: Option<&Path>,
) -> Result<(), String> {
    let (repositories, digest) = frozen(list)?;
    let listed = left_out(left)?;
    let ran = ran(&repositories, out)?;
    let (mut summary, mut sections, mut slow) = (vec![], vec![], vec![]);
    for repository in &ran {
        let id = &repository.id;
        let root = export(exports, id)?;
        let lines = source_check(repository, &root, &listed)?;
        let mut searched = BTreeMap::new();
        for request in &repository.timed {
            if request.operation == Operation::Search {
                let body = &request.body;
                if body.get("scope").is_some() {
                    return Err(format!(
                        "{}: a search in a folder cannot be checked",
                        request.id
                    ));
                }
                let wanted = body["target"]["text"]
                    .as_str()
                    .ok_or("a search without a text")?;
                let most = body["limits"]["results"]
                    .as_u64()
                    .ok_or("a search without a limit")?;
                let places = scan::search(&root, wanted, most as usize)?;
                searched.insert(request.id.clone(), places);
            }
        }
        let reference = reference.map(|r| answers(r, id)).transpose()?;
        let rows = report::rows(
            &repository.timed,
            &answers(out, id)?,
            &searched,
            &listed,
            reference.as_ref(),
        )?;
        let run: Value = serde_json::from_str(&text(&out.join(format!("{id}.run.json")))?)
            .map_err(|e| format!("{id}: {e}"))?;
        let counts: String = rows
            .iter()
            .map(|r| {
                format!(
                    "{}\t{:?}\t{}\t{:?}\t{}\t{}\t{}\t{}\n",
                    r.request.id,
                    r.request.operation,
                    shown(r.measured),
                    r.group,
                    r.seen.results,
                    r.seen.unresolved,
                    r.seen.parse_failures,
                    r.codes.join(",")
                )
            })
            .collect();
        write(&out.join(format!("{id}.counts.tsv")), &counts)?;
        let (median, p95, count) = match report::result(&rows) {
            Ok(f) => (shown(f.median), shown(f.p95), f.count),
            Err(count) => ("no result".into(), "no result".into(), count),
        };
        for (operation, ms) in report::slow_operations(&rows) {
            let ms = shown(Some(ms).filter(|ms| ms.is_finite()));
            slow.push(format!("`{operation}` on {id} ({ms} ms)"));
        }
        let ms = |name: &str| shown(run[name].as_f64());
        let said = |name: &str| run[name].as_str().unwrap_or("unknown").to_string();
        summary.push(format!(
            "| {id} | {count} | {median} | {p95} | {} | {} | {} | {} |",
            ms("build_ms"),
            ms("open_and_first_ms"),
            said("load_before"),
            said("load_after")
        ));
        let section = report::section(id, &rows, &listed, &lines);
        sections.push((section, run));
    }
    println!("# Speed run over the frozen list (EXP-PERF-001)\n");
    if !slow.is_empty() {
        let slow = slow.join(", ");
        println!(
            "**The median of one operation is over 100 ms while that of the whole list is not: {slow}.**\n"
        );
    }
    let run = &sections[0].1;
    let said = |name: &str| run[name].as_str().unwrap_or("unknown");
    println!(
        "{} build, {} {}, {} CPUs, names {} case. Index rules `{}`. Parsers: {}. List `{digest}`. {} of {} repositories.\n",
        said("build"),
        said("os"),
        said("arch"),
        run["cpus"],
        if run["case_sensitive"] == true {
            "differ by"
        } else {
            "ignore"
        },
        said("rules"),
        run["parsers"],
        ran.len(),
        repositories.len(),
    );
    if let Ok(host) = std::fs::read_to_string(out.join("host.txt")) {
        println!("```\n{}\n```\n", host.trim_end());
    }
    println!(
        "A time goes from the raw request text to the complete result written as JSON, in one process with the index open. It leaves out starting a process and the transport.\n"
    );
    match reference {
        Some(reference) => println!(
            "Held against the reference run in `{}`.\n",
            reference.display()
        ),
        None => println!("Not held against a reference run.\n"),
    }
    println!(
        "| Repository | count | median ms | 95th ms | index build ms | open and first answer ms | before | after |\n|---|---|---|---|---|---|---|---|"
    );
    println!("{}\n", summary.join("\n"));
    println!("The result count of every request is in `<repository>.counts.tsv`.\n");
    for (section, _) in &sections {
        println!("{section}");
    }
    Ok(())
}

/// Lists the requests that two runs answer differently, whatever their timing.
fn compared(list: &Path, one: &Path, other: &Path) -> Result<(), String> {
    let (repositories, _) = frozen(list)?;
    let ran = ran(&repositories, one)?;
    let mut differ = 0;
    for repository in &repositories {
        let id = &repository.id;
        let in_one = ran.iter().any(|r| r.id == *id);
        let in_other = other.join(format!("{id}.tsv")).exists();
        match (in_one, in_other) {
            (true, true) => {}
            (false, false) => continue,
            _ => return Err(format!("{id} has answers in one run only")),
        }
        let (one, other) = (answers(one, id)?, answers(other, id)?);
        let found = report::differences(&one, &other);
        println!("{id}: {} of {} answers differ", found.len(), one.len());
        for line in &found {
            println!("  {line}");
        }
        differ += found.len();
    }
    if differ > 0 {
        return Err(format!("{differ} answers differ"));
    }
    Ok(())
}
