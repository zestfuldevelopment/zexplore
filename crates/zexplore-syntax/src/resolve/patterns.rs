//! TypeScript path patterns. An import probes its own prefixes and suffixes,
//! never the list of unrelated entries in the manifest.

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub(super) struct Patterns {
    exact: HashMap<String, Vec<usize>>,
    // A trie starting at node 0. Read the prefix forwards, cross the star
    // (None), then read the suffix backwards. Only terminal nodes have rules.
    next: HashMap<(usize, Option<char>), usize>,
    rules: HashMap<usize, Vec<usize>>,
    targets: Vec<Vec<String>>,
}

impl Patterns {
    pub fn add(&mut self, key: &str, targets: Vec<String>) {
        let id = self.targets.len();
        self.targets.push(targets);
        let Some((prefix, suffix)) = key.split_once('*') else {
            self.exact.entry(key.to_owned()).or_default().push(id);
            return;
        };
        let mut node = 0;
        for part in prefix
            .chars()
            .map(Some)
            .chain([None])
            .chain(suffix.chars().rev().map(Some))
        {
            let new = self.next.len() + 1;
            node = *self.next.entry((node, part)).or_insert(new);
        }
        self.rules.entry(node).or_default().push(id);
    }

    // In imports and exports a literal key takes priority even when the
    // specifier itself contains a star.
    pub fn add_conditional(&mut self, key: &str, targets: Vec<String>) {
        if key.contains('*') {
            self.exact
                .entry(key.to_owned())
                .or_default()
                .push(self.targets.len());
        }
        self.add(key, targets);
    }

    fn step(&self, node: usize, part: Option<char>) -> Option<usize> {
        #[cfg(test)]
        super::config::probe();
        self.next.get(&(node, part)).copied()
    }

    /// Rule number, prefix length and the part that the star stands for.
    /// Keep the original order even across different compiler versions.
    fn matches<'a>(&self, name: &'a str, exact_first: bool) -> Vec<(usize, usize, &'a str)> {
        #[cfg(test)]
        super::config::probe();
        let mut hits = Vec::new();
        if let Some(ids) = self.exact.get(name) {
            hits.extend(ids.iter().map(|&id| (id, usize::MAX, "")));
            if exact_first {
                return hits;
            }
        }
        let mut node = 0;
        let mut rest = name;
        loop {
            if let Some(mut end) = self.step(node, None) {
                let mut middle = rest;
                loop {
                    if let Some(ids) = self.rules.get(&end) {
                        hits.extend(ids.iter().map(|&id| (id, name.len() - rest.len(), middle)));
                    }
                    let Some(c) = middle.chars().next_back() else {
                        break;
                    };
                    let Some(next) = self.step(end, Some(c)) else {
                        break;
                    };
                    middle = &middle[..middle.len() - c.len_utf8()];
                    end = next;
                }
            }
            let Some(c) = rest.chars().next() else { break };
            let Some(next) = self.step(node, Some(c)) else {
                break;
            };
            rest = &rest[c.len_utf8()..];
            node = next;
        }
        hits.sort_unstable_by_key(|&(id, ..)| id);
        hits
    }

    /// For tsconfig paths the longest prefix wins, with the last such rule
    /// breaking a tie. A literal match wins over every prefix.
    pub fn best<'a>(&self, name: &'a str) -> Option<(&'a str, &[String])> {
        let (id, _, middle) = self
            .matches(name, true)
            .into_iter()
            .max_by_key(|&(_, len, _)| len)?;
        Some((middle, &self.targets[id]))
    }

    /// Imports and exports prefer an exact match. For typesVersions retain
    /// every matching rule, including patterns beside an exact match.
    pub fn paths(&self, name: &str, exact_first: bool) -> Vec<String> {
        let mut found = Vec::new();
        for (id, _, middle) in self.matches(name, exact_first) {
            found.extend(self.targets[id].iter().map(|t| t.replace('*', middle)));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_acc_002_patterns_preserve_precedence_and_version_order() {
        let mut patterns = Patterns::default();
        for (key, target) in [
            ("*é", "first/*"),
            ("α*", "second/*"),
            ("α*é", "third/*"),
            ("αé", "literal"),
            ("α*é", "other-version/*"),
        ] {
            patterns.add(key, vec![target.into()]);
        }
        assert_eq!(patterns.paths("αé", true), ["literal"]);
        assert_eq!(
            patterns.paths("αé", false),
            ["first/α", "second/é", "third/", "literal", "other-version/"]
        );
        let (middle, best) = patterns.best("αloadé").unwrap();
        assert_eq!(middle, "load");
        assert_eq!(best, ["other-version/*"]);
    }
}
