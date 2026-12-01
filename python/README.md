# everystate for Python

The everystate model checker in the Python process. A check returns data, not text: the verdict,
the trace, the state graph in columns, and Mermaid text for a diagram.

```python
import everystate as es

r = es.check("specs/Charge.tla", graph=True)       # reads specs/Charge.cfg
r.status, r.property, r.distinct, r.is_passed
for step in r.trace:                                  # a witness when a property fails
    print(step.action and step.action.label, step.state)
g = r.graph                                           # every state and every transition
g.state(0), list(g.edges())[:3], g.actions[0].args
print(r.mermaid())                                    # the default diagram (stateDiagram-v2)
```

- `check(spec, *, config=None, modules=None, module_dirs=(), deadlock=None, graph=False, workers=None)`.
  `modules` maps module names to source text, so a spec can come from memory. `workers=None`
  uses one thread per core; the result is the same for each number of workers.
- Values are Python values: `int`, `bool`, `str`, `tuple` (sequences), `frozenset` (sets),
  `Record`, `Function` and `ModelValue`.
- `Graph` is columnar. State `i` has the value `columns[v][cells[i * len(variables) + v]]`.
  Each column keeps each distinct value once and builds it as a Python object when it is first read.
  Edge `e` goes from `src[e]` to `dst[e]` by `actions[act[e]]`.
- `CheckResult.stopped` is `"exit"` when the spec stopped the search with `TLCSet("exit", TRUE)`;
  then `exhaustive` is false. `vacuous` is true when the spec has no initial state.

## Build and test

```sh
cd python
python -m venv .venv && .venv/bin/pip install maturin pytest hypothesis
.venv/bin/maturin develop --release
.venv/bin/python -m pytest tests
```

`tests/corpus/` has 20 specs (Paxos, Bakery, EWD840, TwoPhase and others). TLC 2.19 checked
each verdict and count; `manifest.json` lists the one difference (depth of an empty initial set).
The Mermaid tests parse every diagram with Mermaid 11 (`tests/js/`, needs Node).

## Speed

Apple M-series, 14 cores. "CLI + DOT" runs `everystate -json -dump dot,actionlabels` and
parses the DOT file in Python, which is how a Python program got the graph before.

| spec | states | CLI + DOT | `check(graph=True)` | speed-up |
|---|---:|---:|---:|---:|
| Bakery | 655,200 | 90.1 s | 1.77 s | 51x |
| RetryGridLarge | 251,206 | 1.23 s | 74 ms | 17x |
| OrderedBusLarge | 614,656 | 16.0 s | 1.20 s | 13x |
| Jobs (5 workers) | 419,904 | 5.0 s | 298 ms | 17x |
| a 68-state spec | 68 | 4.3 ms | 0.30 ms (`workers=1`) | 14x |

A check without the graph is 2-5x faster than the CLI. A small check costs about 0.3 ms;
for many small checks, give `workers=1`, because starting the worker threads costs about 0.3 ms.

## Release

Set `python/Cargo.toml` to the engine version. When the binding needs engine fixes that are only in pending changesets, use the next version that those changesets will release. Tag the commit `python-v<version>` and push the
tag. The `Python wheels` workflow tests the wheel of each platform against `python/tests` and
publishes the wheels in the GitHub release of the tag.

If GitHub gives the fork no macOS runner, the release goes out without the macOS wheel. Build,
test and upload it on an Apple silicon Mac:

```bash
cd python
MACOSX_DEPLOYMENT_TARGET=11.0 maturin build --release --out dist
python -m venv /tmp/smoke && /tmp/smoke/bin/pip install dist/*.whl pytest hypothesis
(cd tests && /tmp/smoke/bin/python -m pytest -q --import-mode=importlib .)
gh release upload python-v<version> dist/everystate-<version>-cp310-abi3-macosx_11_0_arm64.whl
```
