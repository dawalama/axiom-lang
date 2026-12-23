"""Small offline scheduling oracle. Edges point from job to prerequisite."""

from itertools import product
from random import Random


SPEC = """Schedule 1..5 jobs with zero-based IDs. states and priorities each have size entries.
States are pending (0), succeeded (1), or failed (2). Priorities are integers
0..9, larger first. edges is a flat list of 0..25 (job, prerequisite) pairs
of valid IDs. Repeated pairs have no extra effect. Return [] for ANY cycle,
including a self-edge or a cycle confined to finished jobs.
Otherwise return one status per job in ID order, then append the ID of
the next job, or size when none is ready. Preserve succeeded (1) and failed (2).
For each pending job consider ALL transitive prerequisites, including those
behind a succeeded job. Any failed prerequisite means blocked (3), otherwise
any pending prerequisite means waiting (0), otherwise ready (4).
Choose the highest-priority ready job, breaking ties by smallest ID.
Inputs respect these bounds. The function must be deterministic and pure."""

EXAMPLES = [
    ((1, [0], [], [0]), [4, 0]),
    ((2, [0, 0], [], [5, 5]), [4, 4, 0]),
    ((3, [0, 0, 0], [2, 1], [1, 2, 9]), [4, 4, 0, 1]),
    ((3, [2, 1, 0], [2, 1, 1, 0], [4, 2, 5]), [2, 1, 3, 3]),
    ((2, [1, 2], [0, 1, 1, 0], [0, 0]), []),
]


RECOVERY = """Extend the snapshot scheduler. Two additional input states are allowed.
Cancelled (5) is preserved like failure and blocks pending and retry jobs
anywhere downstream, even through succeeded jobs. Retry requested (6) is an
explicit replacement for an earlier state in a new snapshot. Classify it
like pending, including as a prerequisite. A retry outputs 0, 3 or 4, never 6.
Recompute from the current inputs. A failed or cancelled ancestor still
takes precedence over waiting. For ready jobs sort by priority descending,
then retry before ordinary pending, then smallest ID. Still reject all cycles.
All earlier inputs must produce the same outputs."""

RECOVERY_EXAMPLES = [
    ((3, [5, 1, 0], [2, 1, 1, 0], [1, 2, 9]), [5, 1, 3, 3]),
    ((3, [6, 1, 0], [2, 1, 1, 0], [1, 2, 9]), [4, 1, 0, 0]),
    ((2, [0, 6], [], [5, 5]), [4, 4, 1]),
    ((2, [0, 6], [], [6, 5]), [4, 4, 0]),
    ((1, [5], [0, 0], [0]), []),
]


def oracle(size, states, edges, priorities):
    dependencies = [set() for _ in range(size)]
    for job, parent in zip(edges[::2], edges[1::2]):
        dependencies[job].add(parent)
    for via in range(size):
        for parents in dependencies:
            if via in parents:
                parents.update(dependencies[via])
    out = list(states)
    for job, parents in enumerate(dependencies):
        if job in parents:
            return []
        if states[job] in (0, 6):
            seen = {states[p] for p in parents}
            out[job] = 3 if seen & {2, 5} else 0 if seen & {0, 6} else 4
    ready = [i for i in range(size) if out[i] == 4]
    return out + [max(ready, key=lambda j: (priorities[j], states[j] == 6), default=size)]


def cases():
    for args, expected in EXAMPLES:
        yield "public", args, expected
    for n in range(1, 4):
        pairs = list(product(range(n), repeat=2))
        for mask in range(1 << len(pairs)):
            edges = [x for i, pair in enumerate(pairs) if mask & (1 << i) for x in pair]
            for states in product(range(3), repeat=n):
                for priorities in [[0] * n, list(range(n))]:
                    args = n, list(states), edges, priorities
                    yield "small", args, oracle(*args)
    rng = Random(725)
    for n in (4, 5):
        for i in range(500):
            order = rng.sample(range(n), n)
            pairs = [(a, b) for a, b in product(order, repeat=2)
                     if i % 3 == 0 or order.index(a) < order.index(b)]
            edges = [x for pair in rng.choices(pairs, k=i % 26) for x in pair]
            args = (n, rng.choices(range(3), k=n), edges, rng.choices(range(10), k=n))
            yield "larger", args, oracle(*args)


def four_job_graphs():
    """Exercise scheduling separately from rejection of cyclic inputs."""
    from itertools import permutations

    # Every DAG admits a topological order. Deduplicate graphs with several.
    graphs = set()
    for order in permutations(range(4)):
        pairs = [(job, parent) for i, job in enumerate(order) for parent in order[:i]]
        for mask in range(1 << len(pairs)):
            graphs.add(tuple(sorted(pair for i, pair in enumerate(pairs) if mask & (1 << i))))
    return sorted(graphs)


def acyclic_cases():
    for graph in four_job_graphs():
        edges = [x for pair in graph for x in pair]
        for states in product(range(3), repeat=4):
            args = 4, list(states), edges, [1, 9, 9, 2]
            yield "acyclic", args, oracle(*args)


def recovery_cases():
    for args, expected in RECOVERY_EXAMPLES:
        yield "recovery_public", args, expected
    # All state vectors with a cancellation or retry over every four-job DAG.
    for graph in four_job_graphs():
        edges = [x for pair in graph for x in pair]
        for states in product((0, 1, 2, 5, 6), repeat=4):
            if max(states) < 5:
                continue
            args = 4, list(states), edges, [1, 9, 9, 2]
            yield "recovery_dag", args, oracle(*args)
    rng = Random(229)
    for i in range(1000):
        n = 1 + i % 5
        states = rng.choices([0, 1, 2, 5, 6], k=n)
        states[i % n] = 5 + i % 2
        args = n, states, rng.choices(range(n), k=2 * (i % 26)), rng.choices(range(10), k=n)
        yield "recovery_mixed", args, oracle(*args)
