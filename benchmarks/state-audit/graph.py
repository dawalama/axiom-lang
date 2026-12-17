"""Compare all three-node graphs under all six completion priorities."""
import graphlib
import hashlib
import itertools
from pathlib import Path

if not __debug__:
    raise RuntimeError("Graph checks require Python assertions")
digest = hashlib.sha256(Path(graphlib.__file__).read_bytes()).hexdigest()
if digest != "1cfcffd2270ce6b96f300671a88932a3873438d7eb74004431852439fcdd976a":
    raise RuntimeError("Expected the pinned CPython graphlib.py")
rules = [{"true": True, "false": False}[s] for s in Path("graph.txt").read_text().splitlines()]
assert len(rules) == 132


def check(edges, priority):
    nodes = range(3)
    needs = [(edges >> (3 * i)) & 7 for i in nodes]
    ts = graphlib.TopologicalSorter({
        i: [j for j in nodes if needs[i] & (1 << j)] for i in nodes
    })
    try:
        ts.prepare()
        cycle = False
    except graphlib.CycleError:
        cycle = True

    issued = done = 0
    for _ in range(4):
        expected = {i for i in nodes if rules[
            ((issued >> i) & 1) | (needs[i] << 1) | (done << 4)
        ]}
        actual = ts.get_ready()
        assert len(actual) == len(expected) and set(actual) == expected, (edges, priority, actual, expected)
        issued |= sum(1 << i for i in expected)
        assert not ts.get_ready(), (edges, priority, "duplicate issue")
        pending = issued & ~done
        assert ts.is_active() == bool(pending), (edges, priority, "activity")
        for i in nodes:
            can_finish = rules[128 + ((issued >> i) & 1) + 2 * ((done >> i) & 1)]
            if not can_finish:
                try:
                    ts.done(i)
                except ValueError:
                    continue
                raise AssertionError((edges, priority, "unexpected completion", i))
        if not pending:
            assert cycle == (done != 7), (edges, priority, "cycle")
            return
        selected = next(i for i in priority if pending & (1 << i))
        ts.done(selected)
        done |= 1 << selected
    raise AssertionError((edges, priority, "did not terminate"))


cases = 0
for graph in range(512):
    for order in itertools.permutations(range(3)):
        check(graph, order)
        cases += 1
assert cases == 3072
print("graphlib matching traces", cases)
