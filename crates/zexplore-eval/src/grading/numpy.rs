//! The part of NumPy's `default_rng` that the protocol names, reproduced
//! exactly so that anyone can repeat the batches with NumPy.
//!
//! Follows NumPy 2.5.5: `SeedSequence`, `PCG64` (XSL-RR 128/64),
//! `Generator.permutation(n)` and `Generator.choice(n, k, replace=False)`.
//! NumPy may change these streams between releases, so the version matters.

/// The seed fixed in protocol sections 9.3 and 10.
pub const SEED: u32 = 20_261_222;

const MULTIPLIER: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

pub struct Rng {
    state: u128,
    increment: u128,
    /// NumPy serves 32-bit draws from one 64-bit draw, low half first.
    spare: Option<u32>,
}

impl Rng {
    pub fn new(seed: u32) -> Self {
        let words = seed_words(seed);
        let wide = |at: usize| u128::from(words[at]) << 64 | u128::from(words[at + 1]);
        let mut rng = Self {
            state: 0,
            increment: wide(2) << 1 | 1,
            spare: None,
        };
        rng.step();
        rng.state = rng.state.wrapping_add(wide(0));
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self
            .state
            .wrapping_mul(MULTIPLIER)
            .wrapping_add(self.increment);
    }

    fn next_u64(&mut self) -> u64 {
        self.step();
        let folded = (self.state >> 64) as u64 ^ self.state as u64;
        folded.rotate_right((self.state >> 122) as u32)
    }

    fn next_u32(&mut self) -> u32 {
        if let Some(high) = self.spare.take() {
            return high;
        }
        let both = self.next_u64();
        self.spare = Some((both >> 32) as u32);
        both as u32
    }

    /// Uniform in `0..=last` by Lemire's method.
    fn up_to(&mut self, last: u32) -> u32 {
        if last == 0 {
            return 0;
        }
        let Some(count) = last.checked_add(1) else {
            return self.next_u32();
        };
        let mut product = u64::from(self.next_u32()) * u64::from(count);
        if (product as u32) < count {
            let threshold = (u32::MAX - last) % count;
            while (product as u32) < threshold {
                product = u64::from(self.next_u32()) * u64::from(count);
            }
        }
        (product >> 32) as u32
    }

    /// Uniform in `0..=last` by discarding masked draws that are too large.
    fn masked_up_to(&mut self, last: u32) -> u32 {
        let mask = u32::MAX.checked_shr(last.leading_zeros()).unwrap_or(0);
        loop {
            let value = self.next_u32() & mask;
            if value <= last {
                return value;
            }
        }
    }

    /// `permutation(n)`. Unlike `choice`, it draws with a mask.
    pub fn permutation(&mut self, n: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = self.masked_up_to(u32::try_from(i).expect("fewer than 2^32 items"));
            order.swap(i, j as usize);
        }
        order
    }

    /// `choice(n, k, replace=False)`. NumPy uses another method above 10,000.
    pub fn choice(&mut self, n: usize, k: usize) -> Vec<usize> {
        assert!(k <= n && n <= 10_000, "choice of {k} from {n}");
        let mut chosen = Vec::with_capacity(k);
        for last in n - k..n {
            let value = self.up_to(u32::try_from(last).expect("at most 10,000")) as usize;
            chosen.push(if chosen.contains(&value) { last } else { value });
        }
        for i in (1..k).rev() {
            let j = self.up_to(u32::try_from(i).expect("at most 10,000"));
            chosen.swap(i, j as usize);
        }
        chosen
    }
}

/// `SeedSequence(seed).generate_state(4, uint64)`
fn seed_words(seed: u32) -> [u64; 4] {
    let mut constant: u32 = 0x43b0_d7e5;
    let mut hash = |value: u32| {
        let value = value ^ constant;
        constant = constant.wrapping_mul(0x931e_8875);
        let value = value.wrapping_mul(constant);
        value ^ value >> 16
    };
    let mut pool = [seed, 0, 0, 0].map(&mut hash);
    for from in 0..4 {
        for to in 0..4 {
            if from != to {
                let mixed = pool[to]
                    .wrapping_mul(0xca01_f9dd)
                    .wrapping_sub(hash(pool[from]).wrapping_mul(0x4973_f715));
                pool[to] = mixed ^ mixed >> 16;
            }
        }
    }
    let mut constant: u32 = 0x8b51_f9dd;
    let mut word = |i: usize| {
        let value = pool[i % 4] ^ constant;
        constant = constant.wrapping_mul(0x58f3_8ded);
        let value = value.wrapping_mul(constant);
        u64::from(value ^ value >> 16)
    };
    std::array::from_fn(|i| word(2 * i) | word(2 * i + 1) << 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::sha256;

    fn text(values: &[usize]) -> String {
        let words: Vec<_> = values.iter().map(ToString::to_string).collect();
        words.join(" ") + "\n"
    }

    // Expected values were printed by NumPy 2.5.5. See
    // tests/fixtures/numpy/vectors.py.
    #[test]
    fn exp_cov_001_permutations_match_numpy() {
        let first = |n| Rng::new(SEED).permutation(n);
        assert!(first(0).is_empty());
        assert_eq!(first(1), [0]);
        assert_eq!(first(5), [2, 3, 1, 4, 0]);
        assert_eq!(first(10), [3, 0, 6, 7, 1, 2, 9, 4, 8, 5]);
        // Two draws from one generator, as for two graders, for n = 0..=400.
        let all: String = (0..=400)
            .flat_map(|n| {
                let mut rng = Rng::new(SEED);
                [text(&rng.permutation(n)), text(&rng.permutation(n))]
            })
            .collect();
        assert_eq!(
            sha256(all.as_bytes()),
            "34ac9080ebbdecf064a3a9e0689d62dbdba69e4808a691c62bd11dfc2c0bbceb"
        );
    }

    #[test]
    fn exp_cov_001_choices_match_numpy() {
        assert_eq!(Rng::new(SEED).choice(10, 3), [0, 9, 4]);
        let all: String = (0..=400)
            .map(|n: usize| text(&Rng::new(SEED).choice(n, n.div_ceil(10))))
            .collect();
        assert_eq!(
            sha256(all.as_bytes()),
            "38fa00228d3fd215908482d352c6a0ad20cc8de34588d676a8ac6b8a6de24a4b"
        );
    }

    #[test]
    fn rejected_draws_match_numpy() {
        // About 30% of draws are rejected at this range.
        let mut rng = Rng::new(SEED);
        let all: Vec<_> = (0..1000)
            .map(|_| rng.up_to(2_999_999_999) as usize)
            .collect();
        assert_eq!(
            sha256(text(&all).as_bytes()),
            "0f3581918f55cd1bd2cb478129603ed31a25f9fb17defdc718af5a9b6d251ee7"
        );
    }

    #[test]
    fn other_seeds_match_numpy() {
        let all: String = (0..200)
            .map(|seed| text(&Rng::new(seed * 21_000_001).permutation(50)))
            .collect();
        assert_eq!(
            sha256(all.as_bytes()),
            "185301874bb9fcca1bdeb107ad1d0e66ce74779930123fbfd2b882a8f07a4c48"
        );
    }
}
