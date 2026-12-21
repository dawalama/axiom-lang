import json
import sys
from solution import step

for line in sys.stdin:
    s = dict(accounts={}, entries={}, marks={}, error=0)
    history = []
    for args in json.loads(line):
        s = step(s, *args)
        a = [[i, *v] for i, v in sorted(s["accounts"].items())]
        e = []
        for i, v in sorted(s["entries"].items()):
            if i != v[0]:
                raise ValueError("entry key")
            e.append(list(v))
        history.append([s["error"], a, e])
    print(json.dumps(history, allow_nan=False))
