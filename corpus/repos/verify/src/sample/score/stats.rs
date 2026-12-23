//! Exact binomial intervals, and the figures of a language from its two repositories.
//! The kinds are in `docs/evaluation/unseen-code.md` under "What is reported".

use serde_json::{json, Value};

/// The chance of at most `most` cases out of `of` at the share `p`.
fn at_most(most: usize, of: usize, p: f64) -> f64 {
    if most >= of || p <= 0.0 {
        return 1.0;
    }
    if p >= 1.0 {
        return 0.0;
    }
    let (yes, no) = (p.ln(), (1.0 - p).ln());
    // The logarithm of the number of ways, from one case to the next.
    let (mut ways, mut sum) = (0.0, 0.0);
    for k in 0..=most {
        sum += (ways + k as f64 * yes + (of - k) as f64 * no).exp();
        ways += ((of - k) as f64).ln() - ((k + 1) as f64).ln();
    }
    sum.min(1.0)
}

/// The share at which `falls`, which gets smaller with the share, reaches `level`.
fn crossing(level: f64, falls: impl Fn(f64) -> f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..80 {
        let middle = (low + high) / 2.0;
        if falls(middle) > level {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

/// The largest share that `cases` out of `of` do not rule out, if `error` is the chance of being
/// wrong. `of` is not 0.
pub fn upper(cases: usize, of: usize, error: f64) -> f64 {
    if cases >= of {
        return 1.0;
    }
    crossing(error, |p| at_most(cases, of, p))
}

/// The two-sided interval of Clopper and Pearson. The lower end is the upper one of the others.
pub fn interval(cases: usize, of: usize, error: f64) -> [f64; 2] {
    let lower = 1.0 - upper(of - cases, of, error / 2.0);
    [lower, upper(cases, of, error / 2.0)]
}

/// Cases out of all of them, in one repository.
pub type Count = (usize, usize);

fn rounded(share: f64) -> Value {
    json!((share * 10_000.0).round() / 10_000.0)
}

/// One repository's share. An empty subset has none.
fn own((cases, of): Count) -> Value {
    let mut value = json!({"count": cases, "of": of, "share": null, "interval": null});
    if of > 0 {
        value["share"] = rounded(cases as f64 / of as f64);
        value["interval"] = interval(cases, of, 0.05).map(rounded).to_vec().into();
    }
    value
}

/// Both repositories, and the average of their shares for the language. `full` is the quota if
/// the figure is about all cases and not about a subset.
pub fn figure(counts: [Count; 2], full: Option<usize>) -> Value {
    let [(a, all_a), (b, all_b)] = counts;
    let language = if all_a == 0 || all_b == 0 {
        // The other repository alone does not speak for the language.
        json!({"share": null, "interval": null, "kind": "undefined"})
    } else {
        let share = (a as f64 / all_a as f64 + b as f64 / all_b as f64) / 2.0;
        let (ends, kind) = if full == Some(all_a) && full == Some(all_b) {
            (interval(a + b, all_a + all_b, 0.05), "both together")
        } else {
            let [one, two] = counts.map(|(cases, of)| interval(cases, of, 0.025));
            let ends = [(one[0] + two[0]) / 2.0, (one[1] + two[1]) / 2.0];
            (ends, "average of the ends")
        };
        json!({"share": rounded(share), "interval": ends.map(rounded).to_vec(), "kind": kind})
    };
    json!({"repositories": counts.map(own).to_vec(), "language": language})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(found: f64, expected: f64) {
        assert!((found - expected).abs() < 5e-7, "{found} {expected}");
    }

    /// The expected values are roots of the binomial sum in whole numbers, found by a program
    /// that shares no code with this one. See the pull request.
    #[test]
    fn exp_acc_001_the_intervals_are_the_exact_ones() {
        close(upper(0, 77, 0.05), 0.03815851);
        close(upper(1, 77, 0.05), 0.06013095);
        close(upper(3, 154, 0.05), 0.04957605);
        close(upper(4, 154, 0.05), 0.05844932);
        close(upper(0, 10, 0.05), 0.25886555);
        close(upper(0, 5, 0.05), 0.45071973);
        close(upper(0, 20, 0.05), 0.13910834);
        let [low, high] = interval(0, 50, 0.05);
        close(low, 0.00000000);
        close(high, 0.07112174);
        let [low, high] = interval(45, 50, 0.05);
        close(low, 0.78186463);
        close(high, 0.96672491);
        let [low, high] = interval(50, 50, 0.05);
        close(low, 0.92887826);
        close(high, 1.00000000);
        let [low, high] = interval(90, 100, 0.05);
        close(low, 0.82377740);
        close(high, 0.95099531);
        let [low, high] = interval(36, 40, 0.05);
        close(low, 0.76336260);
        close(high, 0.97207458);
        let [low, high] = interval(77, 154, 0.05);
        close(low, 0.41846196);
        close(high, 0.58153804);
    }

    /// The example in the plan: 10 of 10 and 20 of 40 give 75%, and 48% to 84%.
    #[test]
    fn exp_acc_001_a_subset_averages_the_ends_of_wider_intervals() {
        let language = |counts, full| figure(counts, full)["language"].clone();
        let subset = language([(10, 10), (20, 40)], None);
        let expected = json!({"share": 0.75, "interval": [0.4815, 0.8411],
            "kind": "average of the ends"});
        assert_eq!(subset, expected);
        // Also where the numbers are equal, or one of them is not the quota.
        for (counts, full) in [
            ([(9, 10), (8, 10)], None),
            ([(9, 10), (8, 9)], Some(10)),
            ([(8, 9), (8, 9)], Some(10)),
        ] {
            assert_eq!(language(counts, full)["kind"], "average of the ends");
        }
        let both = language([(45, 50), (45, 50)], Some(50));
        assert_eq!(both["interval"], json!([0.8238, 0.951]));
        // One repository alone does not speak for the language.
        assert_eq!(language([(0, 0), (3, 4)], None)["kind"], "undefined");
    }
}
