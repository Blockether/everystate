# everystate: benchmarks

What is measured: the whole process (start-up, parsing and checking) doing an exhaustive breadth-first
check of a model, one process at a time on the machine described at the end. Every engine in a table
must report the same generated and distinct state counts for a row to count.

- Against other checkers the unit is wall-clock seconds, median of 3 runs; peak RSS is the largest of
  the runs.
- Between builds or settings of everystate the unit is CPU seconds (user + system), median of 5 runs,
  the variants run in turn within each round, because the machine is shared and CPU time drifts less.
- Single runs vary by about 4 %, medians of 5 by 2 to 3 %. A difference smaller than that is noise.

Earlier measurements, the optimisation notes and the design notes that went with them are in
[docs/history/performance.md](docs/history/performance.md); their raw runs are in `bench/history/`.

## Against tla-ts and Java TLC (2026-11-27, everystate 0.4.1)

[tla-ts](https://github.com/aidenybai/tla-ts) is a TLC-compatible model checker written in TypeScript.
This section runs everystate 0.4.1 (native binary, default settings), tla-ts 0.0.10 (the npm package,
run by Node v22) and Java TLC 2026.11.06 (OpenJDK 21, `-XX:+UseParallelGC`) on the same models: the
three benchmark specifications of the tla-ts repository (Commit, Philosophers, Queue), 12 models of
tlaplus/Examples, and the tlaplus/Examples models that the Examples manifests record at 5 s or less.

- "faster than" is the other engine's time divided by everystate's.
- tla-ts and TLC get the same library path (the TLAPS and CommunityModules sources); everystate has
  those modules built in. All three run with the options the Examples CI uses.
- State counts agree on every row.
- The 4-core machine is the limit for the worker comparison: tla-ts publishes its own multi-worker
  figures for 8 workers on an Apple M4 Pro, which this does not reproduce. Here its times with
  `-workers 4` are about the same as with one.
- In the corpus table a model counts when the engine gives the result kind recorded in the manifest
  and, for a successful check, the recorded number of distinct states. The six models tla-ts does not
  get right in this setup end in an evaluation error or a false `ASSUME`; it was not investigated
  whether another configuration of tla-ts would run them.

### One worker (median of 3)

| model | distinct | everystate s | tla-ts s | TLC s | faster than tla-ts | faster than TLC | RSS MB everystate / tla-ts / TLC | counts agree |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| Commit | 282251 | 3.49 | 5.83 | 6.69 | 1.7x | 1.9x | 121 / 209 / 1042 | yes |
| Philosophers | 128889 | 0.79 | 1.75 | 2.01 | 2.2x | 2.6x | 51 / 152 / 374 | yes |
| Queue | 44044 | 0.08 | 0.52 | 0.89 | 6.7x | 11.6x | 23 / 127 / 164 | yes |
| TCommit | 34 | 0.00 | 0.29 | 0.60 | 61.4x | 128.8x | 13 / 102 / 108 | yes |
| ACP_SB_TLC | 54944 | 0.31 | 1.10 | 1.58 | 3.6x | 5.1x | 29 / 142 / 245 | yes |
| StaleShrinkV6Wait2x | 43348 | 0.26 | 1.01 | 1.55 | 3.9x | 5.9x | 29 / 140 / 267 | yes |
| Barriers | 29279 | 1.96 | 4.74 | 4.02 | 2.4x | 2.1x | 23 / 180 / 1030 | yes |
| SimpleRegular | 277726 | 3.24 | 5.22 | 5.15 | 1.6x | 1.6x | 163 / 234 / 1109 | yes |
| Paxos | 1207 | 0.72 | 4.31 | 1.81 | 6.0x | 2.5x | 53 / 136 / 360 | yes |
| VoteProof | 6962 | 5.28 | 10.61 | 11.23 | 2.0x | 2.1x | 19 / 169 / 1242 | yes |
| MCNanoMedium | 530587 | 13.39 | 18.52 | 18.65 | 1.4x | 1.4x | 618 / 1149 / 1339 | yes |
| MCBakery | 655200 | 7.29 | 16.34 | 10.65 | 2.2x | 1.5x | 215 / 686 / 1333 | yes |
| MCLamportMutex | 724274 | 10.48 | 21.57 | 14.18 | 2.1x | 1.4x | 533 / 339 / 1349 | yes |
| MCbtree | 374727 | 10.43 | 13.41 | 30.75 | 1.3x | 2.9x | 194 / 229 / 1355 | yes |
| GameOfLife | 65536 | 8.77 | 14.25 | 10.56 | 1.6x | 1.2x | 38 / 165 / 1247 | yes |

### Four workers (median of 3)

| model | distinct | everystate s | tla-ts s | TLC s | faster than tla-ts | faster than TLC | RSS MB everystate / tla-ts / TLC | counts agree |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| Commit | 282251 | 1.33 | 5.47 | 4.30 | 4.1x | 3.2x | 111 / 211 / 1032 | yes |
| SimpleRegular | 277726 | 1.52 | 5.26 | 4.10 | 3.5x | 2.7x | 152 / 237 / 1106 | yes |
| VoteProof | 6962 | 1.69 | 10.94 | 4.37 | 6.5x | 2.6x | 47 / 178 / 1267 | yes |
| MCNanoMedium | 530587 | 4.01 | 18.12 | 8.12 | 4.5x | 2.0x | 420 / 1149 / 1334 | yes |
| MCBakery | 655200 | 3.97 | 11.95 | 7.83 | 3.0x | 2.0x | 366 / 302 / 1331 | yes |
| MCLamportMutex | 724274 | 3.28 | 20.87 | 9.08 | 6.4x | 2.8x | 224 / 355 / 1356 | yes |
| MCbtree | 374727 | 3.88 | 14.30 | 11.71 | 3.7x | 3.0x | 387 / 231 / 1367 | yes |
| GameOfLife | 65536 | 2.46 | 13.81 | 4.29 | 5.6x | 1.7x | 71 / 166 / 1253 | yes |

### tlaplus/Examples, 122 models recorded at up to 5 s (one run each, 1 worker)

| engine | result and distinct count as recorded | total s, all models | total s, models all three get right |
|---|---:|---:|---:|
| everystate | 122 of 122 | 43.1 | 36.1 |
| tla-ts | 116 of 122 | 151.1 | 148.6 |
| tlc | 122 of 122 | 179.6 | 156.5 |

tla-ts differs on: FiniteMonotonic/MCCRDT (assumption failure); FiniteMonotonic/MCReplicatedLog (assumption failure); TLC/TestGraphs (error); YoYo/YoYoAllGraphs (error, 0 distinct); ewd998/EWD998ChanTrace (assumption failure); glowingRaccoon/product (error)

The raw runs are in `bench/vs.jsonl`.

## What the compiled evaluator and the step cache buy

everystate has three ways to compute the successors of a state (see [ARCHITECTURE.md](ARCHITECTURE.md)):
the tree-walking interpreter (`EVERYSTATE_EVAL=tree`), compiled plans (the default, here with
`EVERYSTATE_STEP_CACHE=off`), and compiled plans with the step cache (the default). Three sets of models:

- five actor-style models (replicas, a bag of messages, faults) and 11 smaller configurations of the
  same kind, with at least 5,000 states each. They are the TLA+ models that ship in the repository of
  [Feynman](https://github.com/leostera/feynman), a model checker written in TypeScript, and Feynman
  (commit 80e674b, run by Bun) was measured on them in the same hour: the five as a whole process, the
  11 in-process without start-up;
- the 12 tlaplus/Examples models of the first table above.

CPU seconds, one worker, median of 5 (2026-11-18, the step cache switched on for every action, 32 MB):

| model | distinct | tree-walker | compiled | compiled + step cache | Feynman |
|---|---:|---:|---:|---:|---:|
| OrSet, 1 fault | 129242 | 1.45 | 1.08 | 0.76 | 1.70 |
| OrSet, 4 faults | 524832 | 5.70 | 4.36 | 3.50 | 4.18 |
| ReadRepair, 6 faults | 383579 | 4.80 | 3.14 | 2.78 | 2.88 |
| LostUpdate, 6 faults | 420646 | 3.97 | 2.71 | 2.24 | 2.53 |
| LeaseLock, 5 faults | 122728 | 1.05 | 0.75 | 0.76 | 1.51 |
| **the five, total** | | 16.98 | 12.04 | 10.03 | 12.80 |
| **the 11 configurations, total** | | 3.30 | 2.23 | 1.97 | 1.88 |
| **the 12 Examples models, total** | | 71.32 | 66.98 | 68.81 | |

Since 0.4.1 the step cache is given to an action only while it measures faster during the run
(the policy is described in ARCHITECTURE.md). With that default, CPU seconds, median of 5 (2026-11-19):

| set | compiled, no step cache | default | ratio |
|---|---:|---:|---:|
| the five actor-style models | 10.81 | 9.00 | 0.83 |
| the 11 configurations | 2.09 | 1.92 | 0.92 |
| the 12 Examples models | 59.46 | 59.68 | 1.00 |

With one worker the step cache also lowers peak RSS on the actor-style models (OrSet with 4 faults:
386 MB to 320 MB) and leaves it within 4 MB elsewhere. With `-workers 4` there is one 32 MB table per
worker; measured peak RSS is between equal and 20 MB higher.

## Machine and versions

- Intel Xeon @ 2.10 GHz, 4 cores (1 thread per core), 15 GB RAM, Linux 6.18 (Firecracker VM), shared
  with other jobs.
- rustc 1.97.0, release profile with `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, mimalloc.
- OpenJDK 21.0.12 with `-XX:+UseParallelGC`, TLC 2026.11.06; Node v22; tla-ts 0.0.10 from npm.

## How to reproduce

```sh
scripts/fetch-refs.sh                    # Examples, tla-ts, the TLC jar, ... into $EVERYSTATE_REFS (default ./refs)
cargo build --release
node scripts/bench/bench-vs.mjs --runs 3 --out /tmp/vs.jsonl   # the three tables against tla-ts and TLC
```

`bench-vs.mjs` appends every run to `--out` and skips runs it finds there, so use a new file for a new
measurement (the default, `bench/vs.jsonl`, holds the runs behind the tables above). It prints the
tables as Markdown at the end.

For the evaluator comparison, build the binaries to compare and run them in turn:

```sh
python3 scripts/bench/bench-steps.py --out /tmp/steps.json --sets bench12 target/release/everystate [OTHER_BINARY ...]
```

`bench-steps.py` measures binaries, not settings: to compare settings, pass small wrapper scripts that
set `EVERYSTATE_EVAL=tree` or `EVERYSTATE_STEP_CACHE=off` and exec the binary. The sets `large5` and
`large11` and the Feynman column need a local clone of Feynman, which has no licence and is therefore
neither fetched by `fetch-refs.sh` nor copied here: `bun scripts/bench/feynman-bench.ts --large --out DIR`
(with `FEYNMAN=<clone>`) writes the TLA+ configurations to `DIR/cfg` and times both checkers, and
`FEYNMAN_CFG=DIR/cfg` points `bench-steps.py` at them.
