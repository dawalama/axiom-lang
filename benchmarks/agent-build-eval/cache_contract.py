"""Public cache policy. Neither the prompt nor the proof imports the test oracle."""

API = {
    "axiom": "pub fn step(mode: U64, age: U64, fresh: U64, refresh: U64, fallback: U64, failed: Bool) -> U64",
    "python": "def step(mode: int, age: int, fresh: int, refresh: int, fallback: int, failed: bool) -> int",
    "typescript": "export function step(mode:number, age:number, fresh:number, refresh:number, fallback:number, failed:boolean): number",
    "rust": "pub fn step(mode:u64, age:u64, fresh:u64, refresh:u64, fallback:u64, failed:bool) -> u64",
}

STAGES = [
    """Classify a cached response. All numbers are integers from 0 to 2^53-1.
Only introduced modes occur. All time thresholds are absolute ages, in seconds,
and may come in any order. Mode 1 is strict. Return 1 (serve fresh) when age is
strictly below fresh and 0 (miss) otherwise. Ignore failed, refresh and fallback.
step(1, 8, 8, 20, 30, false) returns 0.""",
    """Add mode 2. Fresh hits always win. For stale responses with age strictly
below refresh, return 2 (serve and refresh), even when failed. Otherwise miss.
step(2, 8, 8, 20, 0, true) returns 2.""",
    """Add mode 3. Follow mode 2 except when a refresh has failed and the response
is stale. In that case never schedule a refresh. Return 3 (serve fallback) through
the fallback threshold inclusive and miss after that, regardless of refresh.
step(3, 8, 8, 20, 8, true) returns 3.""",
]


def public_rules(stage):
    return "\n".join(
        [
            "Fresh always returns 1. Stale mode 1 returns 0.",
            "Stale mode 2 returns 2 before refresh, else 0.",
            "Stale mode 3 without failure follows mode 2. With failure return 3 at or below fallback, else 0.",
        ][:stage]
    )


def prefix(stage):
    clauses = []
    for mode in range(1, stage + 1):
        clauses.append((f"mode == {mode} and age < fresh", 1))
        stale = f"mode == {mode} and age >= fresh"
        if mode == 1:
            clauses.append((stale, 0))
            continue
        normal = stale
        if mode == 3:
            clauses.append((stale + " and failed and age <= fallback", 3))
            clauses.append((stale + " and failed and age > fallback", 0))
            normal += " and not failed"
        clauses.append((normal + " and age < refresh", 2))
        clauses.append((normal + " and age >= refresh", 0))
    return (
        API["axiom"]
        + "\n"
        + "".join(f"    ensures (not ({g}) or result == {r})\n" for g, r in clauses)
        + "{\n"
    )
