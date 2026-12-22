"""Prints the values that src/grading/numpy.rs and tests/grading.rs expect.

Needs NumPy 2.5.5. The batches are computed here independently of the Rust code.
"""

from hashlib import sha256

import numpy as np

SEED = 20261222


def text(values):
    return " ".join(map(str, values)) + "\n"


def digest(name, lines):
    print(name, sha256("".join(lines).encode()).hexdigest())


print("NumPy", np.__version__)
for n in (0, 1, 5, 10):
    print(n, np.random.default_rng(SEED).permutation(n).tolist())
print("choice(10, 3)", np.random.default_rng(SEED).choice(10, 3, replace=False).tolist())

pairs = []
for n in range(401):
    rng = np.random.default_rng(SEED)
    pairs += [text(rng.permutation(n)), text(rng.permutation(n))]
digest("PERMUTATIONS", pairs)
choices = ["\n"]  # nothing to choose from
for n in range(1, 401):
    choices.append(text(np.random.default_rng(SEED).choice(n, -(-n // 10), replace=False)))
digest("CHOICES", choices)
rng = np.random.default_rng(SEED)
digest("REJECTED", [text([rng.integers(0, 3_000_000_000) for _ in range(1000)])])
digest("SEEDS", [text(np.random.default_rng(s * 21_000_001).permutation(50)) for s in range(200)])


def batches(items, limit, order):
    """First fit, never two different answers to one question together."""
    found = []
    for item in (items[i] for i in order):
        for batch in found:
            if len(batch) < limit and all(b[1] != item[1] or b[2] == item[2] for b in batch):
                batch.append(item)
                break
        else:
            found.append([item])
    return [" ".join(b[0] for b in batch) + "\n" for batch in found]


# Item i belongs to answer i // pairs, and answer a to question a // answers.
for name, count, answers, pairs, limit in (
    ("SCREEN", 168, 2, 1, 10),
    ("PILOT", 32, 8, 1, 4),
    ("SUPPORT", 224, 8, 7, 10),
):
    items = sorted(
        (sha256(str(i).encode()).hexdigest()[:16], f"q{i // pairs // answers}", f"a{i // pairs}")
        for i in range(count)
    )
    rng = np.random.default_rng(SEED)
    digest(name, [line for _ in range(2) for line in batches(items, limit, rng.permutation(count))])
