//! Frontier input tokens and cost of one run, by sections 4.2 and 4.3 of the
//! evaluation protocol (EXP-COST-001).
//!
//! Costs are list prices for comparison. Runs use subscriptions and are not
//! billed this way.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::usage::{Cli, Request, Scope, Tokens};

/// USD per million tokens.
struct Rates {
    uncached: f64,
    read: f64,
    short: f64,
    long: f64,
    output: f64,
}

const fn rates(uncached: f64, read: f64, short: f64, long: f64, output: f64) -> Rates {
    Rates {
        uncached,
        read,
        short,
        long,
        output,
    }
}

struct Price {
    model: &'static str,
    base: Rates,
    /// Rates for a request with more input than this.
    above: Option<(u64, Rates)>,
}

/// The vendors' list prices as read on 2026-12-22 (protocol 4.3). A row is
/// added by amending the protocol first.
const PRICES: [Price; 3] = [
    Price {
        model: "claude-opus-5-6",
        base: rates(4.0, 0.2, 5.0, 8.0, 20.0),
        above: None,
    },
    Price {
        model: "claude-haiku-5-5",
        base: rates(0.1, 0.01, 0.125, 0.2, 0.5),
        above: Some((100_000, rates(0.5, 0.05, 0.625, 1.0, 2.5))),
    },
    Price {
        model: "gpt-6.3-astra",
        base: rates(8.0, 0.4, 10.0, 20.0, 40.0),
        above: Some((272_000, rates(16.0, 0.8, 20.0, 40.0, 60.0))),
    },
];

fn price(model: &str) -> Option<&'static Price> {
    PRICES.iter().find(|p| p.model == model)
}

/// A model with no known price counts as frontier.
fn is_frontier(model: &str, parent: &str) -> bool {
    match (price(model), price(parent)) {
        (Some(model), Some(parent)) => model.base.uncached >= parent.base.uncached / 2.0,
        _ => true,
    }
}

/// The parts of a recorded `usage` that this needs.
#[derive(Debug, Clone, Deserialize)]
pub struct Used {
    pub cli: Cli,
    pub basis: String,
    pub parent: Tokens,
    pub tree: Tokens,
    pub tree_by_model: Option<BTreeMap<String, Tokens>>,
    pub requests: Vec<Request>,
    #[serde(default)]
    pub retries_seen: u64,
}

/// A figure, and whether the true one can be higher.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Figure {
    pub value: f64,
    pub at_least: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Cost {
    /// Frontier input tokens.
    pub fit: Option<Figure>,
    /// Its parts by cache use. They add up to it, and so do the two by role.
    pub fit_uncached: Option<Figure>,
    pub fit_read: Option<Figure>,
    pub fit_write: Option<Figure>,
    pub fit_parent: Option<Figure>,
    pub fit_delegates: Option<Figure>,
    /// Input of models too cheap to count as frontier.
    pub delegate_input: Option<Figure>,
    /// Input and output of every model.
    pub tokens: Option<Figure>,
    pub observed_usd: Option<Figure>,
    /// Without the head start of a prompt that an earlier run had cached.
    pub normalized_usd: Option<Figure>,
    /// A cache write without its split was priced at the long rate.
    pub split_missing: bool,
}

/// `complete` runs have to report every field that a figure needs. For one
/// that was stopped, what it did report gives a lower bound.
struct Pricer {
    cli: Cli,
    complete: bool,
    split_missing: bool,
}

impl Pricer {
    fn need(&self, value: Option<u64>) -> Option<f64> {
        match value {
            Some(value) => Some(value as f64),
            None if self.complete => None,
            None => Some(0.0),
        }
    }

    fn rates(&self, model: &str, tokens: &Tokens) -> Option<&'static Rates> {
        let price = price(model)?;
        let input = self.need(tokens.input_total)?;
        Some(match &price.above {
            Some((limit, above)) if input > *limit as f64 => above,
            _ => &price.base,
        })
    }

    /// USD millionths for the input side of `tokens`.
    fn input(&mut self, rates: &Rates, tokens: &Tokens) -> Option<f64> {
        let write = match (self.cli, tokens.cache_write_short, tokens.cache_write_long) {
            // Codex does not report the kind of a write.
            (Cli::Codex, ..) => self.need(tokens.cache_write)? * rates.short,
            (Cli::Claude, Some(short), Some(long)) => {
                short as f64 * rates.short + long as f64 * rates.long
            }
            (Cli::Claude, ..) => {
                self.split_missing |= tokens.cache_write != Some(0);
                self.need(tokens.cache_write)? * rates.long
            }
        };
        let uncached = self.need(tokens.uncached)? * rates.uncached;
        let read = self.need(tokens.cache_read)? * rates.read;
        Some(uncached + read + write)
    }

    fn output(&self, rates: &Rates, tokens: &Tokens) -> Option<f64> {
        Some(self.need(tokens.output)? * rates.output)
    }

    /// What the first request's cached input adds if priced as a write of the
    /// kind that request made.
    fn head_start(&self, rates: &Rates, first: &Tokens) -> Option<f64> {
        let only_short = matches!(
            (first.cache_write_short, first.cache_write_long),
            (Some(1..), Some(0))
        );
        let write = if self.cli == Cli::Codex || only_short {
            rates.short
        } else {
            rates.long
        };
        Some(self.need(first.cache_read)? * (write - rates.read))
    }
}

fn less(all: &Tokens, part: &Tokens) -> Tokens {
    let minus = |a: Option<u64>, b: Option<u64>| a?.checked_sub(b?);
    Tokens {
        uncached: minus(all.uncached, part.uncached),
        cache_read: minus(all.cache_read, part.cache_read),
        cache_write: minus(all.cache_write, part.cache_write),
        cache_write_short: minus(all.cache_write_short, part.cache_write_short),
        cache_write_long: minus(all.cache_write_long, part.cache_write_long),
        input_total: minus(all.input_total, part.input_total),
        output: minus(all.output, part.output),
        reasoning_output: minus(all.reasoning_output, part.reasoning_output),
    }
}

impl Used {
    /// Figures for a run whose pinned parent model is `parent`.
    pub fn cost(&self, parent: &str, timed_out: bool) -> Cost {
        // A Codex run that reconnected can have lost a response, which is in
        // none of its counts, so it has no figures. One that timed out has
        // lower bounds, whatever total it gave (protocol section 6).
        let lost = self.cli == Cli::Codex && self.retries_seen > 0 && !timed_out;
        let complete = self.basis == "final";
        let figure = |value: f64| Figure {
            value,
            at_least: timed_out || !complete,
        };
        let input = |want: bool, field: fn(&Tokens) -> Option<u64>| -> Option<Figure> {
            let of = |model: &str, tokens: &Tokens| match is_frontier(model, parent) == want {
                true => field(tokens).map(|t| t as f64),
                false => Some(0.0),
            };
            let total = match &self.tree_by_model {
                Some(models) => models.iter().map(|(m, t)| of(m, t)).sum::<Option<f64>>()?,
                None if complete => return None,
                None => self.seen(parent, of)?,
            };
            Some(figure(total))
        };
        let tokens = match (self.tree.input_total, self.tree.output) {
            (Some(input), Some(output)) => Some(figure((input + output) as f64)),
            _ if complete => None,
            _ => self
                .seen(parent, |_, t| {
                    Some((t.input_total? + t.output.unwrap_or(0)) as f64)
                })
                .map(figure),
        };
        if lost {
            // What it did report still counts towards the limit on tokens.
            return Cost {
                tokens: tokens.map(|t| Figure {
                    at_least: true,
                    ..t
                }),
                ..Cost::default()
            };
        }
        let mut pricer = Pricer {
            cli: self.cli,
            complete,
            split_missing: false,
        };
        let usd = self.usd(&mut pricer, parent);
        let fit = input(true, |t| t.input_total);
        let fit_parent = match self.parent.input_total {
            Some(total) => Some(figure(total as f64)),
            None if complete => None,
            None => fit.map(|_| {
                let mine = self.requests.iter().filter(|r| r.scope == Scope::Parent);
                figure(mine.filter_map(|r| r.tokens.input_total).sum::<u64>() as f64)
            }),
        };
        let fit_delegates = fit
            .zip(fit_parent)
            .map(|(all, parent)| figure(all.value - parent.value));
        Cost {
            fit,
            fit_uncached: input(true, |t| t.uncached),
            fit_read: input(true, |t| t.cache_read),
            fit_write: input(true, |t| t.cache_write),
            fit_parent,
            fit_delegates,
            delegate_input: input(false, |t| t.input_total),
            tokens,
            observed_usd: usd.map(|(observed, _)| figure(observed / 1e6)),
            normalized_usd: usd.map(|(_, normalized)| figure(normalized / 1e6)),
            split_missing: pricer.split_missing,
        }
    }

    /// Adds up the responses of a run that was stopped. None if it has none.
    fn seen(&self, parent: &str, of: impl Fn(&str, &Tokens) -> Option<f64>) -> Option<f64> {
        let model = |r: &Request| r.model.clone().unwrap_or_else(|| parent.into());
        let known = self
            .requests
            .iter()
            .filter_map(|r| of(&model(r), &r.tokens));
        known.reduce(|a, b| a + b)
    }

    /// Observed and normalized cost, in millionths of a USD.
    fn usd(&self, pricer: &mut Pricer, parent: &str) -> Option<(f64, f64)> {
        let first = self.requests.iter().find(|r| r.scope == Scope::Parent)?;
        let mut observed = 0.0;
        for request in &self.requests {
            let model = request.model.as_deref()?;
            let rates = pricer.rates(model, &request.tokens)?;
            observed += pricer.input(rates, &request.tokens)?;
            if self.cli == Cli::Codex {
                observed += pricer.output(rates, &request.tokens)?;
            }
        }
        if self.cli == Cli::Codex {
            // Each response has its own record, delegates included.
            let seen: Option<u64> = self.requests.iter().map(|r| r.tokens.input_total).sum();
            if pricer.complete && (seen.is_none() || seen != self.tree.input_total) {
                return None;
            }
        } else {
            // Claude gives the parent's output, and everything else, only as
            // totals.
            observed += pricer.output(pricer.rates(parent, &Tokens::ZERO)?, &self.parent)?;
            match &self.tree_by_model {
                Some(models) => {
                    for (model, all) in models {
                        let rest = match model == parent {
                            true => less(all, &self.parent),
                            false => *all,
                        };
                        if rest.input_total == Some(0) && rest.output == Some(0) {
                            continue;
                        }
                        let rates = pricer.rates(model, &rest)?;
                        observed += pricer.input(rates, &rest)? + pricer.output(rates, &rest)?;
                    }
                }
                None if pricer.complete => return None,
                None => {}
            }
        }
        let rates = pricer.rates(first.model.as_deref()?, &first.tokens)?;
        Some((
            observed,
            observed + pricer.head_start(rates, &first.tokens)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPUS: &str = "claude-opus-5-6";
    const HAIKU: &str = "claude-haiku-5-5";
    const ASTRA: &str = "gpt-6.3-astra";

    /// uncached, read, write, and the short and long parts of the write.
    fn input(u: u64, r: u64, w: u64, split: Option<(u64, u64)>) -> Tokens {
        Tokens {
            uncached: Some(u),
            cache_read: Some(r),
            cache_write: Some(w),
            cache_write_short: split.map(|s| s.0),
            cache_write_long: split.map(|s| s.1),
            input_total: Some(u + r + w),
            ..Tokens::default()
        }
    }

    fn with_output(tokens: Tokens, output: u64) -> Tokens {
        Tokens {
            output: Some(output),
            ..tokens
        }
    }

    fn request(scope: Scope, model: &str, tokens: Tokens) -> Request {
        Request {
            scope,
            model: Some(model.into()),
            tokens,
        }
    }

    fn used(cli: Cli, parent: Tokens, models: &[(&str, Tokens)], requests: Vec<Request>) -> Used {
        let sum = |f: fn(&Tokens) -> Option<u64>| models.iter().map(|(_, t)| f(t)).sum();
        Used {
            cli,
            basis: "final".into(),
            parent,
            tree: Tokens {
                input_total: sum(|t| t.input_total),
                output: sum(|t| t.output),
                ..Tokens::default()
            },
            tree_by_model: Some(models.iter().map(|(m, t)| (m.to_string(), *t)).collect()),
            requests,
            retries_seen: 0,
        }
    }

    fn is(figure: Option<Figure>, expected: f64) {
        let figure = figure.expect("a known figure");
        assert!((figure.value - expected).abs() < 1e-9, "{figure:?}");
        assert!(!figure.at_least);
    }

    /// The harder example of protocol 4.5.
    fn harder() -> Used {
        let parent = with_output(input(15, 2500, 600, Some((0, 600))), 200);
        let opus = with_output(input(35, 2800, 1000, Some((400, 600))), 240);
        let haiku = with_output(input(1000, 0, 0, None), 50);
        let first = input(10, 1000, 500, Some((0, 500)));
        let second = input(5, 1500, 100, None);
        let requests = [first, second].map(|t| request(Scope::Parent, OPUS, t));
        used(
            Cli::Claude,
            parent,
            &[(OPUS, opus), (HAIKU, haiku)],
            requests.into(),
        )
    }

    #[test]
    fn exp_cost_001_the_protocols_smoke_example_is_exact() {
        let total = with_output(input(4, 41_735, 2964, Some((0, 2964))), 118);
        let requests = [
            input(2, 19_456, 2823, Some((0, 2823))),
            input(2, 22_279, 141, Some((0, 141))),
        ];
        let requests = requests.map(|t| request(Scope::Parent, OPUS, t));
        let cost = used(Cli::Claude, total, &[(OPUS, total)], requests.into()).cost(OPUS, false);
        is(cost.fit, 44_703.0);
        is(cost.observed_usd, 0.034435);
        assert!(!cost.split_missing);

        let requests = [
            with_output(input(3012, 8064, 0, None), 0),
            with_output(input(139, 11_073, 0, None), 0),
        ];
        let total = with_output(input(3151, 19_137, 0, None), 0);
        let requests = requests.map(|t| request(Scope::Parent, ASTRA, t));
        let cost = used(Cli::Codex, total, &[(ASTRA, total)], requests.into()).cost(ASTRA, false);
        is(cost.fit, 22_288.0);
        assert!(!cost.split_missing, "the split does not apply to Codex");
    }

    #[test]
    fn exp_cost_001_the_protocols_harder_example_is_exact() {
        let cost = harder().cost(OPUS, false);
        is(cost.fit, 3835.0);
        is(cost.fit_uncached, 35.0);
        is(cost.fit_read, 2800.0);
        is(cost.fit_write, 1000.0);
        is(cost.fit_parent, 3115.0);
        is(cost.fit_delegates, 720.0);
        is(cost.delegate_input, 1000.0);
        is(cost.observed_usd, 0.012425);
        is(cost.normalized_usd, 0.020225);
        assert!(cost.split_missing);

        // "If the cache_read of request 2 were missing instead ..."
        let mut missing = harder();
        for tokens in [
            &mut missing.requests[1].tokens,
            &mut missing.parent,
            &mut missing.tree,
            missing
                .tree_by_model
                .as_mut()
                .unwrap()
                .get_mut(OPUS)
                .unwrap(),
        ] {
            (tokens.cache_read, tokens.input_total) = (None, None);
        }
        let cost = missing.cost(OPUS, false);
        assert_eq!(cost.fit, None);
        assert_eq!(cost.tokens, None);
        assert_eq!(cost.observed_usd, None);
        assert_eq!(cost.normalized_usd, None);
    }

    #[test]
    fn exp_cost_001_the_size_of_a_request_sets_its_rate() {
        let small = with_output(input(272_000, 0, 0, None), 10);
        let large = with_output(input(272_001, 0, 0, None), 10);
        let total = with_output(input(544_001, 0, 0, None), 20);
        let requests = vec![
            request(Scope::Parent, ASTRA, small),
            request(Scope::Delegate, ASTRA, large),
        ];
        let cost = used(Cli::Codex, small, &[(ASTRA, total)], requests).cost(ASTRA, false);
        let expected = 272_000.0 * 8.0 + 10.0 * 40.0 + 272_001.0 * 16.0 + 10.0 * 60.0;
        is(cost.observed_usd, expected / 1e6);
    }

    #[test]
    fn exp_cost_001_an_unlisted_model_is_frontier_and_has_no_cost() {
        let mut run = harder();
        let models = run.tree_by_model.as_mut().unwrap();
        let haiku = models.remove(HAIKU).unwrap();
        models.insert("claude-new".into(), haiku);
        let cost = run.cost(OPUS, false);
        is(cost.fit, 4835.0);
        assert_eq!(cost.observed_usd, None);
    }

    #[test]
    fn exp_cost_001_a_stopped_run_gives_lower_bounds_and_a_lost_response_none() {
        let mut stopped = harder();
        stopped.basis = "interrupted".into();
        (stopped.parent, stopped.tree) = (Tokens::default(), Tokens::default());
        stopped.tree_by_model = None;
        let cost = stopped.cost(OPUS, false);
        let at_least = |value| {
            Some(Figure {
                value,
                at_least: true,
            })
        };
        assert_eq!(cost.fit, at_least(3115.0));
        assert_eq!(cost.fit_read, at_least(2500.0));
        assert_eq!(cost.fit_parent, at_least(3115.0));
        assert_eq!(cost.fit_delegates, at_least(0.0));
        assert_eq!(cost.tokens, at_least(3115.0));
        assert!((cost.observed_usd.unwrap().value - 0.00536).abs() < 1e-9);
        stopped.requests.clear();
        assert_eq!(
            stopped.cost(OPUS, false),
            Cost::default(),
            "nothing was recorded"
        );

        let tokens = with_output(input(10, 0, 0, None), 1);
        let requests = vec![request(Scope::Parent, ASTRA, tokens)];
        let mut lost = used(Cli::Codex, tokens, &[(ASTRA, tokens)], requests);
        is(lost.cost(ASTRA, false).fit, 10.0);
        lost.retries_seen = 1;
        let cost = lost.cost(ASTRA, false);
        assert_eq!((cost.fit, cost.observed_usd), (None, None));
        assert_eq!(cost.tokens, at_least(11.0));
        // A total does not make a run that timed out exact.
        let cost = lost.cost(ASTRA, true);
        assert_eq!(cost.fit, at_least(10.0));
        assert_eq!(cost.tokens, at_least(11.0));
        assert!(cost.normalized_usd.unwrap().at_least);
        lost.basis = "interrupted".into();
        assert_eq!(lost.cost(ASTRA, true).fit, at_least(10.0));
    }
}
