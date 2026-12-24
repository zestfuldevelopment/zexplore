use std::path::Path;
use std::process::ExitCode;
use zexplore_ask::Pace;

const HELP: &str = "\
zexplore-ask: asks the engine many questions, for the accuracy scorers

  answers <questions.jsonl> --fixtures <dir> --work <empty dir> --out <folder>
      Write results.jsonl: each question of `zexplore-eval score questions` with its answer.
  sample --repository <dir> --copy <dir> --work <empty dir> --out <folder> [--threads <n>]
      Write reported.jsonl, complete.jsonl, folders.jsonl and definitions.jsonl. If it was
      stopped, the same command goes on. It asks 4 questions at a time, or <n>.

Both also write run.json, with the engine's commit, the kind of build and the digest of each
file, and print it. They print no name, path or answer.

Exit status: 0 done, 2 stopped, 101 crashed. A run that stops or crashes writes no list.";

fn main() -> ExitCode {
    zexplore_ask::hide_crash_messages();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        [
            "answers",
            questions,
            "--fixtures",
            fixtures,
            "--work",
            work,
            "--out",
            out,
        ] => {
            let text = std::fs::read_to_string(questions);
            let text = text.map_err(|e| format!("the questions: {e}"));
            let [fixtures, work, out] = [fixtures, work, out].map(Path::new);
            text.and_then(|text| zexplore_ask::answers(&text, fixtures, work, out))
        }
        [
            "sample",
            "--repository",
            repository,
            "--copy",
            copy,
            "--work",
            work,
            "--out",
            out,
            ref threads @ ..,
        ] => {
            let [repository, copy, work, out] = [repository, copy, work, out].map(Path::new);
            let pace = match threads {
                [] => Ok(Pace::default()),
                ["--threads", n] => match n.parse() {
                    Ok(threads @ 1..=64) => Ok(Pace {
                        threads,
                        ..Pace::default()
                    }),
                    _ => Err("--threads takes a number from 1 to 64".to_string()),
                },
                _ => Err(format!("unrecognised arguments\n\n{HELP}")),
            };
            pace.and_then(|pace| zexplore_ask::sample(repository, copy, work, out, pace))
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    };
    match done {
        Ok(run) => {
            println!("{run:#}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("zexplore-ask: {e}");
            ExitCode::from(2)
        }
    }
}
