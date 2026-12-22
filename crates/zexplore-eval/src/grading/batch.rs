//! Groups items into grading requests (protocol 9.3, "Batches").

use super::numpy::{Rng, SEED};

/// Most items in one request.
pub const LIMIT: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry<'a> {
    pub id: &'a str,
    pub question: &'a str,
    pub answer: &'a str,
}

/// Batches of item IDs for the grader at `position` in the list of graders.
/// A retry has a generator of its own, so its position is always 0.
pub fn plan<'a>(mut items: Vec<Entry<'a>>, limit: usize, position: usize) -> Vec<Vec<&'a str>> {
    items.sort_unstable();
    let mut rng = Rng::new(SEED);
    for _ in 0..position {
        rng.permutation(items.len());
    }
    let mut batches: Vec<Vec<Entry>> = Vec::new();
    for item in rng.permutation(items.len()).into_iter().map(|i| items[i]) {
        let fits = |batch: &&mut Vec<Entry>| {
            let clash =
                |other: &Entry| other.question == item.question && other.answer != item.answer;
            batch.len() < limit && !batch.iter().any(clash)
        };
        match batches.iter_mut().find(fits) {
            Some(batch) => batch.push(item),
            None => batches.push(vec![item]),
        }
    }
    let ids = |batch: Vec<Entry<'a>>| batch.into_iter().map(|e| e.id).collect();
    batches.into_iter().map(ids).collect()
}
