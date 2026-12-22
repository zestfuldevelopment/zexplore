//! Reads a grader's reply. A verdict that is missing, malformed or given
//! twice is a failure to retry. It is never guessed (protocol 9.3).

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// What a well-formed verdict on one item must contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Quality { facts: usize, wrong: usize },
    Support,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// For each fact whether it is stated, and for each wrong claim whether
    /// it is made.
    Quality {
        facts: Vec<bool>,
        wrong: Vec<bool>,
    },
    Support(Support),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Support {
    #[serde(rename = "supports")]
    Supports,
    #[serde(rename = "partly")]
    Partly,
    #[serde(rename = "does not")]
    DoesNot,
}

impl Verdict {
    /// The part graders must agree on: success, or the kind of support.
    pub fn outcome(&self) -> &'static str {
        match self {
            Self::Quality { facts, wrong } => {
                if facts.iter().all(|f| *f) && !wrong.contains(&true) {
                    "success"
                } else {
                    "failure"
                }
            }
            Self::Support(Support::Supports) => "supports",
            Self::Support(Support::Partly) => "partly",
            Self::Support(Support::DoesNot) => "does not",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Missing,
    Malformed,
    Twice,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub verdicts: BTreeMap<String, Verdict>,
    pub failures: BTreeMap<String, Failure>,
    /// Entries that name no item of the batch. They change nothing.
    pub extra: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    verdicts: Vec<Box<RawValue>>,
}

/// Every `id` in an entry, even one that is repeated or badly formed
/// otherwise, so that no sign of a second verdict is lost.
struct Ids(Vec<String>);

impl<'de> Deserialize<'de> for Ids {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Ids;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Ids, M::Error> {
                let mut ids = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                    if key == "id" {
                        ids.extend(value.as_str().map(String::from));
                    }
                }
                Ok(Ids(ids))
            }
        }
        from.deserialize_map(Read)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QualityEntry {
    #[serde(rename = "id")]
    _id: String,
    facts: Flags,
    wrong: Flags,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportEntry {
    #[serde(rename = "id")]
    _id: String,
    verdict: Support,
}

/// An object of booleans that refuses a repeated key.
struct Flags(BTreeMap<String, bool>);

impl<'de> Deserialize<'de> for Flags {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Flags;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object of true or false")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Flags, M::Error> {
                let mut flags = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, bool>()? {
                    if flags.insert(key, value).is_some() {
                        return Err(M::Error::custom("a key is repeated"));
                    }
                }
                Ok(Flags(flags))
            }
        }
        from.deserialize_map(Read)
    }
}

impl Flags {
    /// Values of `<letter>1` to `<letter>n`, if those are exactly the keys.
    fn in_order(&self, letter: char, n: usize) -> Option<Vec<bool>> {
        let values = (1..=n).map(|i| self.0.get(&format!("{letter}{i}")).copied());
        (self.0.len() == n).then(|| values.collect())?
    }
}

fn entry(raw: &str, shape: Shape) -> Option<Verdict> {
    match shape {
        Shape::Quality { facts, wrong } => {
            let entry: QualityEntry = serde_json::from_str(raw).ok()?;
            Some(Verdict::Quality {
                facts: entry.facts.in_order('F', facts)?,
                wrong: entry.wrong.in_order('W', wrong)?,
            })
        }
        Shape::Support => {
            let entry: SupportEntry = serde_json::from_str(raw).ok()?;
            Some(Verdict::Support(entry.verdict))
        }
    }
}

/// Reads the reply to a batch. Text around the JSON object is ignored.
pub fn read(reply: Option<&str>, expected: &BTreeMap<String, Shape>) -> Reading {
    let object = reply.and_then(|r| r.get(r.find('{')?..=r.rfind('}')?));
    let document = object.and_then(|o| serde_json::from_str::<Document>(o).ok());
    let mut reading = Reading::default();
    let mut found: BTreeMap<&String, Vec<Option<Verdict>>> = BTreeMap::new();
    for raw in document.map(|d| d.verdicts).unwrap_or_default() {
        let ids = serde_json::from_str(raw.get()).map_or(Vec::new(), |Ids(ids)| ids);
        // An ID that only nearly matches still counts as a verdict on that
        // item, but not as a usable one.
        let named = ids.iter().filter_map(|id| {
            let (id, shape) = expected.get_key_value(&id.trim().to_lowercase())?;
            Some((id, shape))
        });
        let named: BTreeMap<_, _> = named.collect();
        reading.extra += usize::from(named.is_empty());
        for (id, shape) in named {
            let sound = ids.len() == 1 && ids[0] == *id;
            let verdict = sound.then(|| entry(raw.get(), *shape)).flatten();
            found.entry(id).or_default().push(verdict);
        }
    }
    for id in expected.keys() {
        let failure = match found.get(id).map(Vec::as_slice) {
            None => Failure::Missing,
            Some([Some(verdict)]) => {
                reading.verdicts.insert(id.clone(), verdict.clone());
                continue;
            }
            Some([None]) => Failure::Malformed,
            Some(_) => Failure::Twice,
        };
        reading.failures.insert(id.clone(), failure);
    }
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUALITY: Shape = Shape::Quality { facts: 2, wrong: 1 };
    const GOOD: &str = r#"{"id":"a","facts":{"F1":true,"F2":true},"wrong":{"W1":false}}"#;

    fn reading(entries: &str, shape: Shape) -> Reading {
        let expected = ["a", "b"].map(|id| (id.to_string(), shape)).into();
        read(Some(&format!("{{\"verdicts\":[{entries}]}}")), &expected)
    }

    #[test]
    fn exp_cov_001_a_missing_verdict_is_a_failure_and_the_others_stand() {
        let r = reading(GOOD, QUALITY);
        assert_eq!(r.verdicts["a"].outcome(), "success");
        assert_eq!(r.failures, BTreeMap::from([("b".into(), Failure::Missing)]));
    }

    #[test]
    fn exp_cov_001_an_extra_verdict_is_counted_and_changes_nothing() {
        let r = reading(
            &format!("{GOOD},{}", GOOD.replace("\"a\"", "\"z\"")),
            QUALITY,
        );
        assert_eq!((r.extra, r.verdicts.len(), r.failures.len()), (1, 1, 1));
    }

    #[test]
    fn exp_cov_001_a_repeated_verdict_is_a_failure_even_when_equal() {
        for n in 2..=4 {
            let r = reading(&vec![GOOD; n].join(","), QUALITY);
            assert_eq!(r.failures["a"], Failure::Twice);
            assert!(r.verdicts.is_empty());
        }
    }

    #[test]
    fn exp_cov_001_a_malformed_second_verdict_still_voids_the_first() {
        let good = r#"{"id":"a","verdict":"supports"}"#;
        let other = r#"{"id":"b","verdict":"partly"}"#;
        for second in [
            // Found in the review of PR 16.
            r#"{"id":"a","id":"a","verdict":"does not"}"#,
            r#"{"id":"a","verdict":"maybe"}"#,
            r#"{"id":"a"}"#,
            r#"{"id":"a","id":7,"verdict":"supports"}"#,
            r#"{"id":"z","id":"a","verdict":"supports"}"#,
            r#"{"id":" A ","verdict":"supports"}"#,
        ] {
            for entries in [[good, second, other], [second, good, other]] {
                let r = reading(&entries.join(","), Shape::Support);
                assert_eq!(
                    r.failures,
                    BTreeMap::from([("a".into(), Failure::Twice)]),
                    "{second}"
                );
                assert_eq!((r.verdicts.len(), r.extra), (1, 0));
                assert_eq!(r.verdicts["b"].outcome(), "partly");
            }
        }
        // One entry that names two items is a usable verdict on neither.
        let r = reading(
            r#"{"id":"a","id":"b","verdict":"supports"}"#,
            Shape::Support,
        );
        assert_eq!(
            (r.verdicts.len(), r.failures["a"], r.failures["b"]),
            (0, Failure::Malformed, Failure::Malformed)
        );
    }

    #[test]
    fn exp_cov_001_a_malformed_verdict_is_a_failure() {
        for bad in [
            r#"{"id":"a"}"#,
            r#"{"id":"a","facts":{"F1":true},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F3":true},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F2":true,"F3":true},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F2":"yes"},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F2":null},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F1":false,"F2":true},"wrong":{"W1":false}}"#,
            r#"{"id":"a","facts":{"F1":true,"F2":true},"wrong":{}}"#,
            r#"{"id":"a","facts":{"F1":true,"F2":true},"wrong":{"W1":false},"note":"x"}"#,
        ] {
            assert_eq!(
                reading(bad, QUALITY).failures["a"],
                Failure::Malformed,
                "{bad}"
            );
        }
        for bad in ["Supports", "does_not", ""] {
            let entry = format!(r#"{{"id":"a","verdict":"{bad}"}}"#);
            assert_eq!(
                reading(&entry, Shape::Support).failures["a"],
                Failure::Malformed
            );
        }
    }

    #[test]
    fn a_reply_that_is_not_the_document_fails_every_item() {
        let expected = [("a".to_string(), QUALITY)].into();
        for reply in [
            None,
            Some(""),
            Some("Sorry."),
            Some("{\"verdicts\":["),
            Some("}{"),
        ] {
            assert_eq!(read(reply, &expected).failures["a"], Failure::Missing);
        }
        let fenced = format!("```json\n{{\"verdicts\":[{GOOD}]}}\n```");
        assert_eq!(read(Some(&fenced), &expected).verdicts.len(), 1);
    }

    #[test]
    fn exp_cov_001_success_needs_every_fact_and_no_wrong_claim() {
        let outcome = |facts: &[bool], wrong: &[bool]| {
            let (facts, wrong) = (facts.to_vec(), wrong.to_vec());
            Verdict::Quality { facts, wrong }.outcome()
        };
        assert_eq!(outcome(&[true, true], &[false]), "success");
        assert_eq!(outcome(&[true, true], &[]), "success");
        assert_eq!(outcome(&[true, false], &[false]), "failure");
        assert_eq!(outcome(&[true, true], &[true]), "failure");
    }
}
