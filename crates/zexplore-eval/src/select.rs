//! The selection made after the closed-book screen, sections 9.1 and 9.2 of
//! the protocol (EXP-COV-001).

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

use crate::schedule::{Class, Question, SCREEN, parent_arm};
use crate::{Result, digest};

/// How many questions of each class are selected, in replacement order.
pub const WANTED: [(Class, usize); 4] = [
    (Class::CrossFile, 28),
    (Class::Ambiguous, 20),
    (Class::DirectLookup, 12),
    (Class::Absent, 12),
];
/// Broad questions one repository may supply.
pub const REPOSITORY_CAP: usize = 6;

/// A grade of one screen answer.
#[derive(Debug, Clone, Deserialize)]
pub struct Grade {
    pub question_id: String,
    pub model: String,
    pub success: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub language: String,
    pub well_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub id: String,
    pub class: Class,
    /// A model answered it closed-book and no question could replace it.
    pub memorized: bool,
    /// The question this one took the place of.
    pub replaces: Option<String>,
}

/// What `study select` writes and the pilot reads back.
#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub selection_sha256: String,
    pub selection: Selection,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Selection {
    pub selected: Vec<Chosen>,
    /// Selected questions by language.
    pub languages: BTreeMap<String, usize>,
    pub broad: usize,
    pub broad_little_known: usize,
    /// Per question, whether each model answered it closed-book.
    pub screen: BTreeMap<String, BTreeMap<String, bool>>,
    pub corpus_sha256: String,
}

impl Selection {
    /// The digest the study records as `selection_sha256`.
    pub fn sha256(&self) -> String {
        let of = json!([self.corpus_sha256, self.selected, self.screen]);
        digest::sha256(of.to_string().as_bytes())
    }
}

pub fn select(
    questions: &[Question],
    repositories: &BTreeMap<String, Repository>,
    grades: &[Grade],
    corpus_sha256: &str,
) -> Result<Selection> {
    let models = SCREEN
        .iter()
        .map(|(arm, _)| Ok(parent_arm(arm)?.model))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut screen: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
    for grade in grades {
        if !models.contains(&grade.model) {
            return Err(format!("{:?} is not a screened model", grade.model));
        }
        let of_question = screen.entry(grade.question_id.clone()).or_default();
        if of_question
            .insert(grade.model.clone(), grade.success)
            .is_some()
        {
            return Err(format!("{} is graded twice for a model", grade.question_id));
        }
    }

    let study: Vec<&Question> = questions.iter().filter(|q| q.set == "study").collect();
    for question in &study {
        repositories
            .get(&question.corpus)
            .ok_or_else(|| format!("nothing is known about repository {}", question.corpus))?;
        if question.class != Class::Absent
            && screen.get(&question.id).map_or(0, BTreeMap::len) != models.len()
        {
            return Err(format!("{} lacks a grade for each model", question.id));
        }
    }
    let screened: BTreeSet<&str> = study
        .iter()
        .filter(|q| q.class != Class::Absent)
        .map(|q| q.id.as_str())
        .collect();
    if let Some(extra) = screen.keys().find(|id| !screened.contains(id.as_str())) {
        return Err(format!("{extra} was not to be screened"));
    }
    let passed = |q: &Question| screen.get(&q.id).is_none_or(|g| !g.values().any(|s| *s));

    let ranked = |class: Class| -> Result<Vec<&Question>> {
        let mut of_class: Vec<_> = study.iter().copied().filter(|q| q.class == class).collect();
        if of_class.iter().any(|q| q.rank.is_none()) {
            return Err("a study question has no rank".into());
        }
        of_class.sort_by_key(|q| q.rank);
        Ok(of_class)
    };
    let mut selected: Vec<(&Question, Chosen)> = Vec::new();
    for (class, wanted) in WANTED {
        let of_class = ranked(class)?;
        if of_class.len() < wanted {
            return Err(format!("the corpus has too few {class:?} questions"));
        }
        selected.extend(of_class.into_iter().take(wanted).map(|q| {
            let chosen = Chosen {
                id: q.id.clone(),
                class,
                memorized: false,
                replaces: None,
            };
            (q, chosen)
        }));
    }

    let mut used: BTreeSet<&str> = selected.iter().map(|(q, _)| q.id.as_str()).collect();
    for at in 0..selected.len() {
        let question = selected[at].0;
        if question.class == Class::Absent || passed(question) {
            continue;
        }
        let fits = |candidate: &Question| {
            if used.contains(candidate.id.as_str()) || !passed(candidate) {
                return false;
            }
            if !candidate.class.is_broad() {
                return true;
            }
            let of_repository = selected.iter().enumerate().filter(|(n, (q, _))| {
                *n != at && q.class.is_broad() && q.corpus == candidate.corpus
            });
            of_repository.count() < REPOSITORY_CAP
        };
        let language = |q: &Question| &repositories[&q.corpus].language;
        let candidates: Vec<_> = ranked(question.class)?
            .into_iter()
            .filter(|c| fits(c))
            .collect();
        let replacement = candidates
            .iter()
            .find(|c| language(c) == language(question))
            .or(candidates.first())
            .copied();
        match replacement {
            Some(next) => {
                used.insert(next.id.as_str());
                selected[at] = (
                    next,
                    Chosen {
                        id: next.id.clone(),
                        class: next.class,
                        memorized: false,
                        replaces: Some(question.id.clone()),
                    },
                );
            }
            None => selected[at].1.memorized = true,
        }
    }

    let mut languages = BTreeMap::new();
    for (question, _) in &selected {
        *languages
            .entry(repositories[&question.corpus].language.clone())
            .or_default() += 1;
    }
    let broad = selected.iter().filter(|(q, _)| q.class.is_broad());
    let (broad, little) = broad.fold((0, 0), |(all, little), (q, _)| {
        let known = repositories[&q.corpus].well_known;
        (all + 1, little + usize::from(!known))
    });
    Ok(Selection {
        selected: selected.into_iter().map(|(_, chosen)| chosen).collect(),
        languages,
        broad,
        broad_little_known: little,
        screen,
        corpus_sha256: corpus_sha256.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: [&str; 2] = ["claude-opus-5-6", "gpt-6.3-astra"];

    /// Ten repositories, two languages. `count` questions of each class, ranked
    /// in the order made.
    fn bank(count: usize) -> (Vec<Question>, BTreeMap<String, Repository>) {
        let mut questions = Vec::new();
        let mut repositories = BTreeMap::new();
        for r in 0..10 {
            let repository = Repository {
                language: ["rust", "python"][r % 2].into(),
                well_known: r >= 7,
            };
            repositories.insert(format!("repo{r}"), repository);
        }
        for (class, _) in WANTED {
            for n in 0..count {
                questions.push(Question {
                    id: format!("{class:?}-{n:02}"),
                    corpus: format!("repo{}", n % 10),
                    class,
                    set: "study".into(),
                    rank: Some(n as u32 + 1),
                    prompt: String::new(),
                    canary: String::new(),
                });
            }
        }
        (questions, repositories)
    }

    fn grades(questions: &[Question], answered: &[(&str, &str)]) -> Vec<Grade> {
        let screened = questions.iter().filter(|q| q.class != Class::Absent);
        screened
            .flat_map(|q| {
                MODELS.map(|model| Grade {
                    question_id: q.id.clone(),
                    model: model.into(),
                    success: answered.contains(&(q.id.as_str(), model)),
                })
            })
            .collect()
    }

    fn pick<'a>(selection: &'a Selection, id: &str) -> Option<&'a Chosen> {
        selection.selected.iter().find(|c| c.id == id)
    }

    #[test]
    fn exp_cov_001_a_question_either_model_answers_is_replaced_in_its_language() {
        let (questions, repositories) = bank(40);
        let answered = [("CrossFile-00", MODELS[1])];
        let selection = select(
            &questions,
            &repositories,
            &grades(&questions, &answered),
            "c",
        )
        .unwrap();
        assert_eq!(selection.selected.len(), 72);
        assert!(pick(&selection, "CrossFile-00").is_none());
        // Ranks 29 and up are unused. 28 is rust like 0, so it comes first.
        let next = pick(&selection, "CrossFile-28").unwrap();
        assert_eq!(next.replaces.as_deref(), Some("CrossFile-00"));
        assert_eq!(selection.broad, 48);
        assert_eq!(selection.languages.values().sum::<usize>(), 72);
        let same = select(
            &questions,
            &repositories,
            &grades(&questions, &answered),
            "c",
        );
        assert_eq!(selection.sha256(), same.unwrap().sha256());
    }

    #[test]
    fn exp_cov_001_the_repository_cap_and_the_memorized_flag_apply() {
        let (mut questions, repositories) = bank(40);
        // The next rust candidate is moved to a repository already at the cap.
        for q in &mut questions {
            if q.class == Class::CrossFile && q.rank >= Some(29) && q.id != "CrossFile-33" {
                q.corpus = "repo0".into();
            }
        }
        let held = |selection: &Selection| {
            let repo0 = selection.selected.iter().filter(|c| {
                let q = questions.iter().find(|q| q.id == c.id).unwrap();
                c.class.is_broad() && q.corpus == "repo0"
            });
            repo0.count()
        };
        let answered = [("CrossFile-01", MODELS[0])];
        let selection = select(
            &questions,
            &repositories,
            &grades(&questions, &answered),
            "c",
        )
        .unwrap();
        // 01 is python. repo0 is full and rust, so the python spare is taken.
        assert_eq!(
            pick(&selection, "CrossFile-33")
                .unwrap()
                .replaces
                .as_deref(),
            Some("CrossFile-01")
        );
        assert!(held(&selection) <= REPOSITORY_CAP);

        let all: Vec<String> = (0..16).map(|n| format!("DirectLookup-{n:02}")).collect();
        let answered: Vec<_> = all.iter().map(|id| (id.as_str(), MODELS[0])).collect();
        let (questions, repositories) = bank(16);
        let mut wide = questions.clone();
        let (more, _) = bank(40);
        wide.retain(|q| q.class == Class::DirectLookup);
        wide.extend(more.into_iter().filter(|q| q.class != Class::DirectLookup));
        let selection = select(&wide, &repositories, &grades(&wide, &answered), "c").unwrap();
        let memorized = selection.selected.iter().filter(|c| c.memorized).count();
        assert_eq!(memorized, 12, "every lookup was answered");
    }

    #[test]
    fn exp_cov_001_a_missing_or_stray_grade_selects_nothing() {
        let (questions, repositories) = bank(40);
        let mut given = grades(&questions, &[]);
        given.pop();
        let why = select(&questions, &repositories, &given, "c").unwrap_err();
        assert!(why.contains("lacks a grade"), "{why}");
        let mut given = grades(&questions, &[]);
        given.push(Grade {
            question_id: "Absent-00".into(),
            model: MODELS[0].into(),
            success: true,
        });
        assert!(select(&questions, &repositories, &given, "c").is_err());
    }
}
