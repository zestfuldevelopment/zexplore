//! Reads what `score` needs from the sealed folders of a language's two repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{json, Value};

use super::{Corrected, Input, Output};
use crate::sample::commands::{facts, load, told, Opened};
use crate::sample::draw::Place;
use crate::sample::labels::{Cause, Fault, Whole};
use crate::sample::session::{place, shown_definitions, shown_roles, shown_uses, Sample};
use crate::{hex, Result};

/// The files that the engine wrote, and that `run.json` lists with their digests.
const OUTPUT: [&str; 4] = [
    "reported.jsonl",
    "complete.jsonl",
    "folders.jsonl",
    "definitions.jsonl",
];

/// One sealed folder.
struct Files {
    sealed: Value,
    sealed_digest: String,
    run: Value,
    failed: Option<String>,
    /// The three files that the scorer reads itself. The sealed file holds what it needs of the
    /// folder answers.
    reported: String,
    complete: String,
    definitions: String,
}

impl Files {
    fn read(folder: &Path) -> Result<Files> {
        let text = load(folder, "sealed.json")?;
        let sealed = serde_json::from_str(&text).map_err(|e| format!("sealed.json: {e}"))?;
        let mut files = Files {
            sealed,
            sealed_digest: hex(text.as_bytes()),
            run: Value::Null,
            failed: None,
            reported: String::new(),
            complete: String::new(),
            definitions: String::new(),
        };
        if folder.join("failed.txt").exists() {
            let reason = load(folder, "failed.txt")?.trim().to_string();
            if reason.is_empty() {
                return Err("failed.txt gives no reason".into());
            }
            files.failed = Some(reason);
            return Ok(files);
        }
        let run = load(folder, "run.json")?;
        files.run = serde_json::from_str(&run).map_err(|e| format!("run.json: {e}"))?;
        for name in OUTPUT {
            let text = load(folder, name)?;
            // The labels were drawn from this output, and no other one is scored.
            if files.run["sha256"][name] != hex(text.as_bytes()) {
                return Err(format!("{name} is not the file that run.json names"));
            }
            match name {
                "reported.jsonl" => files.reported = text,
                "complete.jsonl" => files.complete = text,
                "definitions.jsonl" => files.definitions = text,
                _ => {}
            }
        }
        Ok(files)
    }

    fn input<'a>(
        &'a self,
        corrected: Corrected,
        normal: &'a dyn Fn(&Place) -> Place,
        word: &'a dyn Fn(&Place) -> String,
    ) -> Input<'a> {
        let output = Output {
            reported: &self.reported,
            complete: &self.complete,
            definitions: &self.definitions,
        };
        Input {
            sealed: &self.sealed,
            output: self.failed.is_none().then_some(output),
            failed: self.failed.clone(),
            corrected,
            normal,
            word,
        }
    }
}

/// The entries that the check after scoring changed.
fn corrected(folder: &Path, opened: &Opened, sample: &Sample, sealed: &Value) -> Result<Corrected> {
    let mut found = Corrected::default();
    let name = "corrected.txt";
    if folder.join(name).exists() {
        let text = load(folder, name)?;
        let entries = facts(name, &text)?;
        let mut units = sample.units();
        units.retain(|number, _| entries.contains_key(number));
        let (roles, definitions, faults) = sample.read(&units, &entries, &BTreeSet::new());
        told(name, faults)?;
        let roles = roles.iter().map(|(n, roles)| (*n, shown_roles(roles)));
        let definitions = definitions
            .iter()
            .map(|(n, found)| (*n, shown_definitions(found)));
        found.units = roles.chain(definitions).collect();
    }
    let name = "whole-corrected.txt";
    if folder.join(name).exists() {
        let text = load(folder, name)?;
        let entries = facts(name, &text)?;
        let mut symbols = BTreeMap::new();
        for answer in sealed["d"].as_array().into_iter().flatten() {
            let number = answer["unit"].as_u64().ok_or(super::BAD)? as usize;
            if entries.contains_key(&number) {
                symbols.insert(number, place(&answer["symbol"]).ok_or(super::BAD)?);
            }
        }
        let (answers, faults) = sample.whole(&symbols, &entries, true);
        told(name, faults)?;
        for (number, answer) in answers {
            // The ten symbols are fixed, and no two of them are one.
            let Whole::Uses(uses) = answer else {
                let at = format!("unit {number}");
                let cause = Cause::Invalid;
                return told(name, vec![Fault { at, cause }]).map(|()| found);
            };
            found.whole.insert(number, shown_uses(&uses));
        }
    }
    if folder.join("folder-corrected.txt").exists() {
        let folders = opened.folders(folder, sample)?;
        let folders = folders.ok_or("folder-corrected.txt: no answers in a folder here")?;
        found.folders = folders.corrected(sample, folder)?;
    }
    Ok(found)
}

pub fn score(cache: &Path, folders: [&Path; 2]) -> Result<String> {
    // The message of an error does not say which folder it is about otherwise.
    let named = |at: usize| move |e: String| format!("repository {}: {e}", at + 1);
    let mut files = Vec::new();
    let mut opened = Vec::new();
    for (at, folder) in folders.into_iter().enumerate() {
        opened.push(Opened::open(cache, folder).map_err(named(at))?);
        files.push(Files::read(folder).map_err(named(at))?);
        if !opened[at].sealed_here(&files[at].sealed) {
            let other = "sealed.json belongs to another draw".to_string();
            return Err(named(at)(other));
        }
    }
    if files[0].run["engine_commit"] != files[1].run["engine_commit"]
        && files.iter().all(|files| files.failed.is_none())
    {
        return Err("the two repositories were read by different engines".into());
    }
    let mut samples = Vec::new();
    let mut changes = Vec::new();
    for (at, folder) in folders.into_iter().enumerate() {
        let sample = opened[at].sample().map_err(named(at))?;
        let found = corrected(folder, &opened[at], &sample, &files[at].sealed);
        changes.push(found.map_err(named(at))?);
        samples.push(sample);
    }
    let (one, two) = (&samples[0], &samples[1]);
    let normal: [&dyn Fn(&Place) -> Place; 2] = [&|at| one.normal(at), &|at| two.normal(at)];
    let word: [&dyn Fn(&Place) -> String; 2] = [&|at| one.word(at).to_string(), &|at| {
        two.word(at).to_string()
    }];
    let mut changes = changes.into_iter();
    let mut input = |at: usize| {
        let changes = changes.next().unwrap_or_default();
        files[at].input(changes, normal[at], word[at])
    };
    let mut report = super::score([input(0), input(1)])?;
    let sources = files.iter().map(|files| {
        json!({"sealed_sha256": files.sealed_digest, "engine_commit": files.run["engine_commit"],
            "build": files.run["build"], "output_sha256": files.run["sha256"],
            "failed": files.failed})
    });
    report["sources"] = sources.collect();
    Ok(format!("{report:#}"))
}
