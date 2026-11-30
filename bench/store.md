# State stores: memory, binary chunks, SQLite, JSON chunks

An experiment for the out-of-memory state store planned for 0.5 (branch `exp/state-store`, 2026-11-29 and
-30, on top of `origin/main` 9770056; main has since gained #44, #46 and #47, which check temporal
properties during the search, and the branch is not rebased on them). Not for merging as it is. The question: does the target design,
states written in fixed-size immutable binary chunks plus a JSON manifest, with the fingerprint set kept
local, hold up against the alternatives, and with what chunk size?

Short answer: yes. On the seven models below the binary chunk store costs between -5 % and +9 % of
wall-clock time against memory (+2 % on the 14-million-state model) and saves 80 to 85 % of peak memory
on every model of more than a million states. SQLite is between 1 % faster and 13 % slower than memory and 7 to 11 % larger
on disk; JSON chunks are 6 to 62 % slower and 1.8 to 5 times larger. The chunk size does not matter for
speed between 1 and 64 MB on a local disk; 16 MB is the default here. What is not solved: liveness reads
states in no order, and the chunk store has nothing for that yet (see "What does not work yet").

## The interface (`src/store.rs`)

```rust
pub trait StateStore {
    fn len(&self) -> usize;                                   // ids are 0, 1, ... in the order of push
    fn push(&mut self, s: &StateRef, parent: u32, act: i32);  // append state len(), with its parent pointer
    fn next(&mut self, i: usize) -> StateRef;                 // state i for expansion: asked in increasing order (the queue position)
    fn get(&self, i: usize) -> StateRef;                      // state i, any order: traces, liveness, -dump
    fn link(&self, i: usize) -> (u32, i32);                   // parent and action of state i
    fn checkpoint(&mut self, head: usize, done: bool) {}      // the search stopped with the queue at head: make it durable, write the manifest
    fn as_mem(&mut self) -> Option<&mut MemStore> { None }    // the in-memory store (the parallel search and simulation use its vectors)
}
```

`Checker.states` is a `Box<dyn StateStore>`; the checker's own `parent` and `act` vectors are gone (the
store has them). `MemStore` is three vectors (`Vec<StateRef>`, parents, actions): today's behaviour.

Kept in memory by the checker for every store: the fingerprint set (`FpSet`: 12 bytes per slot, a u64 key
and a u32 state id, at most half full and doubled when it is, so 24 to 48 bytes per state, 36 on average,
and for a moment 1.5 times that while it grows; 403 MB = 28 bytes per state for the 14.3 million states
of Philosophers7), the level of every state (4 bytes) and its number of new successors (4 bytes, for the
outdegree statistics). With `-dump` or temporal properties also the recorded graph, as before.

## The stores (`src/diskstore.rs`)

Selected by `EVERYSTATE_STORE=mem|bin|json|sqlite` for the exhaustive search, files under
`EVERYSTATE_STORE_DIR`. The three on disk share one `DiskStore`: a state is appended as a record to a
chunk in memory (the tail); a full tail goes to the backend (and its buffer is used again); a state that
is no longer in the tail is read back a chunk at a time. Two chunks read back are kept: the one the queue
head is in, and the last one read out of order.

- **mem**: all states as live values, sharing what they have in common with their parents.
- **bin** (the target): a full tail is one immutable file `NNNNNN.bin`: the records, then the offset of
  every record (u32), then the number of records. A record is parent + 1 and action + 1 as varints, then
  the state in the encoding the parallel search already uses between threads (`par.rs`). A successor is
  encoded by copying from its parent's record the variables it shares with the parent, as the workers
  do. When the search starts on a chunk, a thread reads the next one ahead. `manifest.json` lists the
  chunks (file, first state, states, bytes) and holds the everystate version, a hash of the
  specification and configuration texts, the number of variables and states, the queue position and
  whether the search finished. Memory: the tail, the head chunk, the chunk read ahead and one chunk for
  out-of-order reads, so up to four chunks.
- **sqlite** (`--features sqlite`, rusqlite with the bundled SQLite): one table
  `states(id INTEGER PRIMARY KEY, data BLOB)` with the same binary record as the blob. A full tail (4 MB)
  is inserted in one transaction with a prepared statement; the queue reads 4096 rows at a time, a read
  out of order fetches the one row. `journal_mode=OFF`, `synchronous=OFF`, 16 MB page cache: no more
  durable than the chunk files, which are not synced either.
- **json**: the chunking of `bin`, files `NNNNNN.jsonl`, one record per line:
  `{"p":parent,"a":action,"s":[variables]}`, strings and model values by their text, with its own
  writer and reader. It has no copying from the parent.

A state holding a value without an encoding (an operator, a lazy function, a set defined by a predicate:
what the parallel search calls unsendable) stays in memory in every disk store, with an empty record in
its place; none of the benchmark models has one.

## Correctness

`node scripts/gates/engine-diff.mjs --a env:EVERYSTATE_STORE=mem --b env:EVERYSTATE_STORE=<store>` runs
each model with both and requires identical output: the `-json` result with the full trace, and the text.
With chunks of 20 kB (`--env EVERYSTATE_STORE_CHUNK_MB=0.02`), so that states really are read back from
files:

| store | corpus | models | identical | different | skipped (both sides over 120 s) |
|---|---|---:|---:|---:|---:|
| bin | Examples (recorded at up to 5 s), the 12 benchmark models, TLC's test models | 548 | 543 | 0 | 5 |
| json | Examples, the 12 benchmark models | 134 | 134 | 0 | 0 |
| sqlite | Examples, the 12 benchmark models | 134 | 134 | 0 | 0 |
| bin, json, sqlite | the 36 regression cases of `test/regress` written out as files, and the 12 benchmark models again after the last change, chunks of 1 kB and 3 kB | 48 each | 48 each | 0 | 0 |

`test/regress.test.ts` with `EVERYSTATE_STORE` set (TLC's exit status and counts, five settings): 36 of
36 for each store. `npm test` with the default store: all pass. The corpora include models with temporal
properties, symmetry and counterexamples, so traces and liveness go through `get` and `link`. Every
benchmark run below also reports the same generated and distinct counts as memory.

## Method

As BENCHMARK.md: the whole process, one worker, one process at a time, wall-clock seconds, median of 3,
the variants run in turn within each round; peak RSS is the largest of the runs. The machine has no
`/usr/bin/time`; the peak resident set is `ru_maxrss` of the child from `wait4`, which is the figure
`time -v` prints (BENCHMARK.md's own script reads the same field). Before every run the script waited
until no other cargo, rustc, everystate, java or `node scripts` process was running. The machine slowed
down by about 6 % over the night (compare the memory rows of different tables), so compare within a table.

Models: Commit, Philosophers, MCBakery, MCLamportMutex and MCbtree of BENCHMARK.md, and two larger
configurations of the first two, written by the script: Commit8 (8 participants, 1.7 million states) and
Philosophers7 (`Count = 7`, 14.3 million states, 5.1 GB in memory).

## Results: the search (bin and json with 16 MB chunks, sqlite with 4 MB transactions)

| model | distinct | store | wall s | states/s | slowdown | peak RSS MB | RSS saved | disk MB | bytes/state | chunks read back | counts agree |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Commit | 282251 | mem | 2.93 | 96430 |  | 127 |  |  |  |  | yes |
| Commit | 282251 | bin | 3.00 | 94083 | 1.02x | 70 | 45% | 27.1 | 96 | 1 | yes |
| Commit | 282251 | json | 3.76 | 75086 | 1.28x | 75 | 41% | 133.7 | 474 | 7 | yes |
| Commit | 282251 | sqlite | 3.11 | 90726 | 1.06x | 57 | 55% | 29.2 | 104 | 54 | yes |
| Philosophers | 128889 | mem | 0.60 | 215533 |  | 51 |  |  |  |  | yes |
| Philosophers | 128889 | bin | 0.65 | 197379 | 1.09x | 31 | 39% | 10.3 | 80 | 0 | yes |
| Philosophers | 128889 | json | 0.82 | 156608 | 1.38x | 54 | -6% | 22.9 | 177 | 1 | yes |
| Philosophers | 128889 | sqlite | 0.66 | 194990 | 1.11x | 33 | 36% | 11.2 | 87 | 5 | yes |
| MCBakery | 655200 | mem | 6.22 | 105388 |  | 215 |  |  |  |  | yes |
| MCBakery | 655200 | bin | 6.31 | 103884 | 1.01x | 167 | 22% | 32.7 | 50 | 1 | yes |
| MCBakery | 655200 | json | 6.58 | 99513 | 1.06x | 177 | 18% | 57.9 | 88 | 3 | yes |
| MCBakery | 655200 | sqlite | 6.64 | 98659 | 1.07x | 173 | 19% | 36.3 | 55 | 157 | yes |
| MCLamportMutex | 724274 | mem | 9.09 | 79686 |  | 534 |  |  |  |  | yes |
| MCLamportMutex | 724274 | bin | 8.67 | 83528 | 0.95x | 100 | 81% | 95.1 | 131 | 5 | yes |
| MCLamportMutex | 724274 | json | 10.27 | 70495 | 1.13x | 98 | 82% | 210.5 | 291 | 12 | yes |
| MCLamportMutex | 724274 | sqlite | 8.95 | 80888 | 0.99x | 83 | 84% | 102.1 | 141 | 146 | yes |
| MCbtree | 374727 | mem | 8.81 | 42534 |  | 194 |  |  |  |  | yes |
| MCbtree | 374727 | bin | 9.57 | 39156 | 1.09x | 82 | 58% | 231.9 | 619 | 13 | yes |
| MCbtree | 374727 | json | 14.28 | 26234 | 1.62x | 100 | 49% | 581.9 | 1553 | 34 | yes |
| MCbtree | 374727 | sqlite | 9.95 | 37668 | 1.13x | 67 | 65% | 256.5 | 684 | 95 | yes |
| Commit8 | 1686433 | mem | 21.11 | 79872 |  | 700 |  |  |  |  | yes |
| Commit8 | 1686433 | bin | 21.23 | 79455 | 1.01x | 140 | 80% | 178.7 | 106 | 10 | yes |
| Commit8 | 1686433 | json | 26.29 | 64159 | 1.24x | 150 | 79% | 895.1 | 531 | 53 | yes |
| Commit8 | 1686433 | sqlite | 22.48 | 75009 | 1.06x | 119 | 83% | 192.3 | 114 | 399 | yes |
| Philosophers7 | 14267241 | mem | 100.53 | 141921 |  | 5101 |  |  |  |  | yes |
| Philosophers7 | 14267241 | bin | 102.68 | 138951 | 1.02x | 749 | 85% | 1495.5 | 105 | 85 | yes |
| Philosophers7 | 14267241 | json | 128.88 | 110699 | 1.28x | 776 | 85% | 3294.6 | 231 | 196 | yes |
| Philosophers7 | 14267241 | sqlite | 110.45 | 129177 | 1.10x | 714 | 86% | 1621.3 | 114 | 3463 | yes |

"chunks read back" counts reads from the files (for sqlite: ranges of rows). Bytes per state are the
same for every chunk size.

- **bin**: 0.95x to 1.09x of memory's time, 1.02x on the two models over a million states. Peak RSS falls
  by 80 to 85 % on the three models where the states dominate it (MCLamportMutex, Commit8,
  Philosophers7) and by 22 to 58 % on the small ones, where the fixed parts (16 MB tail, the step cache,
  the evaluator's own caches) weigh more. What is left at 14.3 million states, 749 MB, is the
  fingerprint set (403 MB), levels and outdegrees (114 MB), three or four chunks, and the evaluator.
- **sqlite**: 0.99x to 1.13x, 1.10x on the largest model, where it spends 8 s of 110 in SQLite against
  1 s of 103 in file I/O for bin. 7 to 11 % more bytes on disk than bin. Lowest RSS on small models (its
  tail is 4 MB).
- **json**: 1.06x to 1.62x, and 1.8 to 5 times the bytes of bin. Nothing in its favour but that a person
  can read it.

### Chunk size (Philosophers7, 1.5 GB of states)

| Philosophers7 | wall s | cpu s | peak RSS MB | chunks | chunks read back | s in file I/O | disk MB |
|---|---:|---:|---:|---:|---:|---:|---:|
| bin 1 MB | 103.09 | 102.40 | 699 | 1372 | 1371 | 1.04 | 1495.6 |
| bin 4 MB | 103.44 | 102.72 | 676 | 343 | 342 | 1.40 | 1495.5 |
| bin 8 MB | 104.10 | 103.96 | 724 | 172 | 171 | 1.11 | 1495.5 |
| bin 16 MB | 101.96 | 102.54 | 749 | 86 | 85 | 1.04 | 1495.5 |
| bin 32 MB | 102.94 | 101.90 | 766 | 43 | 42 | 1.84 | 1495.5 |
| bin 64 MB | 103.68 | 102.58 | 800 | 22 | 21 | 2.21 | 1495.5 |
| bin 16 MB, no copying from the parent | 104.26 | 104.07 | 749 | 86 | 85 | 0.97 | 1495.5 |
| sqlite, 4 MB per transaction | 111.53 | 110.12 | 714 | 343 | 3463 | 8.00 | 1621.3 |

Between 1 and 64 MB the time is the same within the noise (about 2 %); the I/O is 1 to 2 s of 103, with
the files in the page cache. RSS grows with the chunk size, because up to four chunks are held. Copying
shared variables from the parent's record is worth about 2 %, which is within the noise as well. An
earlier series (keys `chunk|...` in `store.jsonl`) had 64 MB chunks 5 % slower than 1 MB chunks: the
store then allocated a new buffer for every tail and grew it by doubling; with the buffer used again the
difference is gone.

So the size is a question of the object store, not of the search: with 16 MB the 1.5 GB of this model
are 86 objects, one written and one read per second of search, and the store holds at most 64 MB;
at 150 000 states per second a 16 MB chunk lasts the search about a second, which a read-ahead of one
chunk covers if the object arrives in under a second. Smaller chunks save memory and cost requests; over
32 MB only memory grows. **16 MB** is the default here; anything from 4 to 32 MB is defensible.

### What the interface costs in memory

CPU seconds (user + system), median of 5, the three binaries in turn within each round: `origin/main`,
the branch built as usual, and the branch built with `--features sqlite` (the binary the other tables
use), all with the store in memory.

| model | origin/main cpu s | branch, memory cpu s | branch, memory, sqlite feature built in cpu s | branch / main | RSS MB main / branch |
|---|---:|---:|---:|---:|---:|
| Commit | 2.82 | 2.78 | 2.79 | 0.985 | 126 / 121 |
| Philosophers | 0.59 | 0.58 | 0.57 | 0.976 | 50 / 50 |
| MCBakery | 5.88 | 5.69 | 5.71 | 0.966 | 215 / 214 |
| MCLamportMutex | 8.53 | 8.67 | 8.67 | 1.016 | 533 / 533 |
| MCbtree | 8.74 | 8.73 | 8.70 | 0.999 | 193 / 193 |
| Commit8 | 20.48 | 20.63 | 20.56 | 1.007 | 700 / 700 |
| **total** | 47.05 | 47.07 | 47.00 | 1.000 | |

Per model the branch is between 3.4 % faster and 1.6 % slower, which is the noise BENCHMARK.md gives for
medians of 5 (2 to 3 %); over the six models the totals are equal. Peak RSS is the same. The default
build has no new dependency (`Cargo.lock` lists rusqlite's packages, which are not compiled without the
feature); the binary is 3.72 MB against 3.65 MB, and 5.73 MB with SQLite.

### Saving a finished run and reading it back

`EVERYSTATE_STORE_SAVE=<format>` after a search in memory: write every state to a new store, then open
it from its files alone and rebuild every state as a live value, check each against the original
(fingerprint, parent, action). One process per format, median of 3. "search s" and "search RSS" are the
same run without saving.

| model | distinct | search s | search RSS MB | format | write s | read s | MB | bytes/state | RSS MB with all states read back | read back equal |
|---|---:|---:|---:|---|---:|---:|---:|---:|---:|---|
| Commit | 282251 | 2.88 | 127 | bin | 0.12 | 0.20 | 27.1 | 96 | 463 | yes |
| Commit | 282251 | 2.88 | 127 | json | 0.24 | 0.67 | 133.7 | 474 | 603 | yes |
| Commit | 282251 | 2.88 | 127 | sqlite | 0.20 | 0.23 | 29.2 | 104 | 455 | yes |
| Philosophers | 128889 | 0.64 | 51 | bin | 0.04 | 0.05 | 10.3 | 80 | 127 | yes |
| Philosophers | 128889 | 0.64 | 51 | json | 0.10 | 0.14 | 22.9 | 177 | 235 | yes |
| Philosophers | 128889 | 0.64 | 51 | sqlite | 0.09 | 0.07 | 11.2 | 87 | 132 | yes |
| MCBakery | 655200 | 6.20 | 215 | bin | 0.21 | 0.87 | 32.7 | 50 | 779 | yes |
| MCBakery | 655200 | 6.20 | 215 | json | 0.34 | 1.33 | 57.9 | 88 | 973 | yes |
| MCBakery | 655200 | 6.20 | 215 | sqlite | 0.33 | 0.73 | 36.3 | 55 | 761 | yes |
| MCLamportMutex | 724274 | 9.13 | 534 | bin | 0.88 | 1.98 | 95.1 | 131 | 2146 | yes |
| MCLamportMutex | 724274 | 9.13 | 534 | json | 1.22 | 2.61 | 210.5 | 291 | 2553 | yes |
| MCLamportMutex | 724274 | 9.13 | 534 | sqlite | 1.12 | 1.92 | 102.1 | 141 | 2118 | yes |
| MCbtree | 374727 | 8.78 | 194 | bin | 0.92 | 1.87 | 231.9 | 619 | 1280 | yes |
| MCbtree | 374727 | 8.78 | 194 | json | 1.95 | 4.41 | 581.9 | 1553 | 4368 | yes |
| MCbtree | 374727 | 8.78 | 194 | sqlite | 0.81 | 1.82 | 256.5 | 684 | 1252 | yes |
| Commit8 | 1686433 | 20.93 | 700 | bin | 0.88 | 2.00 | 178.7 | 106 | 2740 | yes |
| Commit8 | 1686433 | 20.93 | 700 | json | 2.51 | 4.08 | 895.1 | 531 | 3454 | yes |
| Commit8 | 1686433 | 20.93 | 700 | sqlite | 1.21 | 2.41 | 192.3 | 114 | 2718 | yes |

- Writing is 3 to 11 % of the search time for bin (200 MB/s, 1.9 million states/s on Commit8), up to
  twice that for sqlite, 1.4 to 3 times that for json.
- Reading back as live values is slower than writing, and it is the wrong thing to do with a large
  run: states read back share nothing with each other. Peak RSS with everything read back (the original
  states are still there) is 2.5 to 6.6 times that of the search for bin and sqlite and 4.5 to 22 times
  for json (Commit8: 0.7 GB in the search, 2 GB more to hold the states again; MCbtree from JSON:
  4.2 GB more, against 0.2). A saved run should be used through the store (`get`), not loaded.
- The files of all three formats can only be read by the process that wrote them: the binary record
  holds string ids, and even with strings as text (JSON) a later process has to intern them in the same
  order to continue the search (ARCHITECTURE.md, "String order"). The manifest needs the string table.

### Temporal properties (states read in no order)

| model | distinct | store | wall s | states/s | slowdown | peak RSS MB | RSS saved | disk MB | bytes/state | chunks read back | counts agree |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| EWD998PCal | 321370 | mem | 26.78 | 12002 |  | 158 |  |  |  |  | yes |
| EWD998PCal | 321370 | bin | 26.68 | 12044 | 1.00x | 73 | 54% | 32.6 | 101 | 1 | yes |
| EWD998PCal | 321370 | json | 27.55 | 11664 | 1.03x | 79 | 50% | 83.3 | 259 | 4 | yes |
| EWD998PCal | 321370 | sqlite | 27.32 | 11762 | 1.02x | 65 | 59% | 35.1 | 109 | 42 | yes |
| EWD998PCal | 321370 | bin, 1 MB chunks | 26.68 | 12046 | 1.00x | 40 | 75% | 32.6 | 101 | 29 | yes |
| EWD998PCal | 321370 | bin, 0.1 MB chunks | 27.11 | 11854 | 1.01x | 38 | 76% | 32.6 | 101 | 298 | yes |
| CoffeeCan1000Beans | 501500 | mem | 4.14 | 121252 |  | 391 |  |  |  |  | yes |
| CoffeeCan1000Beans | 501500 | bin | 3.94 | 127445 | 0.95x | 375 | 4% | 8.4 | 17 | 1 | yes |
| CoffeeCan1000Beans | 501500 | json | 4.47 | 112192 | 1.08x | 416 | -7% | 26.9 | 54 | 2 | yes |
| CoffeeCan1000Beans | 501500 | sqlite | 6.08 | 82497 | 1.47x | 356 | 9% | 11.0 | 22 | 2498704 | yes |
| CoffeeCan1000Beans | 501500 | bin, 1 MB chunks | 5.08 | 98798 | 1.23x | 358 | 8% | 8.4 | 17 | 4291 | yes |
| CoffeeCan1000Beans | 501500 | bin, 0.1 MB chunks | 4.62 | 108549 | 1.12x | 355 | 9% | 8.4 | 17 | 41857 | yes |

EWD998PCal reads states almost in order during liveness. CoffeeCan1000Beans does not: 2.5 million reads
for 0.5 million states, in the order of the search for strongly connected components. With one 16 MB
chunk holding all its 8.4 MB of states nothing shows; with 1 MB chunks every miss reads a chunk (0.27 ms
each here, about 4 ms for a 16 MB chunk), and a model with more than a few chunks and this access
pattern would spend its time reading chunks. SQLite, which fetches one row, pays 1.47x. Nor is much
memory saved on that model (4 to 9 %): the recorded graph, in memory, is most of it.

## What does not work yet

- **`-workers N`**: a disk store runs the search with one worker. What it needs is below.
- **Liveness and `-dump` beyond what fits in the chunk cache.** Correct, but a read out of order costs a
  whole chunk unless it hits one of the two cached. Needed: reading one record (the offsets of a chunk
  are at its end, so a ranged read per record, or the offsets kept in memory at 4 bytes per state), a
  cache of more than one chunk, and the graph on disk too. `-dump` also still builds every state in
  memory at the end.
- **Continuing or reading a store in another process.** There is no reader for that: the manifest is
  written, but not the string table, and the fingerprint set is not saved (it can be rebuilt by reading
  every chunk: the read column above without the cost of keeping the states, or kept as its own file).
- **Durability.** Nothing is synced, a checkpoint is written only when the search ends (finished or
  not), chunks carry no checksum, and the hash in the manifest is FNV-1a over the texts, not a
  cryptographic one.
- **Memory still per state**: fingerprint set (24 to 48 bytes), level and outdegree (8 bytes). The ids in
  the set are needed only with a recorded graph, levels are ranges of ids in a breadth-first search, and
  the outdegree statistics need a histogram, not a vector: about 16 to 32 bytes per state would remain.
- **Values without an encoding** keep their state in memory (see above).
- Simulation and `conform` do not use a store. State ids are u32 (4.29 billion states). The WebAssembly
  build has the interface and memory only; an object store is a `Backend` (`put` a chunk, `load` the chunk
  of a state, `checkpoint`), which would go through `Host`.

### What `-workers` needs

The parallel search already keeps the states it finds as bytes (`par::Batch`, in `Par.store`) in the
same encoding, and hands a level to the workers as one `Batch`. With a chunk store:

1. the merge appends the candidates' bytes to the tail directly (a `push` of an encoded record, with
   parent and action in front), instead of into a `Batch` and a placeholder in `states`;
2. a level is handed to the workers as the chunks it spans, one after the other, not as one buffer of
   the whole level (which is what does not fit in memory); the workers skip the two varints in front of
   each record;
3. the states handed back to the sequential loop (`materialize`) are read with `next`;
4. the fingerprint set is shared as it is now.

No decoding or encoding is added on the main thread; the store replaces `Par.store`.

## Recommendation

Binary chunks hold up as the target.

- Cost: about 2 % of time on large models (within -5 to +9 % everywhere), for 80 to 85 % less memory, at
  50 to 620 bytes per state on disk (105 for the largest model). The time goes to decoding the state to
  expand and hashing its variables again, not to I/O.
- It is the only candidate that fits an object store without append (immutable objects, a manifest
  written last) and that can go through `Host` into the WebAssembly build. SQLite is close locally
  (+10 % on the largest model, +8 % bytes) and reads single states out of order well, but it is one
  mutable file, a C dependency that adds 2 MB to the binary, and not available in the Worker build.
  JSON chunks cost 6 to 62 % of time and 2 to 5 times the bytes; JSON is for the manifest and for an
  export, not for the store.
- Chunk size: 16 MB (measured indifferent from 1 to 64 MB locally; chosen for the number of objects
  and the memory held).
- The interface costs nothing measurable in memory, so it can go in first, by itself.
- Before 0.5: single-record reads for liveness and traces (or liveness stays in memory and says so),
  the string table and the fingerprints in or beside the manifest, checkpoints during the search with
  sync, the workers on chunks, and the per-state vectors out of memory. The fingerprint set then
  decides how far it goes: at 28 to 48 bytes per state, 15 GB holds 300 to 500 million states.

## How to reproduce

```sh
scripts/fetch-refs.sh                                   # Examples and tla-ts into $EVERYSTATE_REFS (default ./refs)
git worktree add /tmp/main origin/main && (cd /tmp/main && cargo build --release) && cp /tmp/main/target/release/everystate target/everystate-base
cargo build --release --target-dir target/plain         # the branch, default features
cargo build --release --features sqlite                 # the branch with all four stores
for part in stores chunk iface save live; do
  python3 scripts/bench/bench-store.py --out /tmp/store.jsonl --part $part    # prints the table of that part
done
# correctness, per store:
node scripts/gates/engine-diff.mjs --a env:EVERYSTATE_STORE=mem --b env:EVERYSTATE_STORE=bin --corpus examples,bench,tlc \
  --env EVERYSTATE_STORE_DIR=$PWD/target/store --env EVERYSTATE_STORE_CHUNK_MB=0.02
EVERYSTATE_STORE=bin EVERYSTATE_STORE_DIR=$PWD/target/store node --experimental-strip-types --no-warnings --test test/regress.test.ts
# one run by hand:
EVERYSTATE_STORE=bin EVERYSTATE_STORE_DIR=target/store EVERYSTATE_STORE_STATS=1 target/release/everystate -config Commit.cfg Commit.tla
```

`bench-store.py` appends every run to `--out` and skips runs it finds there; `bench/store.jsonl` holds the
runs behind the tables (keys `stores2`, `chunk2`, `iface`, `save1`, `live2`) and an earlier series (keys
`stores`, `chunk`, `save`, `live`: 32 MB chunks, a new buffer per chunk, SQLite reading 4096 rows for
every out-of-order read, the three formats saved by one process). Other variables: `EVERYSTATE_STORE_CHUNK_MB`
(megabytes per chunk, or per SQLite transaction), `EVERYSTATE_STORE_DELTA=0` (encode every state in
full), `EVERYSTATE_STORE_KEEP=1` (leave the files), `EVERYSTATE_STORE_SAVE=bin,json,sqlite`.

Machine and versions: as BENCHMARK.md (Intel Xeon 2.10 GHz, 4 cores, 15 GB, Linux 6.18 in a Firecracker
VM, shared; rustc 1.97.0, release profile with fat LTO, mimalloc); rusqlite 0.32.1 with its bundled
SQLite; store files on the VM's ext4 disk, not synced.
