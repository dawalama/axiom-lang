"""Independent oracle for small version resolution tasks. No package downloads."""

from itertools import product


def valid(size, roots, edges, versions):
    """A solution contains exactly the packages reachable from requested roots."""
    if len(versions) != size or any(type(v) is not int or v not in (0, 1, 2) for v in versions):
        return False
    pending = list(roots)
    reached = set()
    while pending:
        package, low, high = pending.pop()
        version = versions[package]
        if not low <= version <= high:
            return False
        if package in reached:
            continue
        reached.add(package)
        pending.extend(
            (target, lo, hi)
            for owner, release, target, lo, hi in edges
            if owner == package and release == version
        )
    return reached == {i for i, v in enumerate(versions) if v}


def resolve(size, roots, edges, preferred):
    """Enumerate at most 243 assignments, ranking retained versions before recency."""
    if not 1 <= size <= 5 or len(preferred) != size:
        raise ValueError("expected 1 to 5 packages with one preference per package")

    def rank(versions):
        retained = sum(v != 0 and v == old for v, old in zip(versions, preferred))
        return retained, versions

    candidates = (
        versions for versions in product(range(3), repeat=size)
        if valid(size, roots, edges, versions)
    )
    return list(max(candidates, key=rank, default=()))


API = {
    "python": "def calculate(size: int, roots: list[int], edges: list[int], preferred: list[int]) -> list[int]",
    "typescript": "export function calculate(size:number, roots:number[], edges:number[], preferred:number[]):number[]",
    "rust": "pub fn calculate(size:u64, roots:Vec<u64>, edges:Vec<u64>, preferred:Vec<u64>) -> Vec<u64>",
    "axiom": "pub fn calculate(size: U64, roots: List[U64], edges: List[U64], preferred: List[U64]) -> List[U64]",
}

STAGES = [
    """Resolve 1..5 packages numbered 0..size-1, each available at versions 1 and 2.
roots is a flat list of up to 6 triples (package, low, high). Require every
listed package within all its inclusive ranges. Inputs are valid integers.
edges is empty. preferred contains size zeros. Return a list in package order
with the selected version or 0 for absent packages. Include only required
packages. Choose the lexicographically largest valid list, or [] if impossible.
Do not mutate inputs. calculate(2,[1,1,2,1,1,1],[],[0,0]) returns [0,1].""",
    """edges can now contain up to 20 flat groups of five integers
(owner, version, dependency, low, high). Selecting that owner version
requires the dependency in the inclusive range. Follow these rules transitively.
Include exactly the packages reachable from roots via selected versions.
For now edges form chains with at most one outgoing edge per version, no cycles.
calculate(3,[0,1,2],[0,2,1,1,1,1,1,2,2,2],[0,0,0]) returns [2,1,2].""",
    """Allow any acyclic dependency graph. Multiple requirements can constrain
the same package. Reconsider earlier choices when constraints conflict.
calculate(2,[0,1,2,1,1,1],[0,2,1,2,2],[0,0]) returns [1,1].""",
    """Allow cycles, including self-dependencies. Every constraint still applies,
even on an already visited package. Unreachable cycles stay absent.
calculate(2,[0,1,2],[0,2,1,2,2,1,2,0,1,1],[0,0]) returns [1,0].""",
    """preferred can now contain 0, 1 or 2 for each package. Maximize the number
of selected versions equal to nonzero preferences. Break ties by the original
lexicographic rule. Preferences never require a package.
calculate(2,[0,1,2],[],[1,2]) returns [1,0].""",
]

PUBLIC = [
    (2, [1, 1, 2, 1, 1, 1], [], [0, 0]),
    (3, [0, 1, 2], [0, 2, 1, 1, 1, 1, 1, 2, 2, 2], [0, 0, 0]),
    (2, [0, 1, 2, 1, 1, 1], [0, 2, 1, 2, 2], [0, 0]),
    (2, [0, 1, 2], [0, 2, 1, 2, 2, 1, 2, 0, 1, 1], [0, 0]),
    (2, [0, 1, 2], [], [1, 2]),
]


def oracle(size, roots, edges, preferred):
    def groups(values, width):
        return [values[i:i + width] for i in range(0, len(values), width)]

    return resolve(size, groups(roots, 3), groups(edges, 5), preferred)


def cases(stage):
    from random import Random

    if not 1 <= stage <= len(STAGES):
        raise ValueError("unknown resolver stage")
    rows = []
    seen = set()
    for ticket in range(1, stage + 1):
        public = PUBLIC[ticket - 1]
        rows.append(("public", public, oracle(*public)))
        rng = Random(1700 + ticket)
        for i in range(150):
            size = 1 + i % 5

            def requirement(target):
                return [target, *rng.choice(((1, 1), (1, 2), (2, 2)))]

            roots = []
            for _ in range(rng.randrange(7)):
                roots.extend(requirement(rng.randrange(size)))
            edges = []
            if ticket == 2:
                for owner in range(size - 1):
                    edges.extend([owner, rng.randint(1, 2), *requirement(owner + 1)])
            elif ticket >= 3 and (size > 1 or ticket >= 4):
                for _ in range(rng.randint(1, 20)):
                    if ticket == 3:
                        owner, target = sorted(rng.sample(range(size), 2))
                    else:
                        owner, target = rng.randrange(size), rng.randrange(size)
                    edges.extend([owner, rng.randint(1, 2), *requirement(target)])
            preferred = [rng.randrange(3) for _ in range(size)] if ticket == 5 else [0] * size
            row = (size, roots, edges, preferred)
            key = (size, tuple(roots), tuple(edges), tuple(preferred))
            if key not in seen and row not in PUBLIC:
                rows.append((str(ticket), row, oracle(*row)))
                seen.add(key)
    return rows
